//! Система прибытия: терминал, шаттл по расписанию, поздний вход на терминале, высадка.
//! Образец — `ArrivalsSystem` (Shared: `HandlePlayerSpawning`, `OnShuttleStartup`,
//! `TryGetArrivals`, `IsOnArrivals`, `NextShuttleArrival`) и `ServerArrivalsSystem`
//! (`Update`, `SetupArrivalsStation`, `SetArrivals`, `SetupShuttle`, `OnRoundStarting`,
//! `OnStationPostInit`, `OnArrivalsFTL`, `DumpChildren`, `FindDumpChildren`,
//! `SendDirections`, `TryTeleportToMapSpawn`, `ArrivalsCommand`) SS14 @ 2f4a2aad.

use std::time::Duration;

use astrocore_console::{CVarDef, CVarFlags, ConfigWorldExt, ConsoleShell};
use astrocore_ecs::{GameTime, LifecycleWorldExt, MetaData};
use astrocore_map::{EntityCoordinates, MapWorldExt, Transform, TransformWorldExt};
use astrocore_math::{Angle, Vec2};
use astrocore_net::Actor;
use bevy_ecs::entity::Entity;
use bevy_ecs::hierarchy::Children;
use bevy_ecs::world::World;

use super::components::{
    ArrivalsBlacklist, ArrivalsShuttle, ArrivalsSource, PendingClockIn, StationArrivals,
};
use crate::examine::loc;
use crate::game_ticker::{self, GameRunLevel};
use crate::profiles::HumanoidCharacterProfile;
use crate::shuttles::{self, FtlStarted, PreventPilot, Shuttle};
use crate::station_spawning::{SpawnPoint, SpawnPointType};
use crate::stations;

pub const ARRIVALS_SHUTTLES: CVarDef<bool> = CVarDef::new(
    "shuttle.arrivals",
    true,
    CVarFlags::NONE,
    "Опоздавшие появляются на терминале и летят на станцию шаттлом прибытия.",
);
pub const ARRIVALS_MAP: CVarDef<&'static str> = CVarDef::new(
    "shuttle.arrivals_map",
    "/Maps/Misc/terminal.yml",
    CVarFlags::SERVERONLY,
    "Карта терминала прибытия.",
);
pub const ARRIVALS_COOLDOWN: CVarDef<f32> = CVarDef::new(
    "shuttle.arrivals_cooldown",
    50.0,
    CVarFlags::SERVERONLY,
    "Промежуток между рейсами шаттла прибытия, с.",
);
pub const ARRIVALS_RETURNS: CVarDef<bool> = CVarDef::new(
    "shuttle.arrivals_returns",
    false,
    CVarFlags::SERVERONLY,
    "Можно ли вернуться на терминал шаттлом прибытия.",
);
pub const ARRIVALS_PLANET: CVarDef<bool> = CVarDef::new(
    "shuttle.arrivals_planet",
    true,
    CVarFlags::SERVERONLY,
    "Стоит ли терминал на планете.",
);
pub const GODMODE_ARRIVALS: CVarDef<bool> = CVarDef::new(
    "shuttle.godmode_arrivals",
    false,
    CVarFlags::NONE,
    "Неуязвимы ли опоздавшие, пока не покинули терминал.",
);

/// Первый рейс раунда короче, чтобы сэкономить всем 10 с (`RoundStartFTLDuration`).
pub const ROUND_START_FTL_DURATION: f32 = 10.0;

fn now(world: &World) -> Duration {
    world
        .get_resource::<GameTime>()
        .map(GameTime::cur_time)
        .unwrap_or_default()
}

fn secs(value: f32) -> Duration {
    Duration::from_secs_f32(value.max(0.0))
}

/// Включено ли прибытие (`Enabled`).
pub fn enabled(world: &World) -> bool {
    world.cvar(&ARRIVALS_SHUTTLES)
}

fn sorted<C: bevy_ecs::component::Component>(world: &mut World) -> Vec<Entity> {
    let mut found: Vec<Entity> = world
        .query_filtered::<Entity, bevy_ecs::query::With<C>>()
        .iter(world)
        .collect();
    found.sort();
    found
}

/// Грид терминала (`TryGetArrivals`).
pub fn try_get_arrivals(world: &mut World) -> Option<Entity> {
    sorted::<ArrivalsSource>(world).into_iter().next()
}

/// Стоит ли сущность на гриде терминала (`IsOnArrivals`).
pub fn is_on_arrivals(world: &World, entity: Entity) -> bool {
    let Some(grid) = world.get::<Transform>(entity).and_then(Transform::grid) else {
        return false;
    };
    world.get::<ArrivalsSource>(grid).is_some()
}

/// Через сколько ближайший шаттл прибудет на станцию (`NextShuttleArrival`); `None` —
/// уже должен был.
pub fn next_shuttle_arrival(world: &mut World) -> Option<Duration> {
    let time = world
        .query::<&ArrivalsShuttle>()
        .iter(world)
        .map(|shuttle| shuttle.next_arrivals_time)
        .min()
        .unwrap_or(Duration::MAX);
    let current = now(world);
    (time >= current).then(|| time - current)
}

fn late_join_points(world: &mut World) -> Vec<(Entity, EntityCoordinates)> {
    let mut points: Vec<Entity> = world
        .query::<(Entity, &SpawnPoint)>()
        .iter(world)
        .filter(|(_, point)| point.spawn_type == SpawnPointType::LateJoin)
        .map(|(entity, _)| entity)
        .collect();
    points.sort();
    points
        .into_iter()
        .filter_map(|entity| Some((entity, world.coordinates(entity)?)))
        .collect()
}

/// Опоздавший появляется на терминале (`HandlePlayerSpawning`).
pub fn handle_player_spawning(
    world: &mut World,
    station: Option<Entity>,
    job: Option<&str>,
    profile: Option<&HumanoidCharacterProfile>,
) -> Option<Entity> {
    if !enabled(world) || game_ticker::run_level(world) != GameRunLevel::InRound {
        return None;
    }
    if !station.is_some_and(|s| world.get::<StationArrivals>(s).is_some()) {
        return None;
    }
    let arrivals = try_get_arrivals(world)?;
    let map = world.get::<Transform>(arrivals).and_then(Transform::map)?;
    let positions: Vec<EntityCoordinates> = late_join_points(world)
        .into_iter()
        .filter(|(entity, _)| world.get::<Transform>(*entity).and_then(Transform::map) == Some(map))
        .map(|(_, at)| at)
        .collect();
    let at = *crate::random::random(world).pick(&positions)?;
    let mob = crate::station_spawning::spawn_player_mob(world, at, job, profile, station)?;
    world.entity_mut(mob).insert(PendingClockIn {});
    Some(mob)
}

/// Загрузить терминал (`SetupArrivalsStation`) и шаттлы станций.
pub fn setup_arrivals_station(world: &mut World) {
    let map_path = world
        .get_resource::<astrocore_console::Config>()
        .map_or_else(
            || ARRIVALS_MAP.default.to_owned(),
            |config| config.get_text(&ARRIVALS_MAP),
        );
    let path = stations::resource_path(&map_path);
    let (map, map_id) = world.create_map(false);
    let grid =
        match crate::map_commands::load_grid_file(world, map_id, &path, Vec2::ZERO, Angle::ZERO) {
            Ok((grid, _)) => grid,
            Err(error) => {
                eprintln!("терминал прибытия: {error}");
                return;
            }
        };
    let name = loc(world, "map-name-terminal", &[]);
    if let Some(mut meta) = world.get_mut::<MetaData>(map) {
        meta.name = Some(name);
    }
    world
        .entity_mut(grid)
        .insert((ArrivalsSource {}, PreventPilot {}));
    world.initialize_map(map);
    for station in sorted::<StationArrivals>(world) {
        setup_shuttle(world, station);
    }
}

/// Включить или выключить прибытие (`SetArrivals`).
fn set_arrivals(world: &mut World) {
    if enabled(world) {
        setup_arrivals_station(world);
        for station in sorted::<StationArrivals>(world) {
            setup_shuttle(world, station);
        }
        return;
    }
    for entity in sorted::<ArrivalsSource>(world) {
        world.queue_delete(entity);
    }
    for entity in sorted::<ArrivalsShuttle>(world) {
        world.queue_delete(entity);
    }
}

/// Шаттл прибытия станции (`SetupShuttle`): на отдельной карте, затем прыжок к терминалу.
pub fn setup_shuttle(world: &mut World, station: Entity) {
    let Some(arrivals) = world.get::<StationArrivals>(station).cloned() else {
        return;
    };
    if arrivals
        .shuttle
        .is_some_and(|s| world.get_entity(s).is_ok())
    {
        return;
    }
    let (dummy, dummy_id) = world.create_map(true);
    if let Some(source) = try_get_arrivals(world) {
        let path = stations::resource_path(&arrivals.shuttle_path);
        match crate::map_commands::load_grid_file(world, dummy_id, &path, Vec2::ZERO, Angle::ZERO) {
            Ok((shuttle, _)) => {
                if let Some(mut stored) = world.get_mut::<StationArrivals>(station) {
                    stored.shuttle = Some(shuttle);
                }
                let next_transfer = now(world) + secs(world.cvar(&ARRIVALS_COOLDOWN));
                world.entity_mut(shuttle).insert(ArrivalsShuttle {
                    station: Some(station),
                    ..ArrivalsShuttle::default()
                });
                world.entity_mut(shuttle).insert(PreventPilot {});
                shuttles::ftl_to_dock(
                    world,
                    shuttle,
                    source,
                    None,
                    Some(ROUND_START_FTL_DURATION),
                    None,
                );
                if let Some(mut comp) = world.get_mut::<ArrivalsShuttle>(shuttle) {
                    comp.next_transfer = next_transfer;
                }
            }
            Err(error) => eprintln!("шаттл прибытия станции {station:?}: {error}"),
        }
    }
    // Не стыковаться сразу: питанию нужно устояться.
    world
        .entity_mut(dummy)
        .insert(crate::projectiles::TimedDespawn { lifetime: 15.0 });
}

/// Рейсы шаттлов прибытия (`Update`).
pub fn update(world: &mut World) {
    let Some(arrivals) = try_get_arrivals(world) else {
        return;
    };
    let Some(arrivals_map) = world.get::<Transform>(arrivals).and_then(Transform::map) else {
        return;
    };
    let current = now(world);
    for shuttle in sorted::<ArrivalsShuttle>(world) {
        let Some(comp) = world.get::<ArrivalsShuttle>(shuttle).cloned() else {
            continue;
        };
        if comp.next_transfer > current || world.get::<Shuttle>(shuttle).is_none() {
            continue;
        }
        let trip = world.cvar(&shuttles::FTL_TRAVEL_TIME) + world.cvar(&shuttles::FTL_STARTUP_TIME);
        let cooldown = world.cvar(&ARRIVALS_COOLDOWN);
        let map = world.get::<Transform>(shuttle).and_then(Transform::map);
        let next_arrivals_time = if map != Some(arrivals_map) {
            // Обратно к терминалу.
            shuttles::ftl_to_dock(world, shuttle, arrivals, None, None, None);
            current + secs(trip)
        } else {
            // На станцию; перерыв уже включает дорогу туда.
            if let Some(target) = comp
                .station
                .and_then(|station| crate::emergency_shuttle::largest_grid(world, station))
            {
                shuttles::ftl_to_dock(world, shuttle, target, None, None, None);
            }
            current + secs(cooldown + trip)
        };
        if let Some(mut comp) = world.get_mut::<ArrivalsShuttle>(shuttle) {
            comp.next_arrivals_time = next_arrivals_time;
            comp.next_transfer += secs(cooldown);
        }
    }
}

fn session_of(world: &World, entity: Entity) -> Option<Entity> {
    world.get::<Actor>(entity).map(|actor| actor.session)
}

/// Кого высадить с шаттла (`FindDumpChildren`): мобов и запрещённое, кроме ожидающих.
fn find_dump_children(world: &World, uid: Entity, to_dump: &mut Vec<Entity>) {
    if world.get::<PendingClockIn>(uid).is_some() {
        return;
    }
    if world.get::<crate::mobs::MobStateComponent>(uid).is_some()
        || world.get::<ArrivalsBlacklist>(uid).is_some()
    {
        to_dump.push(uid);
        return;
    }
    let children: Vec<Entity> = world
        .get::<Children>(uid)
        .map(|children| children.iter().copied().collect())
        .unwrap_or_default();
    for child in children {
        find_dump_children(world, child, to_dump);
    }
}

/// Высадить с шаттла на старой карте (`DumpChildren`).
fn dump_children(world: &mut World, shuttle: Entity, event: &FtlStarted) {
    let Some(from_map) = event.from_map else {
        return;
    };
    let mut to_dump = Vec::new();
    find_dump_children(world, shuttle, &mut to_dump);
    let text = loc(world, "latejoin-arrivals-dumped-from-shuttle", &[]);
    for entity in to_dump {
        let Some(transform) = world.get::<Transform>(entity) else {
            continue;
        };
        let (local, rotation) = (transform.local_position(), transform.local_rotation());
        let position = event.from_position + event.from_rotation.rotate(local);
        let _ = world.set_coordinates(
            entity,
            EntityCoordinates::new(from_map, position),
            Some(Angle(event.from_rotation.0 + rotation.0)),
        );
        if let Some(session) = session_of(world, entity) {
            crate::chat::dispatch_server_message(world, session, &text);
        }
    }
}

/// Перенести опоздавшего на точку позднего входа станции (`TryTeleportToMapSpawn`).
fn try_teleport_to_map_spawn(world: &mut World, player: Entity, station: Option<Entity>) -> bool {
    let positions: Vec<EntityCoordinates> = late_join_points(world)
        .into_iter()
        .filter(|(entity, _)| stations::owning_station(world, *entity) == station)
        .map(|(_, at)| at)
        .collect();
    let Some(at) = crate::random::random(world).pick(&positions).copied() else {
        return false;
    };
    let _ = world.set_coordinates(player, at, None);
    if let Some(session) = session_of(world, player) {
        let text = loc(world, "latejoin-arrivals-teleport-to-spawn", &[]);
        crate::chat::dispatch_server_message(world, session, &text);
    }
    true
}

/// Таймер на экранах прибытия при уходе шаттла (часть `OnArrivalsFTL`): на первом рейсе
/// — отсчёт до станции и обратно с учётом короткого первого перехода.
fn send_departure_timer(world: &mut World, shuttle: Entity, event: &FtlStarted) {
    if world
        .get::<crate::device_network::DeviceNetwork>(shuttle)
        .is_none()
    {
        return;
    }
    let travel = world
        .get::<shuttles::Ftl>(shuttle)
        .map(|ftl| ftl.travel_time)
        .unwrap_or_else(|| world.cvar(&shuttles::FTL_TRAVEL_TIME));
    let ftl_time = secs(travel);
    let mut payload = crate::screens::ScreenShuttlePayload {
        shuttle: Some(shuttle),
        shuttle_time: ftl_time,
        ..Default::default()
    };
    let mut arrivals_delay = world.cvar(&ARRIVALS_COOLDOWN);
    let first_run = world
        .get::<ArrivalsShuttle>(shuttle)
        .is_some_and(|comp| comp.first_run);
    let source_map = if first_run {
        let station = world
            .get::<ArrivalsShuttle>(shuttle)
            .and_then(|c| c.station);
        let grid = station.and_then(|s| crate::emergency_shuttle::largest_grid(world, s));
        arrivals_delay += ROUND_START_FTL_DURATION;
        if let Some(mut comp) = world.get_mut::<ArrivalsShuttle>(shuttle) {
            comp.first_run = false;
        }
        payload.destination_map = world
            .get::<Transform>(event.target.parent)
            .and_then(Transform::map)
            .or(Some(event.target.parent));
        payload.destination_time = ftl_time;
        grid.and_then(|g| world.get::<Transform>(g).and_then(Transform::map))
    } else {
        event.from_map
    };
    payload.source_map = source_map;
    payload.source_time = ftl_time + secs(arrivals_delay);
    crate::screens::send_shuttle_timer(world, shuttle, payload);
}

/// Таймер на экранах прибытия при стыковке (`OnArrivalsDocked`): до отлёта.
pub fn on_arrivals_docked(world: &mut World, shuttle: Entity, map: Option<Entity>) {
    if world
        .get::<crate::device_network::DeviceNetwork>(shuttle)
        .is_none()
    {
        return;
    }
    let Some(comp) = world.get::<ArrivalsShuttle>(shuttle).cloned() else {
        return;
    };
    let startup = world.cvar(&shuttles::FTL_STARTUP_TIME);
    let dock_time = (comp.next_transfer + secs(startup)).saturating_sub(now(world));
    let payload = crate::screens::ScreenShuttlePayload {
        shuttle: Some(shuttle),
        shuttle_time: dock_time,
        source_map: map,
        source_time: dock_time,
        docked: true,
        ..Default::default()
    };
    crate::screens::send_shuttle_timer(world, shuttle, payload);
}

/// Шаттл прибытия ушёл в переход (`OnArrivalsFTL`).
pub fn on_arrivals_ftl(world: &mut World, shuttle: Entity, event: &FtlStarted) {
    let Some(arrivals) = try_get_arrivals(world) else {
        return;
    };
    send_departure_timer(world, shuttle, event);
    let arrivals_map = world.get::<Transform>(arrivals).and_then(Transform::map);
    // С терминала — ничего.
    if event.from_map == arrivals_map {
        return;
    }
    // Мобов — вон с шаттла.
    if !world.cvar(&ARRIVALS_RETURNS) && event.from_map.is_some() {
        dump_children(world, shuttle, event);
    }
    let station = world
        .get::<ArrivalsShuttle>(shuttle)
        .and_then(|c| c.station);
    for pending in sorted::<PendingClockIn>(world) {
        let Some(transform) = world.get::<Transform>(pending) else {
            continue;
        };
        if transform.grid() == Some(shuttle) {
            // Кто остался на шаттле — на точку появления станции.
            try_teleport_to_map_spawn(world, pending, station);
        }
        // Оставшиеся на терминале ещё ждут.
        if world.get::<Transform>(pending).and_then(Transform::map) == arrivals_map {
            continue;
        }
        world.entity_mut(pending).remove::<PendingClockIn>();
        if let Some(session) = session_of(world, pending) {
            crate::antag_selection::try_make_late_join_antag(world, session);
        }
    }
}

/// Подсказка опоздавшему (`SendDirections`).
pub fn send_directions(world: &mut World, event: &game_ticker::PlayerSpawnComplete) {
    if !enabled(world) || !event.late_join || world.get::<PendingClockIn>(event.mob).is_none() {
        return;
    }
    let text = match next_shuttle_arrival(world) {
        Some(left) => {
            let total = left.as_secs();
            let time = format!("{:02}:{:02}", total / 60, total % 60);
            crate::examine::loc(
                world,
                "latejoin-arrivals-direction-time",
                &[("time", astrocore_loc::LocArg::from(time))],
            )
        }
        None => loc(world, "latejoin-arrivals-direction", &[]),
    };
    crate::chat::dispatch_server_message(world, event.session, &text);
}

/// Команда `arrivals` (`ArrivalsCommand`).
pub fn arrivals_command(world: &mut World, shell: &mut ConsoleShell, args: &[String]) {
    if args.len() != 1 {
        shell.write_error(loc(world, "cmd-arrivals-invalid", &[]));
        return;
    }
    match args[0].as_str() {
        "enable" => {
            let _ = world.set_cvar(&ARRIVALS_SHUTTLES, true);
        }
        "disable" => {
            let _ = world.set_cvar(&ARRIVALS_SHUTTLES, false);
        }
        "returns" => {
            let value = !world.cvar(&ARRIVALS_RETURNS);
            let _ = world.set_cvar(&ARRIVALS_RETURNS, value);
            shell.write_line(loc(
                world,
                "cmd-arrivals-returns",
                &[("value", astrocore_loc::LocArg::from(value.to_string()))],
            ));
        }
        "force" => {
            let arrivals = try_get_arrivals(world);
            for pending in sorted::<PendingClockIn>(world) {
                let mut points = late_join_points(world);
                crate::random::random(world).shuffle(&mut points);
                if let Some((_, at)) = points.into_iter().find(|(entity, _)| {
                    world.get::<Transform>(*entity).and_then(Transform::grid) != arrivals
                }) {
                    let _ = world.set_coordinates(pending, at, None);
                }
                world.entity_mut(pending).remove::<PendingClockIn>();
                shell.write_line(loc(
                    world,
                    "cmd-arrivals-forced",
                    &[("uid", astrocore_loc::LocArg::from(format!("{pending:?}")))],
                ));
            }
        }
        _ => shell.write_error(loc(world, "cmd-arrivals-invalid", &[])),
    }
}

/// Переключение `shuttle.arrivals` посреди игры (`Cfg.OnValueChanged(ArrivalsShuttles)`).
pub fn on_cvar_changed(world: &mut World, name: &str) {
    if name == ARRIVALS_SHUTTLES.name {
        set_arrivals(world);
    }
}
