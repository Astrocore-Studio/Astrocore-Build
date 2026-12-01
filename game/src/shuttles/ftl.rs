//! Прыжок шаттла (FTL) по состояниям SS14: разгон (`shuttle.startup_time`; двигатели «на
//! север», расстыковка), переход — шаттл на карте перехода `FTL` летит со скоростью 20 на
//! время перехода минус время прибытия, прибытие (`shuttle.arrival_time`; двигатели «на юг»),
//! затем шаттл ставится к цели — стыковкой к гриду (`GetDockingConfigAt`), рядом с ним
//! (`TryFTLProximity`) или в точку — и перезаряжается (`shuttle.cooldown`). При уходе в
//! переход и прибытии всех непристёгнутых на гриде сбивает с ног (стоящих над космосом ещё и
//! отбрасывает), при прибытии всё в космосе под гридом раздавливается (тела — разрываются).
//! Стыковка без прыжка (`TryFTLDock`): сразу к шлюзам, иначе рядом. Образец —
//! `ShuttleSystem.FasterThanLight`, `FTLComponent`, `FTLMapComponent`, `NoFTLComponent`,
//! `FTLSmashImmuneComponent`, `FTLStartedEvent`, `FTLCompletedEvent` SS14 @ 2f4a2aad.
//!
//! Как в SS14: переход длится не меньше времени прибытия; пропавшая цель — в первое
//! открытое назначение; на гриде-планете шаттл выключается.
//! Отличие: раздавливается то, что стоит в рамке занятых тайлов каждого чанка с запасом 0,2
//! (фикстуры гридов SS14 — многоугольники по чанкам).
//! Нет пока: призрака места прибытия (`FtlVisualizer`), фона перехода (`Parallax`),
//! звука разгона, оставшегося на старом месте, освобождения тайлов биомов
//! (`ShuttleFlattenEvent`).

use std::time::Duration;

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_console::{CVarDef, CVarFlags, ConfigWorldExt};
use astrocore_ecs::{EventWorldExt, GameTime, GameWorldExt, MetaData, Update};
use astrocore_map::{EntityCoordinates, Map, MapGrid, MapWorldExt, Transform, TransformWorldExt};
use astrocore_math::{Angle, Box2, Vec2};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;

use astrocore_physics::PhysicsWorldExt;

use super::mover::flags;
use super::{console_ftl, ftl_destinations, ftl_effects, thruster};
use crate::docking::{self, DockingConfig, Placement};

pub const FTL_STARTUP_TIME: CVarDef<f32> = CVarDef::new(
    "shuttle.startup_time",
    5.5,
    CVarFlags::SERVERONLY,
    "Сколько секунд шаттл разгоняется перед прыжком.",
);
pub const FTL_TRAVEL_TIME: CVarDef<f32> = CVarDef::new(
    "shuttle.travel_time",
    20.0,
    CVarFlags::SERVERONLY,
    "Сколько секунд длится переход по умолчанию.",
);

pub const FTL_ARRIVAL_TIME: CVarDef<f32> = CVarDef::new(
    "shuttle.arrival_time",
    5.0,
    CVarFlags::SERVERONLY,
    "Сколько секунд длится прибытие из прыжка.",
);
pub const FTL_COOLDOWN: CVarDef<f32> = CVarDef::new(
    "shuttle.cooldown",
    60.0,
    CVarFlags::SERVERONLY,
    "Перезарядка прыжка, с.",
);
pub const ARRIVALS_FTL_COOLDOWN: CVarDef<f32> = CVarDef::new(
    "shuttle.arrivals_ftl_cooldown",
    10.0,
    CVarFlags::SERVERONLY,
    "Перезарядка прыжка шаттла прибытия, с.",
);
pub const FTL_MASS_LIMIT: CVarDef<f32> = CVarDef::new(
    "shuttle.mass_limit",
    480_000.0,
    CVarFlags::SERVERONLY,
    "Наибольшая масса шаттла для прыжка; 0 — без предела.",
);
pub const HYPERSPACE_KNOCKDOWN_TIME: CVarDef<f32> = CVarDef::new(
    "shuttle.hyperspace_knockdown_time",
    5.0,
    CVarFlags::SERVERONLY,
    "На сколько секунд сбивает с ног при прыжке.",
);

/// Промежуток между шаттлами на карте перехода (`Buffer`).
const BUFFER: f32 = 5.0;
/// Сколько раз расширяется область поиска места рядом (`FTLProximityIterations`).
const PROXIMITY_ITERATIONS: usize = 5;
/// Наибольший отступ от области при посадке рядом (`maxOffset`).
const MAX_OFFSET: f32 = 64.0;

const STARTUP_SOUND: &str = "/Audio/Effects/Shuttle/hyperspace_begin.ogg";
const TRAVEL_SOUND: &str = "/Audio/Effects/Shuttle/hyperspace_progress.ogg";
const ARRIVAL_SOUND: &str = "/Audio/Effects/Shuttle/hyperspace_end.ogg";

/// Карта перехода (`FTLMapComponent`).
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct FtlMap;

/// Стадия прыжка (`FTLState`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum FtlState {
    /// Консоль не на гриде (для окна консоли).
    Invalid,
    /// Прыжок доступен (для окна консоли).
    Available,
    /// Разгон.
    Starting,
    /// На карте перехода.
    Travelling,
    /// Прибытие.
    Arriving,
    /// Перезарядка.
    Cooldown,
}

/// Шаттл в прыжке (`FTLComponent`).
#[derive(Component, Debug, Clone, PartialEq)]
pub struct Ftl {
    pub state: FtlState,
    /// Когда началась и кончается стадия (`StateTime`).
    pub state_start: Duration,
    pub state_end: Duration,
    pub startup_time: f32,
    pub travel_time: f32,
    /// Куда прибыть: грид (стыковка) или карта.
    pub target: EntityCoordinates,
    pub target_angle: Angle,
    pub priority_tag: Option<String>,
}

/// Остаётся на месте, когда грид уходит в прыжок (`NoFTLComponent`).
#[derive(Component, Debug, Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub struct NoFtl {}

/// Не раздавливается прибывшим шаттлом (`FTLSmashImmuneComponent`).
#[derive(Component, Debug, Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub struct FtlSmashImmune {}

/// Прыгать нельзя (`PreventFTLComponent`).
#[derive(Component, Debug, Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub struct PreventFtl {}

/// Можно ли прыгнуть (`ConsoleFTLAttemptEvent`). На шаттле и широковещательно.
#[derive(Debug, Clone)]
pub struct ConsoleFtlAttempt {
    pub shuttle: Entity,
    pub cancelled: bool,
    pub reason: String,
}

/// Шаттл ушёл в переход (`FTLStartedEvent`). На шаттле.
#[derive(Debug, Clone, Copy)]
pub struct FtlStarted {
    pub from_map: Option<Entity>,
    pub target: EntityCoordinates,
    /// Место и поворот грида на старой карте (`FTLFrom`, `FromRotation`).
    pub from_position: Vec2,
    pub from_rotation: Angle,
}

/// Шаттл прибыл (`FTLCompletedEvent`). На шаттле.
#[derive(Debug, Clone, Copy)]
pub struct FtlCompleted {
    pub map: Option<Entity>,
}

/// Левый край свободного места на карте перехода (`_index`).
#[derive(Resource, Debug, Clone, Copy, Default)]
pub struct FtlIndex(pub f32);

fn now(world: &World) -> Duration {
    world
        .get_resource::<GameTime>()
        .map(GameTime::cur_time)
        .unwrap_or_default()
}

fn seconds(value: f32) -> Duration {
    Duration::from_secs_f32(value.max(0.0))
}

fn placement_of(world: &World, entity: Entity) -> Option<Placement> {
    let transform = world.world_transform(entity)?;
    Some(Placement {
        position: transform.position,
        rotation: transform.rotation,
    })
}

/// Карта перехода; создаётся при первом прыжке (`EnsureFTLMap`).
pub fn ensure_ftl_map(world: &mut World) -> Entity {
    let existing = world
        .query_filtered::<Entity, bevy_ecs::query::With<FtlMap>>()
        .iter(world)
        .next();
    if let Some(map) = existing {
        return map;
    }
    let (map, _) = world.create_map(true);
    world.entity_mut(map).insert(FtlMap);
    if let Some(mut meta) = world.get_mut::<MetaData>(map) {
        meta.name = Some("FTL".into());
    }
    map
}

/// Поставить шаттл по положению стыковки и состыковать шлюзы (`FTLDock`).
pub fn ftl_dock(world: &mut World, shuttle: Entity, config: &DockingConfig) {
    let Some(target) = placement_of(world, config.target_grid) else {
        return;
    };
    let Some(map) = world
        .get::<Transform>(config.target_grid)
        .and_then(Transform::map)
    else {
        return;
    };
    let position = target.apply(config.coordinates.position);
    let rotation = Angle(config.angle.0 + target.rotation.0);
    let _ = world.set_coordinates(
        shuttle,
        EntityCoordinates::new(map, position),
        Some(rotation),
    );
    for &(a, b) in &config.docks {
        docking::dock(world, a, b);
    }
}

/// Стыковка сразу, без перехода (`TryFTLDock`): к шлюзам, иначе рядом. Положение стыковки,
/// если она удалась.
pub fn try_ftl_dock(
    world: &mut World,
    shuttle: Entity,
    target: Entity,
    priority_tag: Option<&str>,
) -> Option<DockingConfig> {
    world.get::<Transform>(target).and_then(Transform::map)?;
    match docking::get_docking_config(world, shuttle, target, priority_tag) {
        Some(config) => {
            ftl_dock(world, shuttle, &config);
            Some(config)
        }
        None => {
            try_ftl_proximity(world, shuttle, target);
            None
        }
    }
}

/// Место рядом с целью, не задевая гридов (`TryGetFTLProximity`): координаты на карте цели и
/// поворот. Как в SS14: запас — половина большей стороны шаттла, поэтому повёрнутый шаттл при
/// наименьшем отступе изредка задевает соседа углом.
pub fn get_ftl_proximity(
    world: &mut World,
    shuttle: Entity,
    target: EntityCoordinates,
) -> Option<(EntityCoordinates, Angle)> {
    let target_entity = target.parent;
    let map = world.get::<Transform>(target_entity).and_then(|t| {
        if world.get::<Map>(target_entity).is_some() {
            Some(target_entity)
        } else {
            t.map()
        }
    })?;
    let shuttle_aabb = docking::grid_local_aabb(world, shuttle)?;
    let target_placement = placement_of(world, target_entity)?;
    let expansion = (shuttle_aabb.size().x / 2.0).max(shuttle_aabb.size().y / 2.0);
    let mut area = target_placement
        .transform_box(Box2::centered(target.position, Vec2::ONE))
        .enlarged(expansion);
    let grids: Vec<Entity> = world
        .get::<Map>(map)
        .map(|m| m.grids().to_vec())
        .unwrap_or_default()
        .into_iter()
        .filter(|grid| *grid != shuttle)
        .collect();
    let bounds: Vec<(Entity, Box2)> = grids
        .into_iter()
        .filter_map(|grid| {
            let local = docking::grid_local_aabb(world, grid)?;
            Some((grid, placement_of(world, grid)?.transform_box(local)))
        })
        .collect();
    let mut nearby: Vec<Entity> = Vec::new();
    let mut iteration = 0;
    while iteration < PROXIMITY_ITERATIONS {
        let query = area.enlarged(MAX_OFFSET);
        let before = nearby.len();
        for (grid, aabb) in &bounds {
            if aabb.intersects(&query) && !nearby.contains(grid) {
                nearby.push(*grid);
                area = area.union(&aabb.enlarged(expansion));
            }
        }
        if nearby.len() == before {
            break;
        }
        iteration += 1;
        // Слишком тесно — вся карта.
        if iteration == PROXIMITY_ITERATIONS {
            for (grid, aabb) in &bounds {
                if !nearby.contains(grid) {
                    area = area.union(&aabb.enlarged(expansion));
                }
            }
        }
    }
    let target_is_map = world.get::<Map>(target_entity).is_some();
    let spawn = if nearby.len() > 1 || !target_is_map {
        let mut random = crate::random::random(world);
        let offset_angle = Angle(random.next_f32() * std::f32::consts::TAU);
        let min_radius = (area.size().x / 2.0).max(area.size().y / 2.0);
        let distance = min_radius + random.next_f32() * MAX_OFFSET;
        area.center() + offset_angle.rotate(Vec2::new(distance, 0.0))
    } else {
        target_placement.position
    };
    let angle = if target_is_map {
        Angle::ZERO
    } else {
        Angle(crate::random::random(world).next_f32() * std::f32::consts::TAU)
    };
    // Центр шаттла встаёт в найденную точку.
    let origin = spawn - angle.rotate(shuttle_aabb.center());
    Some((EntityCoordinates::new(map, origin), angle))
}

/// Встать рядом с гридом (`TryFTLProximity`).
pub fn try_ftl_proximity(world: &mut World, shuttle: Entity, target: Entity) -> bool {
    let Some((coordinates, angle)) =
        get_ftl_proximity(world, shuttle, EntityCoordinates::new(target, Vec2::ZERO))
    else {
        return false;
    };
    world
        .set_coordinates(shuttle, coordinates, Some(angle))
        .is_ok()
}

/// Начать прыжок (`TrySetupFTL`): двигатели «на север», расстыковка, звук разгона, карта
/// перехода.
fn setup_ftl(world: &mut World, shuttle: Entity) -> bool {
    if world.get::<Ftl>(shuttle).is_some() {
        eprintln!("шаттл {shuttle:?} уже в прыжке");
        return false;
    }
    thruster::disable_linear_thrusters(world, shuttle);
    thruster::enable_linear_thrust_direction(world, shuttle, flags::NORTH);
    thruster::set_angular_thrust_visual_state(world, shuttle, false);
    docking::undock_docks(world, shuttle);
    world.play_entity(&SoundSpecifier::path(STARTUP_SOUND), shuttle, None);
    ensure_ftl_map(world);
    true
}

/// Состояние разгона по найденной цели.
fn start(
    world: &mut World,
    shuttle: Entity,
    startup_time: Option<f32>,
    travel_time: Option<f32>,
    target: EntityCoordinates,
    target_angle: Angle,
    priority_tag: Option<&str>,
) {
    let startup = startup_time.unwrap_or_else(|| world.cvar(&FTL_STARTUP_TIME));
    let travel = travel_time.unwrap_or_else(|| world.cvar(&FTL_TRAVEL_TIME));
    let time = now(world);
    world.entity_mut(shuttle).insert(Ftl {
        state: FtlState::Starting,
        state_start: time,
        state_end: time + seconds(startup),
        startup_time: startup,
        travel_time: travel,
        target,
        target_angle,
        priority_tag: priority_tag.map(str::to_owned),
    });
    console_ftl::refresh_shuttle_consoles_for(world, shuttle);
}

/// Прыжок к гриду со стыковкой (`FTLToDock`): место выбирается сейчас.
pub fn ftl_to_dock(
    world: &mut World,
    shuttle: Entity,
    target: Entity,
    startup_time: Option<f32>,
    travel_time: Option<f32>,
    priority_tag: Option<&str>,
) {
    if !setup_ftl(world, shuttle) {
        return;
    }
    let (target_coordinates, target_angle) =
        match docking::get_docking_config(world, shuttle, target, priority_tag) {
            Some(config) => (config.coordinates, config.angle),
            None => {
                match get_ftl_proximity(world, shuttle, EntityCoordinates::new(target, Vec2::ZERO))
                {
                    Some(found) => found,
                    None => {
                        eprintln!("шаттлу {shuttle:?} некуда прыгнуть");
                        let own = world
                            .coordinates(shuttle)
                            .unwrap_or(EntityCoordinates::new(target, Vec2::ZERO));
                        (own, Angle::ZERO)
                    }
                }
            }
        };
    start(
        world,
        shuttle,
        startup_time,
        travel_time,
        target_coordinates,
        target_angle,
        priority_tag,
    );
}

/// Прыжок в точку карты (`FTLToCoordinates`).
pub fn ftl_to_coordinates(
    world: &mut World,
    shuttle: Entity,
    coordinates: EntityCoordinates,
    angle: Angle,
    startup_time: Option<f32>,
    travel_time: Option<f32>,
) {
    if world.get_entity(coordinates.parent).is_err() || !angle.0.is_finite() {
        eprintln!("неверная цель прыжка шаттла {shuttle:?}");
        return;
    }
    if !setup_ftl(world, shuttle) {
        return;
    }
    start(
        world,
        shuttle,
        startup_time,
        travel_time,
        coordinates,
        angle,
        None,
    );
}

fn set_state(world: &mut World, shuttle: Entity, state: FtlState, duration: f32) {
    let time = now(world);
    if let Some(mut ftl) = world.get_mut::<Ftl>(shuttle) {
        ftl.state = state;
        ftl.state_start = time;
        ftl.state_end = time + seconds(duration);
    }
    console_ftl::refresh_shuttle_consoles_for(world, shuttle);
}

/// Конец разгона (`UpdateFTLStarting`): шаттл летит по карте перехода.
fn start_travelling(world: &mut World, shuttle: Entity) {
    ftl_effects::do_the_dinosaur(world, shuttle);
    let from_map = world.get::<Transform>(shuttle).and_then(Transform::map);
    let from = world.world_transform(shuttle);
    let (from_position, from_rotation) =
        from.map_or((Vec2::ZERO, Angle::ZERO), |at| (at.position, at.rotation));
    let ftl_map = ensure_ftl_map(world);
    let aabb = docking::grid_local_aabb(world, shuttle).unwrap_or_default();
    let index = world.get_resource_or_insert_with(FtlIndex::default).0;
    let start = Vec2::new(index + aabb.size().x / 2.0, 0.0) - aabb.center();
    let left = ftl_effects::collect_no_ftl(world, shuttle);
    let _ = world.set_coordinates(
        shuttle,
        EntityCoordinates::new(ftl_map, start),
        Some(Angle::ZERO),
    );
    ftl_effects::leave_no_ftl_behind(world, from_map, left);
    world.resource_mut::<FtlIndex>().0 += aabb.size().x + BUFFER;
    let travel = world.get::<Ftl>(shuttle).map_or(0.0, |ftl| ftl.travel_time);
    let arrival = world.cvar(&FTL_ARRIVAL_TIME);
    set_state(world, shuttle, FtlState::Travelling, travel - arrival);
    super::shuttle::enable(world, shuttle);
    world.set_linear_velocity(shuttle, Vec2::new(0.0, 20.0));
    world.set_angular_velocity(shuttle, 0.0);
    docking::set_dock_bolts(world, shuttle, true);
    let Some(target) = world.get::<Ftl>(shuttle).map(|ftl| ftl.target) else {
        return;
    };
    world.raise(
        shuttle,
        &mut FtlStarted {
            from_map,
            target,
            from_position,
            from_rotation,
        },
    );
    world.play_entity(&SoundSpecifier::path(TRAVEL_SOUND), shuttle, None);
}

/// Конец перехода (`UpdateFTLTravelling`): прибытие, двигатели «на юг».
fn start_arriving(world: &mut World, shuttle: Entity) {
    let arrival = world.cvar(&FTL_ARRIVAL_TIME);
    set_state(world, shuttle, FtlState::Arriving, arrival);
    thruster::disable_linear_thrusters(world, shuttle);
    thruster::enable_linear_thrust_direction(world, shuttle, flags::SOUTH);
}

/// Прибыл (`UpdateFTLArriving`): к гриду со стыковкой, рядом или в точку; перезарядка.
fn arrive(world: &mut World, shuttle: Entity) {
    let Some(ftl) = world.get::<Ftl>(shuttle).cloned() else {
        return;
    };
    ftl_effects::do_the_dinosaur(world, shuttle);
    docking::set_dock_bolts(world, shuttle, false);
    world.set_linear_velocity(shuttle, Vec2::ZERO);
    world.set_angular_velocity(shuttle, 0.0);
    let target = ftl.target.parent;
    let map;
    if world.get_entity(target).is_err() {
        // Цель исчезла — первое открытое назначение.
        map = ftl_destinations::first_destination_map(world, shuttle);
        if let Some(map) = map {
            try_ftl_proximity(world, shuttle, map);
        }
    } else if world.get::<MapGrid>(target).is_some() && world.get::<Map>(target).is_none() {
        match docking::get_docking_config_at(
            world,
            shuttle,
            target,
            ftl.target,
            ftl.target_angle,
            true,
        ) {
            Some(config) => ftl_dock(world, shuttle, &config),
            None => {
                try_ftl_proximity(world, shuttle, target);
            }
        }
        map = world.get::<Transform>(target).and_then(Transform::map);
    } else {
        map = if world.get::<Map>(target).is_some() {
            Some(target)
        } else {
            world.get::<Transform>(target).and_then(Transform::map)
        };
        let _ = world.set_coordinates(shuttle, ftl.target, Some(ftl.target_angle));
    }
    world.set_linear_velocity(shuttle, Vec2::ZERO);
    world.set_angular_velocity(shuttle, 0.0);
    // На планете (карта — грид) шаттл стоит.
    let on_planet = world
        .get::<Transform>(shuttle)
        .and_then(Transform::map)
        .is_some_and(|map| world.get::<MapGrid>(map).is_some());
    if on_planet {
        super::shuttle::disable(world, shuttle);
    } else {
        super::shuttle::enable(world, shuttle);
    }
    thruster::disable_linear_thrusters(world, shuttle);
    world.play_entity(&SoundSpecifier::path(ARRIVAL_SOUND), shuttle, None);
    if let Some(mut destination) = world.get_mut::<ftl_destinations::FtlDestination>(shuttle) {
        destination.enabled = true;
    }
    let cooldown = match world
        .get::<super::shuttle::Shuttle>(shuttle)
        .and_then(|s| s.ftl_cooldown_override)
    {
        Some(value) => value as f32,
        None if world
            .get::<crate::arrivals::ArrivalsShuttle>(shuttle)
            .is_some() =>
        {
            world.cvar(&ARRIVALS_FTL_COOLDOWN)
        }
        None => world.cvar(&FTL_COOLDOWN),
    };
    set_state(world, shuttle, FtlState::Cooldown, cooldown);
    if let Some(map) = map {
        world.set_map_paused(map, false);
    }
    ftl_effects::smimsh(world, shuttle);
    world.raise_and_broadcast(shuttle, &mut FtlCompleted { map });
}

/// Такт прыжков (`UpdateHyperspace`).
pub fn update(world: &mut World) {
    let time = now(world);
    let due: Vec<(Entity, FtlState)> = world
        .query::<(Entity, &Ftl)>()
        .iter(world)
        .filter(|(_, ftl)| ftl.state_end <= time)
        .map(|(entity, ftl)| (entity, ftl.state))
        .collect();
    for (shuttle, state) in due {
        match state {
            FtlState::Starting => start_travelling(world, shuttle),
            FtlState::Travelling => start_arriving(world, shuttle),
            FtlState::Arriving => arrive(world, shuttle),
            // Как в SS14: компонент снимается отложенно, и обновлённое окно ещё видит
            // перезарядку — то есть окно не меняется.
            FtlState::Cooldown => {
                world.entity_mut(shuttle).remove::<Ftl>();
            }
            FtlState::Available | FtlState::Invalid => {
                eprintln!("неверная стадия прыжка у {shuttle:?}");
                world.entity_mut(shuttle).remove::<Ftl>();
            }
        }
    }
}

pub(super) fn install(world: &mut World) {
    world.register_cvar(&FTL_STARTUP_TIME);
    world.register_cvar(&FTL_TRAVEL_TIME);
    world.register_cvar(&FTL_ARRIVAL_TIME);
    world.register_cvar(&FTL_COOLDOWN);
    world.register_cvar(&ARRIVALS_FTL_COOLDOWN);
    world.register_cvar(&FTL_MASS_LIMIT);
    world.register_cvar(&HYPERSPACE_KNOCKDOWN_TIME);
    world.init_resource::<FtlIndex>();
    world.subscribe_broadcast::<crate::game_ticker::RoundRestartCleanup>(|world, _| {
        world.insert_resource(FtlIndex::default());
    });
    world.add_game_systems(Update, update);
}
