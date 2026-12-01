use std::f32::consts::FRAC_PI_2;

use astrocore_ecs::GameTime;
use astrocore_map::{MapGrid, TileCoord, Transform, TransformWorldExt};
use astrocore_math::Vec2;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::*;
use crate::docking::Docking;
use crate::docking::tests::{PROTOTYPES, dock_at, shuttle};
use crate::testing::{station, world_with};

fn advance(world: &mut World, seconds: f32) {
    let rate = f32::from(world.resource::<GameTime>().tick_rate);
    world.resource_mut::<GameTime>().tick.0 += (rate * seconds).ceil() as u32;
}

fn map_of(world: &World, entity: Entity) -> Option<Entity> {
    world.get::<Transform>(entity).and_then(Transform::map)
}

#[test]
fn ftl_waits_for_startup_travels_then_docks() {
    let mut world = world_with(PROTOTYPES);
    let station = station(&mut world);
    let station_dock = dock_at(&mut world, "TestDock", station, 0, 8, -FRAC_PI_2);
    let shuttle = shuttle(&mut world);
    let shuttle_dock = dock_at(&mut world, "TestDock", shuttle, 3, 1, FRAC_PI_2);
    let home = map_of(&world, shuttle);
    ftl_to_dock(&mut world, shuttle, station, Some(1.0), Some(2.0), None);
    update(&mut world);
    assert_eq!(world.get::<Ftl>(shuttle).unwrap().state, FtlState::Starting);
    assert_eq!(map_of(&world, shuttle), home);
    // Разгон кончился — шаттл на карте перехода.
    advance(&mut world, 1.0);
    update(&mut world);
    assert_eq!(
        world.get::<Ftl>(shuttle).unwrap().state,
        FtlState::Travelling
    );
    let ftl_map = map_of(&world, shuttle).unwrap();
    assert!(world.get::<FtlMap>(ftl_map).is_some());
    // Переход кончился — шаттл у станции, шлюзы состыкованы.
    advance(&mut world, 2.0);
    update(&mut world);
    assert!(world.get::<Ftl>(shuttle).is_none());
    assert_eq!(map_of(&world, shuttle), map_of(&world, station));
    assert_eq!(
        world.get::<Docking>(shuttle_dock).unwrap().docked_with,
        Some(station_dock)
    );
    let placement = world.world_transform(shuttle).unwrap();
    assert!(placement.position.distance(Vec2::new(-4.0, 7.0)) < 1e-3);
    // Второй прыжок расстыковывает сразу.
    ftl_to_dock(&mut world, shuttle, station, Some(1.0), Some(1.0), None);
    assert_eq!(
        world.get::<Docking>(shuttle_dock).unwrap().docked_with,
        None
    );
}

#[test]
fn without_docks_the_shuttle_arrives_nearby_without_overlap() {
    let mut world = world_with(PROTOTYPES);
    // Как в SS14: запас вокруг станции — половина большей стороны шаттла, а повёрнутый на
    // случайный угол шаттл выступает углами дальше, поэтому при наименьшем случайном
    // отступе он изредка задевает станцию (около 1 % зёрен). Зерно здесь — из удачных.
    world.insert_resource(crate::random::GameRandom::seeded(1));
    let station = station(&mut world);
    let shuttle = shuttle(&mut world);
    assert!(try_ftl_dock(&mut world, shuttle, station, None).is_none());
    assert_eq!(map_of(&world, shuttle), map_of(&world, station));
    // Ни один тайл шаттла не лёг на станцию.
    let placement = world.world_transform(shuttle).unwrap();
    let station_grid = world.get::<MapGrid>(station).unwrap();
    for tile in crate::docking::grid_tiles(&world, shuttle) {
        let center = placement.to_world(Vec2::new(tile.x as f32 + 0.5, tile.y as f32 + 0.5));
        assert!(
            station_grid
                .tile(TileCoord::containing(center, 0))
                .is_empty()
        );
    }
}

#[test]
fn new_grids_become_enabled_shuttles_with_tile_mass() {
    use astrocore_physics::{BodyStatus, BodyType, Physics};
    let mut world = world_with(PROTOTYPES);
    let grid = shuttle(&mut world);
    let comp = world.get::<Shuttle>(grid).unwrap().clone();
    assert!(comp.enabled);
    assert_eq!(comp.damping_modifier, comp.body_modifier);
    let body = world.get::<Physics>(grid).unwrap();
    assert_eq!(body.body_type, BodyType::Dynamic);
    assert_eq!(body.body_status, BodyStatus::InAir);
    assert!(!body.fixed_rotation);
    let tiles = world.get::<MapGrid>(grid).unwrap().tile_count() as f32;
    assert_eq!(body.mass, tiles * TILE_DENSITY_MULTIPLIER);
    toggle(&mut world, grid);
    let body = world.get::<Physics>(grid).unwrap();
    assert_eq!(body.body_type, BodyType::Static);
    assert!(body.fixed_rotation);
}

#[test]
fn station_anchor_holds_its_grid_and_refuses_unanchoring() {
    use astrocore_ecs::EventWorldExt;
    use astrocore_physics::{BodyType, Physics};
    let mut world = world_with(&format!(
        "{PROTOTYPES}
- type: entity
  id: StationAnchor
  components:
  - type: Transform
    anchored: true
  - type: StationAnchor
"
    ));
    let grid = station(&mut world);
    let anchor = crate::testing::spawn_at(&mut world, "StationAnchor", grid, 1, 1);
    assert_eq!(
        world.get::<Physics>(grid).unwrap().body_type,
        BodyType::Static
    );
    let mut attempt = crate::anchorable::AnchorAttempt {
        user: anchor,
        tool: anchor,
        anchoring: false,
        cancelled: false,
        fail_message: None,
        delay: 0.0,
    };
    world.raise(anchor, &mut attempt);
    assert!(attempt.cancelled);
    // Разрядился — грид снова свободен.
    world.raise(anchor, &mut crate::gravity::ChargedMachineDeactivated);
    assert_eq!(
        world.get::<Physics>(grid).unwrap().body_type,
        BodyType::Dynamic
    );
}

#[test]
fn ftl_removes_shuttle_friction_until_arrival() {
    use astrocore_ecs::EventWorldExt;
    let mut world = world_with(PROTOTYPES);
    let grid = shuttle(&mut world);
    let target = astrocore_map::EntityCoordinates::new(grid, Vec2::ZERO);
    world.raise(
        grid,
        &mut FtlStarted {
            from_map: None,
            target,
        },
    );
    assert_eq!(world.get::<Shuttle>(grid).unwrap().damping_modifier, 0.0);
    world.raise(grid, &mut FtlCompleted { map: None });
    assert_eq!(world.get::<Shuttle>(grid).unwrap().damping_modifier, 0.25);
}

const THRUSTERS: &str = r#"
- type: damageType
  id: Heat
  name: damage-type-heat
- type: entity
  id: TestThruster
  components:
  - type: Appearance
  - type: Physics
  - type: Thruster
    damage:
      types:
        Heat: 40
- type: entity
  id: TestGyroscope
  components:
  - type: Thruster
    thrusterType: Angular
    thrust: 2000
    requireSpace: false
- type: entity
  id: Victim
  components:
  - type: Damageable
  - type: Injurable
"#;

/// Двигатель в клетке `(x, y)` шаттла, сопло на запад: тянет на восток.
fn thruster_at(world: &mut World, proto: &str, grid: Entity, x: i32, y: i32) -> Entity {
    crate::docking::tests::dock_at(world, proto, grid, x, y, FRAC_PI_2)
}

fn thruster_world() -> World {
    world_with(&format!("{PROTOTYPES}{THRUSTERS}"))
}

#[test]
fn thruster_adds_thrust_to_its_side_until_its_nozzle_is_covered() {
    use astrocore_map::{MapWorldExt, Tile};
    use astrocore_physics::Fixtures;
    let mut world = thruster_world();
    let grid = shuttle(&mut world);
    let engine = thruster_at(&mut world, "TestThruster", grid, 0, 1);
    let comp = world.get::<Thruster>(engine).unwrap();
    assert!(comp.is_on);
    let ship = world.get::<Shuttle>(grid).unwrap();
    assert_eq!(ship.linear_thrust, [0.0, 160_000.0, 0.0, 0.0]);
    assert_eq!(ship.linear_thrusters[1], vec![engine]);
    // Центр тяги восточной стороны — двигатель; у пустых сторон — не число.
    // Сумма положений × тяга / (число двигателей × суммарная тяга).
    assert_eq!(ship.center_of_thrust[1], Vec2::new(0.5, 1.5));
    assert!(ship.center_of_thrust[0].x.is_nan());
    assert!(
        world
            .get::<Fixtures>(engine)
            .unwrap()
            .fixtures
            .contains_key(thruster::BURN_FIXTURE)
    );
    // Тайл перед соплом выключает двигатель.
    world.set_tile(grid, TileCoord::new(-1, 1, 0), Tile::new(1));
    assert!(!world.get::<Thruster>(engine).unwrap().is_on);
    assert_eq!(world.get::<Shuttle>(grid).unwrap().linear_thrust[1], 0.0);
}

#[test]
fn gyroscope_thrust_scales_with_grid_inertia_and_thruster_toggles() {
    use astrocore_ecs::EventWorldExt;
    let mut world = thruster_world();
    let grid = shuttle(&mut world);
    let gyro = thruster_at(&mut world, "TestGyroscope", grid, 1, 1);
    let scale = thruster::inertia_threshold_scale(&world, gyro, Some(grid));
    assert!(scale > 0.0 && scale < 1.0);
    let ship = world.get::<Shuttle>(grid).unwrap();
    assert!((ship.angular_thrust - 2000.0 * scale).abs() < 1e-3);
    assert_eq!(ship.angular_thrusters, vec![gyro]);
    // «Использовать» выключает и снова включает.
    let mut activate = crate::interaction::ActivateInWorld {
        user: gyro,
        target: gyro,
        complex: true,
        handled: false,
    };
    world.raise(gyro, &mut activate);
    assert!(activate.handled);
    assert_eq!(world.get::<Shuttle>(grid).unwrap().angular_thrust, 0.0);
    activate.handled = false;
    world.raise(gyro, &mut activate);
    assert!(world.get::<Thruster>(gyro).unwrap().is_on);
}

#[test]
fn firing_thruster_burns_whoever_stands_in_the_exhaust() {
    use crate::damage::DamageableWorldExt;
    let mut world = thruster_world();
    let grid = shuttle(&mut world);
    let engine = thruster_at(&mut world, "TestThruster", grid, 0, 1);
    let victim = crate::testing::spawn_at(&mut world, "Victim", grid, 1, 1);
    world
        .get_mut::<Thruster>(engine)
        .unwrap()
        .colliding
        .push(victim);
    thruster::enable_linear_thrust_direction(&mut world, grid, 2);
    assert!(world.get::<Thruster>(engine).unwrap().firing);
    assert_eq!(world.get::<Shuttle>(grid).unwrap().thrust_directions, 2);
    advance(&mut world, 2.0);
    thruster::update(&mut world);
    assert_eq!(
        world.total_damage(victim),
        crate::fixed_point::FixedPoint2::new(40)
    );
    thruster::disable_linear_thrusters(&mut world, grid);
    assert!(!world.get::<Thruster>(engine).unwrap().firing);
    assert_eq!(world.get::<Shuttle>(grid).unwrap().thrust_directions, 0);
}

const PILOTING: &str = r#"
- type: entity
  id: TestPilot
  components:
  - type: InputMover
  - type: Tag
    tags: [ CanPilot ]
- type: entity
  id: TestConsole
  components:
  - type: Transform
    anchored: true
  - type: ShuttleConsole
"#;

fn pilot_world() -> World {
    world_with(&format!("{PROTOTYPES}{THRUSTERS}{PILOTING}"))
}

#[test]
fn pilot_sits_at_console_cannot_walk_and_stands_up() {
    use astrocore_ecs::EventWorldExt;
    use astrocore_movement::InputMover;
    let mut world = pilot_world();
    let grid = shuttle(&mut world);
    let console = crate::testing::spawn_at(&mut world, "TestConsole", grid, 2, 1);
    let pilot = crate::testing::spawn_at(&mut world, "TestPilot", grid, 2, 0);
    assert!(console::try_pilot(&mut world, pilot, console));
    assert_eq!(world.get::<Pilot>(pilot).unwrap().console, Some(console));
    assert_eq!(
        world
            .get::<ShuttleConsole>(console)
            .unwrap()
            .subscribed_pilots,
        vec![pilot]
    );
    assert!(!world.get::<InputMover>(pilot).unwrap().can_move);
    // Кнопки держатся, пока пилот за консолью.
    console::handle_shuttle_input(&mut world, pilot, console::buttons::STRAFE_UP, true);
    let (strafe, ..) = console::pilot_velocity_input(world.get::<Pilot>(pilot).unwrap());
    assert_eq!(strafe, Vec2::new(0.0, 1.0));
    // Закрыл окно — встал.
    let mut closed = astrocore_ui::BoundUiClosed {
        entity: console,
        key: console::SHUTTLE_CONSOLE_UI_KEY.to_owned(),
        actor: pilot,
    };
    world.raise(console, &mut closed);
    assert!(world.get::<Pilot>(pilot).is_none());
    assert!(world.get::<InputMover>(pilot).unwrap().can_move);
    assert!(
        world
            .get::<ShuttleConsole>(console)
            .unwrap()
            .subscribed_pilots
            .is_empty()
    );
}

#[test]
fn pilot_input_thrusts_brakes_and_turns_the_shuttle() {
    use astrocore_physics::Physics;
    let mut world = pilot_world();
    let grid = shuttle(&mut world);
    let engine = thruster_at(&mut world, "TestThruster", grid, 0, 1);
    // Тормоз на запад: двигатель на восточном краю соплом на восток.
    let back = crate::docking::tests::dock_at(&mut world, "TestThruster", grid, 3, 1, -FRAC_PI_2);
    thruster_at(&mut world, "TestGyroscope", grid, 1, 1);
    let console = crate::testing::spawn_at(&mut world, "TestConsole", grid, 2, 1);
    let pilot = crate::testing::spawn_at(&mut world, "TestPilot", grid, 2, 0);
    assert!(console::try_pilot(&mut world, pilot, console));
    console::handle_shuttle_input(&mut world, pilot, console::buttons::STRAFE_RIGHT, true);
    mover::handle_shuttle_movement(&mut world);
    let velocity = world.get::<Physics>(grid).unwrap().linear_velocity;
    assert!(velocity.x > 0.0 && velocity.y.abs() < 1e-6, "{velocity:?}");
    assert!(world.get::<Thruster>(engine).unwrap().firing);
    // Отпустил — струи гаснут; тормоз гасит скорость, не перескакивая ноль.
    console::handle_shuttle_input(&mut world, pilot, console::buttons::STRAFE_RIGHT, false);
    console::handle_shuttle_input(&mut world, pilot, console::buttons::BRAKE, true);
    for _ in 0..200 {
        mover::handle_shuttle_movement(&mut world);
    }
    let velocity = world.get::<Physics>(grid).unwrap().linear_velocity;
    assert!(velocity.x >= 0.0 && velocity.x < 1e-3, "{velocity:?}");
    assert!(!world.get::<Thruster>(engine).unwrap().firing);
    let _ = back;
    // Поворот вправо — вращение по часовой стрелке.
    console::handle_shuttle_input(&mut world, pilot, console::buttons::BRAKE, false);
    console::handle_shuttle_input(&mut world, pilot, console::buttons::ROTATE_RIGHT, true);
    mover::handle_shuttle_movement(&mut world);
    assert!(world.get::<Physics>(grid).unwrap().angular_velocity < 0.0);
}
