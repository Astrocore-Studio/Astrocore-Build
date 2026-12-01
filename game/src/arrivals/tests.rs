use std::time::Duration;

use astrocore_console::{ConfigWorldExt, ConsoleShell};
use astrocore_ecs::{EventWorldExt, GameTime};
use astrocore_map::{
    EntityCoordinates, MapWorldExt, Tile, TileCoord, Transform, TransformWorldExt,
};
use astrocore_math::{Angle, Vec2};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::*;
use crate::game_ticker::{self, GameRunLevel};
use crate::shuttles::{Ftl, FtlStarted};
use crate::stations;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: entity
  id: TestLateJoin
  components:
  - type: SpawnPoint
    spawn_type: LateJoin
- type: entity
  id: TestMob
  components:
  - type: MobState
- type: entity
  id: TestItem
"#;

struct Scene {
    world: World,
    station: Entity,
    station_grid: Entity,
    terminal: Entity,
    shuttle: Entity,
}

fn advance(world: &mut World, seconds: f32) {
    let rate = f32::from(world.resource::<GameTime>().tick_rate);
    world.resource_mut::<GameTime>().tick.0 += (rate * seconds).ceil() as u32;
}

fn map_of(world: &World, entity: Entity) -> Option<Entity> {
    world.get::<Transform>(entity).and_then(Transform::map)
}

/// Станция с точкой позднего входа, терминал с точкой, шаттл прибытия станции.
fn scene() -> Scene {
    let mut world = world_with(PROTOTYPES);
    world.resource_mut::<game_ticker::GameTicker>().run_level = GameRunLevel::InRound;
    let station_grid = station(&mut world);
    spawn_at(&mut world, "TestLateJoin", station_grid, 8, 8);
    let station = world.spawn_entity();
    world
        .entity_mut(station)
        .insert((stations::StationData::default(), StationArrivals::default()));
    stations::add_grid_to_station(&mut world, station, station_grid, None);
    let (terminal_map, _) = world.create_map(true);
    let terminal = world.create_grid(terminal_map);
    world.set_tiles(
        terminal,
        (0..8).flat_map(|x| (0..8).map(move |y| (TileCoord::new(x, y, 0), Tile::new(1)))),
    );
    world.entity_mut(terminal).insert(ArrivalsSource {});
    spawn_at(&mut world, "TestLateJoin", terminal, 2, 2);
    let shuttle = crate::docking::tests::shuttle(&mut world);
    world.entity_mut(shuttle).insert(ArrivalsShuttle {
        station: Some(station),
        ..ArrivalsShuttle::default()
    });
    world.get_mut::<StationArrivals>(station).unwrap().shuttle = Some(shuttle);
    Scene {
        world,
        station,
        station_grid,
        terminal,
        shuttle,
    }
}

#[test]
fn arrivals_shuttle_is_unpilotable_and_finds_the_terminal() {
    let Scene {
        mut world,
        terminal,
        shuttle,
        ..
    } = scene();
    assert_eq!(try_get_arrivals(&mut world), Some(terminal));
    let on_terminal = spawn_at(&mut world, "TestItem", terminal, 1, 1);
    assert!(is_on_arrivals(&world, on_terminal));
    assert!(!is_on_arrivals(&world, shuttle));
}

#[test]
fn shuttle_shuttles_between_terminal_and_station_on_schedule() {
    let Scene {
        mut world,
        station_grid,
        terminal,
        shuttle,
        ..
    } = scene();
    world.set_cvar(&ARRIVALS_COOLDOWN, 50.0).unwrap();
    let trip = world.cvar(&crate::shuttles::FTL_TRAVEL_TIME)
        + world.cvar(&crate::shuttles::FTL_STARTUP_TIME);
    // Шаттл не у терминала — летит к терминалу.
    let start = world.resource::<GameTime>().cur_time();
    system::update(&mut world);
    let ftl = world.get::<Ftl>(shuttle).unwrap().clone();
    assert_eq!(ftl.target.parent, map_of(&world, terminal).unwrap());
    let comp = world.get::<ArrivalsShuttle>(shuttle).unwrap().clone();
    assert_eq!(comp.next_transfer, Duration::from_secs(50));
    assert_eq!(
        comp.next_arrivals_time,
        start + Duration::from_secs_f32(trip)
    );
    // У терминала, время рейса — к станции.
    world.entity_mut(shuttle).remove::<Ftl>();
    world
        .set_coordinates(
            shuttle,
            EntityCoordinates::new(map_of(&world, terminal).unwrap(), Vec2::new(30.0, 0.0)),
            None,
        )
        .unwrap();
    system::update(&mut world);
    assert!(world.get::<Ftl>(shuttle).is_none());
    advance(&mut world, 50.0);
    system::update(&mut world);
    let ftl = world.get::<Ftl>(shuttle).unwrap().clone();
    assert_eq!(ftl.target.parent, map_of(&world, station_grid).unwrap());
    let comp = world.get::<ArrivalsShuttle>(shuttle).unwrap().clone();
    assert_eq!(comp.next_transfer, Duration::from_secs(100));
    let now = world.resource::<GameTime>().cur_time();
    assert_eq!(
        comp.next_arrivals_time,
        now + Duration::from_secs_f32(50.0 + trip)
    );
    assert_eq!(
        next_shuttle_arrival(&mut world),
        Some(Duration::from_secs_f32(50.0 + trip))
    );
}

#[test]
fn leaving_the_station_dumps_mobs_and_delivers_late_joiners() {
    let Scene {
        mut world,
        station_grid,
        terminal,
        shuttle,
        ..
    } = scene();
    let station_map = map_of(&world, station_grid).unwrap();
    let stowaway = spawn_at(&mut world, "TestMob", shuttle, 1, 1);
    let late = spawn_at(&mut world, "TestMob", shuttle, 2, 1);
    world.entity_mut(late).insert(PendingClockIn {});
    let waiting = spawn_at(&mut world, "TestMob", terminal, 3, 3);
    world.entity_mut(waiting).insert(PendingClockIn {});
    let cargo = spawn_at(&mut world, "TestItem", shuttle, 0, 0);
    let mut event = FtlStarted {
        from_map: Some(station_map),
        target: EntityCoordinates::new(terminal, Vec2::ZERO),
        from_position: Vec2::new(-10.0, 4.0),
        from_rotation: Angle::ZERO,
    };
    world.raise(shuttle, &mut event);
    // Безбилетник — обратно на станции там, где стоял.
    assert_eq!(world.parent(stowaway), Some(station_map));
    let at = world.world_transform(stowaway).unwrap().position;
    assert!(at.distance(Vec2::new(-8.5, 5.5)) < 1e-4, "{at:?}");
    // Опоздавший с шаттла — на точке позднего входа станции, ждать перестал.
    assert_eq!(world.parent(late), Some(station_grid));
    assert_eq!(
        world.get::<Transform>(late).unwrap().local_position(),
        Vec2::new(8.5, 8.5)
    );
    assert!(world.get::<PendingClockIn>(late).is_none());
    // Ждущий на терминале ждёт дальше; груз остался на шаттле.
    assert!(world.get::<PendingClockIn>(waiting).is_some());
    assert_eq!(world.parent(cargo), Some(shuttle));
    // С терминала — никого не трогают.
    let mut from_terminal = FtlStarted {
        from_map: map_of(&world, terminal),
        ..event
    };
    let passenger = spawn_at(&mut world, "TestMob", shuttle, 1, 1);
    world.raise(shuttle, &mut from_terminal);
    assert_eq!(world.parent(passenger), Some(shuttle));
}

#[test]
fn late_joiners_spawn_at_the_terminal_only_in_round_with_arrivals() {
    let Scene {
        mut world, station, ..
    } = scene();
    // Не в раунде, без прибытия у станции или выключенное прибытие — на станцию.
    world.resource_mut::<game_ticker::GameTicker>().run_level = GameRunLevel::PreRoundLobby;
    assert!(handle_player_spawning(&mut world, Some(station), None, None).is_none());
    world.resource_mut::<game_ticker::GameTicker>().run_level = GameRunLevel::InRound;
    assert!(handle_player_spawning(&mut world, None, None, None).is_none());
    world.set_cvar(&ARRIVALS_SHUTTLES, false).unwrap();
    assert!(handle_player_spawning(&mut world, Some(station), None, None).is_none());
}

#[test]
fn force_command_delivers_everyone_waiting() {
    let Scene {
        mut world,
        station_grid,
        terminal,
        ..
    } = scene();
    let waiting = spawn_at(&mut world, "TestMob", terminal, 3, 3);
    world.entity_mut(waiting).insert(PendingClockIn {});
    let mut shell = ConsoleShell::server();
    system::arrivals_command(&mut world, &mut shell, &["force".into()]);
    assert_eq!(world.parent(waiting), Some(station_grid));
    assert!(world.get::<PendingClockIn>(waiting).is_none());
    assert_eq!(shell.output.len(), 1);
    // Возврат переключается; неизвестное — ошибка.
    system::arrivals_command(&mut world, &mut shell, &["returns".into()]);
    assert!(world.cvar(&ARRIVALS_RETURNS));
    system::arrivals_command(&mut world, &mut shell, &["what".into()]);
    assert_eq!(shell.errors.len(), 1);
}
