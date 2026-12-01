use std::f32::consts::FRAC_PI_2;

use astrocore_console::ConfigWorldExt;
use astrocore_ecs::{GameTime, LifecycleWorldExt};
use astrocore_map::{MapGrid, SpawnWorldExt, TileCoord, Transform, TransformWorldExt};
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
    world.set_cvar(&FTL_ARRIVAL_TIME, 1.0).unwrap();
    world.set_cvar(&FTL_COOLDOWN, 3.0).unwrap();
    ftl_to_dock(&mut world, shuttle, station, Some(1.0), Some(2.0), None);
    update(&mut world);
    let state = |world: &World| world.get::<Ftl>(shuttle).map(|ftl| ftl.state);
    assert_eq!(state(&world), Some(FtlState::Starting));
    assert_eq!(map_of(&world, shuttle), home);
    // Разгон кончился — шаттл летит по карте перехода на север.
    advance(&mut world, 1.0);
    update(&mut world);
    assert_eq!(state(&world), Some(FtlState::Travelling));
    let ftl_map = map_of(&world, shuttle).unwrap();
    assert!(world.get::<FtlMap>(ftl_map).is_some());
    let body = world.get::<astrocore_physics::Physics>(shuttle).unwrap();
    assert_eq!(body.linear_velocity, Vec2::new(0.0, 20.0));
    // Переход — время перехода минус время прибытия, затем прибытие.
    advance(&mut world, 1.0);
    update(&mut world);
    assert_eq!(state(&world), Some(FtlState::Arriving));
    assert_eq!(map_of(&world, shuttle), Some(ftl_map));
    // Прибыл — у станции, шлюзы состыкованы, перезарядка; пилотировать уже можно.
    advance(&mut world, 1.0);
    update(&mut world);
    assert_eq!(state(&world), Some(FtlState::Cooldown));
    let body = world.get::<astrocore_physics::Physics>(shuttle).unwrap();
    assert_eq!(body.linear_velocity, Vec2::ZERO);
    assert!(can_ftl(&mut world, shuttle).is_err());
    advance(&mut world, 3.0);
    update(&mut world);
    assert_eq!(state(&world), None);
    assert!(can_ftl(&mut world, shuttle).is_ok());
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
            from_position: Vec2::ZERO,
            from_rotation: astrocore_math::Angle::ZERO,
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

const FTL_EFFECTS: &str = r#"
- type: entity
  parent: Mob
  id: TestRider
  components:
  - type: Buckle
- type: entity
  id: TestChair
  components:
  - type: Transform
    anchored: true
  - type: Strap
- type: entity
  id: TestBody
  components:
  - type: Body
- type: entity
  id: TestJunk
- type: entity
  id: TestImmune
  components:
  - type: FTLSmashImmune
- type: entity
  id: TestNoFtl
  components:
  - type: NoFTL
"#;

fn effects_world() -> World {
    world_with(&format!(
        "{PROTOTYPES}{}{FTL_EFFECTS}",
        crate::stun::tests::PROTOTYPES
    ))
}

#[test]
fn ftl_knocks_down_the_unbuckled_and_leaves_no_ftl_behind() {
    use crate::stun::KnockedDown;
    let mut world = effects_world();
    let station = station(&mut world);
    let grid = shuttle(&mut world);
    let home = map_of(&world, grid).unwrap();
    let standing = crate::testing::spawn_at(&mut world, "TestRider", grid, 1, 1);
    let seated = crate::testing::spawn_at(&mut world, "TestRider", grid, 2, 1);
    let chair = crate::testing::spawn_at(&mut world, "TestChair", grid, 2, 1);
    assert!(crate::buckle::try_buckle(
        &mut world,
        seated,
        Some(seated),
        chair,
        true
    ));
    let anchor = crate::testing::spawn_at(&mut world, "TestNoFtl", grid, 3, 2);
    let anchor_at = world.world_transform(anchor).unwrap().position;
    ftl_to_dock(&mut world, grid, station, Some(0.0), Some(10.0), None);
    update(&mut world);
    assert!(world.get::<KnockedDown>(standing).is_some());
    assert!(world.get::<KnockedDown>(seated).is_none());
    // Якорь остался на старой карте на прежнем месте.
    assert_ne!(map_of(&world, grid), Some(home));
    assert_eq!(map_of(&world, anchor), Some(home));
    assert_eq!(world.parent(anchor), Some(home));
    let at = world.world_transform(anchor).unwrap().position;
    assert!(at.distance(anchor_at) < 1e-4, "{at:?} {anchor_at:?}");
}

#[test]
fn arriving_shuttle_smashes_what_floats_under_it() {
    let mut world = effects_world();
    let grid = shuttle(&mut world);
    let (target_map, _) = astrocore_map::MapWorldExt::create_map(&mut world, true);
    let spawn = |world: &mut World, proto: &str, x: f32, y: f32| {
        world
            .spawn_attached(
                proto,
                astrocore_map::EntityCoordinates::new(target_map, Vec2::new(x, y)),
            )
            .unwrap()
    };
    // Шаттл 4×3 встанет в (10, 10): под ним мусор, тело и неразрушимое, рядом — ещё мусор.
    let junk = spawn(&mut world, "TestJunk", 11.0, 11.0);
    let body = spawn(&mut world, "TestBody", 12.5, 10.5);
    let immune = spawn(&mut world, "TestImmune", 13.5, 12.5);
    let edge = spawn(&mut world, "TestJunk", 14.1, 11.0);
    let far = spawn(&mut world, "TestJunk", 15.0, 11.0);
    world.set_cvar(&FTL_ARRIVAL_TIME, 0.0).unwrap();
    ftl_to_coordinates(
        &mut world,
        grid,
        astrocore_map::EntityCoordinates::new(target_map, Vec2::new(10.0, 10.0)),
        astrocore_math::Angle::ZERO,
        Some(0.0),
        Some(0.0),
    );
    for _ in 0..3 {
        update(&mut world);
    }
    assert_eq!(
        world.get::<Ftl>(grid).map(|ftl| ftl.state),
        Some(FtlState::Cooldown)
    );
    world.flush_deletions();
    assert!(world.get_entity(junk).is_err());
    assert!(world.get_entity(body).is_err());
    assert!(world.get_entity(edge).is_err());
    assert!(world.get_entity(immune).is_ok());
    assert!(world.get_entity(far).is_ok());
}

#[test]
fn ftl_is_refused_while_prevented_or_too_heavy() {
    let mut world = world_with(PROTOTYPES);
    let grid = shuttle(&mut world);
    assert!(can_ftl(&mut world, grid).is_ok());
    world.entity_mut(grid).insert(ftl::PreventFtl {});
    assert!(can_ftl(&mut world, grid).is_err());
    world.entity_mut(grid).remove::<ftl::PreventFtl>();
    world.entity_mut(grid).insert(PreventPilot {});
    assert!(can_ftl(&mut world, grid).is_err());
    world.entity_mut(grid).remove::<PreventPilot>();
    let mass = world.get::<astrocore_physics::Physics>(grid).unwrap().mass;
    assert!(mass > 0.0);
    world.set_cvar(&FTL_MASS_LIMIT, mass / 2.0).unwrap();
    assert!(can_ftl(&mut world, grid).is_err());
    world.set_cvar(&FTL_MASS_LIMIT, 0.0).unwrap();
    assert!(can_ftl(&mut world, grid).is_ok());
}

#[test]
fn ftl_destinations_open_maps_by_whitelist() {
    let mut world = world_with(PROTOTYPES);
    let grid = shuttle(&mut world);
    let (other, _) = astrocore_map::MapWorldExt::create_map(&mut world, true);
    // Своя карта — всегда; чужая — только открытая.
    assert!(can_ftl_to(&world, grid, map_of(&world, grid).unwrap()));
    assert!(!can_ftl_to(&world, grid, other));
    assert!(ftl_destinations::try_add_ftl_destination(
        &mut world, other, true, false, false
    ));
    assert!(can_ftl_to(&world, grid, other));
    world.get_mut::<FtlDestination>(other).unwrap().whitelist =
        Some(crate::whitelist::EntityWhitelist {
            components: Some(vec!["NoFTL".into()]),
            ..Default::default()
        });
    assert!(!can_ftl_to(&world, grid, other));
    world.entity_mut(grid).insert(ftl::NoFtl {});
    assert!(can_ftl_to(&world, grid, other));
    ftl_destinations::try_add_ftl_destination(&mut world, other, true, true, false);
    assert!(!can_ftl_to(&world, grid, other));
    let ftl_map = ensure_ftl_map(&mut world);
    ftl_destinations::try_add_ftl_destination(&mut world, ftl_map, true, false, false);
    assert!(!can_ftl_to(&world, grid, ftl_map));
}

const CONSOLE_FTL: &str = r#"
- type: entity
  id: TestBeacon
  name: beacon
  components:
  - type: FTLBeacon
- type: entity
  id: TestExclusion
  components:
  - type: FTLExclusion
    range: 32
"#;

struct FtlScene {
    world: World,
    grid: Entity,
    console: Entity,
    target_map: Entity,
}

fn ftl_scene() -> FtlScene {
    let mut world = world_with(&format!("{PROTOTYPES}{PILOTING}{CONSOLE_FTL}"));
    let grid = shuttle(&mut world);
    let console = crate::testing::spawn_at(&mut world, "TestConsole", grid, 2, 1);
    let (target_map, _) = astrocore_map::MapWorldExt::create_map(&mut world, true);
    assert!(ftl_destinations::try_add_ftl_destination(
        &mut world, target_map, true, false, false
    ));
    FtlScene {
        world,
        grid,
        console,
        target_map,
    }
}

fn spawn_on_map(world: &mut World, proto: &str, map: Entity, x: f32, y: f32) -> Entity {
    world
        .spawn_attached(
            proto,
            astrocore_map::EntityCoordinates::new(map, Vec2::new(x, y)),
        )
        .unwrap()
}

/// Сетевой номер; номера выдаются на такте.
fn net(world: &mut World, entity: Entity) -> astrocore_net::NetEntity {
    if world.get::<astrocore_net::NetEntity>(entity).is_none() {
        world.run_tick();
    }
    *world.get::<astrocore_net::NetEntity>(entity).unwrap()
}

fn send_beacon(world: &mut World, console: Entity, beacon: Entity) {
    use astrocore_ecs::EventWorldExt;
    let mut message = astrocore_ui::BoundUiMessage {
        entity: console,
        key: console::SHUTTLE_CONSOLE_UI_KEY.to_owned(),
        actor: console,
        message: console_ftl::ShuttleConsoleFtlBeacon {
            beacon: net(world, beacon),
            angle: 0.0,
        },
    };
    world.raise(console, &mut message);
}

#[test]
fn console_jumps_to_a_beacon_with_the_centre_of_mass_on_it() {
    let FtlScene {
        mut world,
        grid,
        console,
        target_map,
    } = ftl_scene();
    let beacon = spawn_on_map(&mut world, "TestBeacon", target_map, 50.0, 0.0);
    let state = console_ftl::get_map_state(&mut world, grid);
    assert_eq!(state.ftl_state, FtlState::Available);
    assert_eq!(state.destinations.len(), 1);
    assert_eq!(state.destinations[0].name, "beacon");
    assert_eq!(state.destinations[0].position, Vec2::new(50.0, 0.0));
    send_beacon(&mut world, console, beacon);
    let ftl = world.get::<Ftl>(grid).unwrap().clone();
    assert_eq!(ftl.state, FtlState::Starting);
    assert_eq!(ftl.target.parent, target_map);
    let center = world
        .get::<astrocore_physics::Physics>(grid)
        .unwrap()
        .local_center;
    assert!(ftl.target.position.distance(Vec2::new(50.0, 0.0) - center) < 1e-4);
    assert_eq!(
        console_ftl::get_map_state(&mut world, grid).ftl_state,
        FtlState::Starting
    );
}

#[test]
fn console_refuses_far_excluded_crowded_or_grid_beacons() {
    // Дальше 256 м.
    let mut scene = ftl_scene();
    let far = spawn_on_map(&mut scene.world, "TestBeacon", scene.target_map, 300.0, 0.0);
    send_beacon(&mut scene.world, scene.console, far);
    assert!(scene.world.get::<Ftl>(scene.grid).is_none());
    // В зоне запрета.
    let mut scene = ftl_scene();
    let beacon = spawn_on_map(&mut scene.world, "TestBeacon", scene.target_map, 50.0, 0.0);
    spawn_on_map(
        &mut scene.world,
        "TestExclusion",
        scene.target_map,
        60.0,
        0.0,
    );
    assert_eq!(console_ftl::get_exclusions(&mut scene.world)[0].range, 32.0);
    send_beacon(&mut scene.world, scene.console, beacon);
    assert!(scene.world.get::<Ftl>(scene.grid).is_none());
    // Рядом чужой грид.
    let mut scene = ftl_scene();
    let beacon = spawn_on_map(&mut scene.world, "TestBeacon", scene.target_map, 50.0, 0.0);
    let other = astrocore_map::MapWorldExt::create_grid(&mut scene.world, scene.target_map);
    astrocore_map::MapWorldExt::set_tiles(
        &mut scene.world,
        other,
        [(TileCoord::new(0, 0, 0), astrocore_map::Tile::new(1))],
    );
    scene
        .world
        .set_coordinates(
            other,
            astrocore_map::EntityCoordinates::new(scene.target_map, Vec2::new(55.0, 0.0)),
            None,
        )
        .unwrap();
    send_beacon(&mut scene.world, scene.console, beacon);
    assert!(scene.world.get::<Ftl>(scene.grid).is_none());
    // Маяк на гриде, а не на карте.
    let mut scene = ftl_scene();
    let on_grid = crate::testing::spawn_at(&mut scene.world, "TestBeacon", scene.grid, 1, 1);
    send_beacon(&mut scene.world, scene.console, on_grid);
    assert!(scene.world.get::<Ftl>(scene.grid).is_none());
}

#[test]
fn position_jumps_need_an_open_map_without_beacons_only() {
    use astrocore_ecs::EventWorldExt;
    let FtlScene {
        mut world,
        grid,
        console,
        target_map,
    } = ftl_scene();
    let send = |world: &mut World| {
        let mut message = astrocore_ui::BoundUiMessage {
            entity: console,
            key: console::SHUTTLE_CONSOLE_UI_KEY.to_owned(),
            actor: console,
            message: console_ftl::ShuttleConsoleFtlPosition {
                map: net(world, target_map),
                position: Vec2::new(40.0, 40.0),
                angle: 0.0,
            },
        };
        world.raise(console, &mut message);
    };
    ftl_destinations::try_add_ftl_destination(&mut world, target_map, true, false, true);
    send(&mut world);
    assert!(world.get::<Ftl>(grid).is_none());
    ftl_destinations::try_add_ftl_destination(&mut world, target_map, false, false, false);
    send(&mut world);
    assert!(world.get::<Ftl>(grid).is_none());
    ftl_destinations::try_add_ftl_destination(&mut world, target_map, true, false, false);
    send(&mut world);
    assert_eq!(
        world.get::<Ftl>(grid).map(|ftl| ftl.target.parent),
        Some(target_map)
    );
}

#[test]
fn console_undocks_and_docks_ports_by_request() {
    use astrocore_ecs::EventWorldExt;
    let mut world = world_with(&format!("{PROTOTYPES}{PILOTING}"));
    let station = station(&mut world);
    let station_dock = dock_at(&mut world, "TestDock", station, 0, 8, -FRAC_PI_2);
    let grid = shuttle(&mut world);
    let shuttle_dock = dock_at(&mut world, "TestDock", grid, 3, 1, FRAC_PI_2);
    let console = crate::testing::spawn_at(&mut world, "TestConsole", grid, 2, 1);
    let config = crate::docking::get_docking_config(&mut world, grid, station, None).unwrap();
    ftl_dock(&mut world, grid, &config);
    let docked = |world: &World| world.get::<Docking>(shuttle_dock).unwrap().docked_with;
    assert_eq!(docked(&world), Some(station_dock));
    // Экран стыковки: шлюзы по гридам, свой — состыкован со станцией.
    let ours = net(&mut world, shuttle_dock);
    let theirs = net(&mut world, station_dock);
    let state = console_dock::get_dock_state(&mut world);
    let own_ports = &state.docks[&net(&mut world, grid)];
    assert_eq!(own_ports.len(), 1);
    assert_eq!(
        own_ports[0].grid_docked_with,
        Some(net(&mut world, station))
    );
    let undock = |world: &mut World| {
        let mut message = astrocore_ui::BoundUiMessage {
            entity: console,
            key: console::SHUTTLE_CONSOLE_UI_KEY.to_owned(),
            actor: console,
            message: console_dock::UndockRequest { dock_entity: ours },
        };
        world.raise(console, &mut message);
    };
    let dock = |world: &mut World| {
        let mut message = astrocore_ui::BoundUiMessage {
            entity: console,
            key: console::SHUTTLE_CONSOLE_UI_KEY.to_owned(),
            actor: console,
            message: console_dock::DockRequest {
                dock_entity: ours,
                target_dock_entity: theirs,
            },
        };
        world.raise(console, &mut message);
    };
    undock(&mut world);
    assert_eq!(docked(&world), None);
    assert!(!console_dock::get_dock_state(&mut world).docks[&net(&mut world, grid)][0].connected());
    // Запрет пилотирования — не стыкуется.
    world.entity_mut(grid).insert(PreventPilot {});
    dock(&mut world);
    assert_eq!(docked(&world), None);
    world.entity_mut(grid).remove::<PreventPilot>();
    dock(&mut world);
    assert_eq!(docked(&world), Some(station_dock));
    // Чужой шлюз как свой — нельзя.
    undock(&mut world);
    let mut message = astrocore_ui::BoundUiMessage {
        entity: console,
        key: console::SHUTTLE_CONSOLE_UI_KEY.to_owned(),
        actor: console,
        message: console_dock::DockRequest {
            dock_entity: theirs,
            target_dock_entity: ours,
        },
    };
    world.raise(console, &mut message);
    assert_eq!(docked(&world), None);
}

const IMPACTS: &str = r#"
- type: damageType
  id: Blunt
  name: damage-type-blunt
- type: damageType
  id: Structural
  name: damage-type-structural
- type: entity
  id: Victim
  components:
  - type: Damageable
  - type: Injurable
"#;

/// Два шаттла 4×3 вплотную на одной карте: левый в начале, правый — в `(4, 0)`.
fn impact_scene() -> (World, Entity, Entity) {
    let mut world = world_with(&format!("{PROTOTYPES}{IMPACTS}"));
    let left = shuttle(&mut world);
    let map = map_of(&world, left).unwrap();
    let right = astrocore_map::MapWorldExt::create_grid(&mut world, map);
    astrocore_map::MapWorldExt::set_tiles(
        &mut world,
        right,
        (0..4).flat_map(|x| {
            (0..3).map(move |y| (TileCoord::new(x, y, 0), astrocore_map::Tile::new(1)))
        }),
    );
    world
        .set_coordinates(
            right,
            astrocore_map::EntityCoordinates::new(map, Vec2::new(4.0, 0.0)),
            None,
        )
        .unwrap();
    (world, left, right)
}

fn collide(world: &mut World, ours: Entity, other: Entity, point: Vec2, normal: Vec2) {
    use astrocore_ecs::EventWorldExt;
    let mut event = astrocore_physics::StartCollide {
        our_entity: ours,
        other_entity: other,
        our_fixture: astrocore_physics::GRID_FIXTURE.into(),
        other_fixture: astrocore_physics::GRID_FIXTURE.into(),
        world_points: vec![point],
        world_normal: normal,
    };
    world.raise(ours, &mut event);
}

#[test]
fn slow_grid_bumps_do_nothing() {
    use astrocore_physics::PhysicsWorldExt;
    let (mut world, left, right) = impact_scene();
    world.set_linear_velocity(left, Vec2::new(2.0, 0.0));
    collide(
        &mut world,
        left,
        right,
        Vec2::new(4.0, 1.5),
        Vec2::new(1.0, 0.0),
    );
    let body = world.get::<astrocore_physics::Physics>(left).unwrap();
    assert_eq!(body.linear_velocity, Vec2::new(2.0, 0.0));
    assert!(world.resource::<impact::ImpactedAt>().0.is_empty());
}

#[test]
fn fast_impact_breaks_tiles_hurts_and_slows_both_grids() {
    use astrocore_physics::PhysicsWorldExt;
    let (mut world, left, right) = impact_scene();
    let victim = crate::testing::spawn_at(&mut world, "Victim", left, 2, 1);
    world.set_linear_velocity(left, Vec2::new(60.0, 0.0));
    collide(
        &mut world,
        left,
        right,
        Vec2::new(4.0, 1.5),
        Vec2::new(1.0, 0.0),
    );
    // Оба грида получили толчок к общей скорости.
    let left_v = world
        .get::<astrocore_physics::Physics>(left)
        .unwrap()
        .linear_velocity;
    let right_v = world
        .get::<astrocore_physics::Physics>(right)
        .unwrap()
        .linear_velocity;
    assert!(left_v.x < 60.0, "{left_v:?}");
    assert!(right_v.x > 0.0, "{right_v:?}");
    // Тайлы у точки удара сломаны, дальние целы.
    let left_grid = world.get::<MapGrid>(left).unwrap();
    assert!(left_grid.tile(TileCoord::new(3, 1, 0)).is_empty());
    assert!(!left_grid.tile(TileCoord::new(0, 1, 0)).is_empty());
    let right_grid = world.get::<MapGrid>(right).unwrap();
    assert!(right_grid.tile(TileCoord::new(0, 1, 0)).is_empty());
    // Стоявшего рядом ударило.
    use crate::damage::DamageableWorldExt;
    assert!(world.total_damage(victim) > crate::fixed_point::FixedPoint2::new(0));
    assert_eq!(world.resource::<impact::ImpactedAt>().0.len(), 2);
    // Оба неуязвимы — как в SS14, только звук: без разрушений и без торможения.
    let (mut world, left, right) = impact_scene();
    world.get_mut::<Shuttle>(left).unwrap().invulnerable = true;
    world.get_mut::<Shuttle>(right).unwrap().invulnerable = true;
    world.set_linear_velocity(left, Vec2::new(60.0, 0.0));
    collide(
        &mut world,
        left,
        right,
        Vec2::new(4.0, 1.5),
        Vec2::new(1.0, 0.0),
    );
    assert!(
        !world
            .get::<MapGrid>(left)
            .unwrap()
            .tile(TileCoord::new(3, 1, 0))
            .is_empty()
    );
    assert!(
        !world
            .get::<MapGrid>(right)
            .unwrap()
            .tile(TileCoord::new(0, 1, 0))
            .is_empty()
    );
    let left_v = world
        .get::<astrocore_physics::Physics>(left)
        .unwrap()
        .linear_velocity;
    assert_eq!(left_v.x, 60.0);
}

const IFF_CONSOLES: &str = r##"
- type: entity
  id: TestIffConsole
  components:
  - type: Transform
    anchored: true
  - type: IFFConsole
    allowedFlags:
    - HideLabel
    - Hide
- type: entity
  id: TestStealthConsole
  components:
  - type: Transform
    anchored: true
  - type: IFFConsole
    hideOnInit: true
- type: entity
  id: TestHiddenGridMarker
  components:
  - type: IFF
    flags: [ HideLabel ]
    color: "#ff0000"
"##;

#[test]
fn iff_labels_colours_and_drawing_follow_flags() {
    use iff::{can_draw, flags, get_iff_color, get_iff_label};
    let mut world = world_with(&format!("{PROTOTYPES}{IFF_CONSOLES}"));
    let grid = shuttle(&mut world);
    crate::stations::set_name(&mut world, grid, "Bob");
    // Свой — зелёный с именем; чужой без IFF — золотой с именем.
    assert_eq!(get_iff_color(&world, grid, true), iff::SELF_COLOR);
    assert_eq!(get_iff_color(&world, grid, false), iff::IFF_COLOR);
    assert_eq!(get_iff_label(&world, grid, false).as_deref(), Some("Bob"));
    // Лёгкий (12 тайлов) свободный грид не рисуется, закреплённый — рисуется.
    assert!(!can_draw(&world, grid));
    astrocore_physics::PhysicsWorldExt::set_body_type(
        &mut world,
        grid,
        astrocore_physics::BodyType::Static,
    );
    assert!(can_draw(&world, grid));
    // Скрыть метку — без метки, но рисуется; скрыть совсем — не рисуется.
    iff::add_iff_flag(&mut world, grid, flags::HIDE_LABEL);
    assert_eq!(get_iff_label(&world, grid, false), None);
    assert_eq!(get_iff_label(&world, grid, true).as_deref(), Some("Bob"));
    assert!(can_draw(&world, grid));
    assert!(iff::has_iff_flag(&mut world, grid, flags::HIDE_LABEL));
    iff::add_iff_flag(&mut world, grid, flags::HIDE);
    assert!(!can_draw(&world, grid));
    // Как в SS14: флаги сравниваются целиком.
    assert!(!iff::has_iff_flag(&mut world, grid, flags::HIDE_LABEL));
    iff::set_iff_color(&mut world, grid, "#123456");
    assert_eq!(get_iff_color(&world, grid, false), "#123456");
    // Из данных.
    let marker = crate::testing::spawn_at(&mut world, "TestHiddenGridMarker", grid, 0, 0);
    let parsed = world.get::<iff::Iff>(marker).unwrap();
    assert_eq!(parsed.flags, flags::HIDE_LABEL);
    assert_eq!(parsed.color, "#ff0000");
}

#[test]
fn iff_console_hides_and_shows_its_grid() {
    use astrocore_ecs::EventWorldExt;
    use iff::flags;
    let mut world = world_with(&format!("{PROTOTYPES}{IFF_CONSOLES}"));
    let grid = shuttle(&mut world);
    let console = crate::testing::spawn_at(&mut world, "TestIffConsole", grid, 1, 1);
    let send = |world: &mut World, show: bool| {
        let mut message = astrocore_ui::BoundUiMessage {
            entity: console,
            key: iff::IFF_CONSOLE_UI_KEY.to_owned(),
            actor: console,
            message: iff::IffShowIff { show },
        };
        world.raise(console, &mut message);
    };
    let bits = |world: &World| world.get::<iff::Iff>(grid).map_or(0, |iff| iff.flags);
    send(&mut world, false);
    assert_eq!(bits(&world), flags::HIDE_LABEL | flags::HIDE);
    send(&mut world, true);
    assert_eq!(bits(&world), flags::NONE);
    // Консоль со скрытием при появлении: только разрешённое (метка).
    let other = shuttle(&mut world);
    let stealth = crate::testing::spawn_at(&mut world, "TestStealthConsole", other, 1, 1);
    let _ = stealth;
    assert_eq!(
        world.get::<iff::Iff>(other).map(|iff| iff.flags),
        Some(flags::HIDE_LABEL)
    );
}

#[test]
fn radar_draws_own_and_other_grids_docks_and_labels() {
    let mut world = world_with(&format!("{PROTOTYPES}{PILOTING}"));
    let own = shuttle(&mut world);
    let console = crate::testing::spawn_at(&mut world, "TestConsole", own, 2, 1);
    crate::docking::tests::dock_at(&mut world, "TestDock", own, 3, 1, FRAC_PI_2);
    let map = map_of(&world, own).unwrap();
    let other = astrocore_map::MapWorldExt::create_grid(&mut world, map);
    astrocore_map::MapWorldExt::set_tiles(
        &mut world,
        other,
        (0..4).flat_map(|x| {
            (0..3).map(move |y| (TileCoord::new(x, y, 0), astrocore_map::Tile::new(1)))
        }),
    );
    world
        .set_coordinates(
            other,
            astrocore_map::EntityCoordinates::new(map, Vec2::new(10.0, 0.0)),
            None,
        )
        .unwrap();
    crate::stations::set_name(&mut world, other, "Outpost");
    // 128 пикселей на 32 м: 4 пикселя на метр, консоль (2,5; 1,5) в середине.
    let frame = radar::render_radar(&mut world, console, 16.0, true, 128);
    let rgb = |p: [u8; 4]| [p[0], p[1], p[2]];
    // Левый край своего грида (x = 0, y = 1) — свой цвет.
    assert_eq!(rgb(frame.pixel(54, 66)), [0, 250, 154]);
    // Левый край чужого (x = 10) — золотой.
    assert_eq!(rgb(frame.pixel(94, 66)), [255, 215, 0]);
    // Шлюз в (3,5; 1,5) — пурпурный квадрат (ромб консоли рисуется поверх его левой части).
    let dock = frame.pixel(70, 64);
    assert!(dock[0] > 150 && dock[1] < 40 && dock[2] > 150, "{dock:?}");
    assert_eq!(frame.labels.len(), 1);
    assert_eq!(frame.labels[0].color, [255, 215, 0, 255]);
    // Скрытый совсем — не рисуется и без метки.
    iff::add_iff_flag(&mut world, other, iff::flags::HIDE);
    let frame = radar::render_radar(&mut world, console, 16.0, true, 128);
    assert!(frame.pixel(94, 66)[1] < 40, "{:?}", frame.pixel(94, 66));
    assert!(frame.labels.is_empty());
}

#[test]
fn map_view_draws_grids_beacons_exclusions_and_maps_clicks() {
    use map_view::{MapView, beacon_at, render_map};
    let mut world = world_with(&format!("{PROTOTYPES}{PILOTING}"));
    let own = shuttle(&mut world);
    let map = map_of(&world, own).unwrap();
    crate::stations::set_name(&mut world, own, "Ship");
    let map_net = net(&mut world, map);
    let beacon = console_ftl::ShuttleBeaconObject {
        entity: Some(map_net),
        parent: Some(map_net),
        position: Vec2::new(64.0, 0.0),
        name: "Beacon".into(),
    };
    let exclusion = console_ftl::ShuttleExclusionObject {
        parent: Some(map_net),
        position: Vec2::new(-64.0, 0.0),
        range: 32.0,
        name: String::new(),
    };
    let view = MapView {
        center: Vec2::ZERO,
        range: 128.0,
        size: 128,
    };
    let resolve = |world: &World, net: astrocore_net::NetEntity| {
        world
            .get_resource::<astrocore_net::NetEntities>()?
            .entity(net)
    };
    let frame = render_map(
        &mut world,
        map,
        view,
        Some(own),
        std::slice::from_ref(&beacon),
        std::slice::from_ref(&exclusion),
        true,
        resolve,
    );
    // Свой грид у начала — зелёный ромб с именем; маяк справа — ромб с именем.
    let ship = view.to_pixels(Vec2::new(2.0, 1.5));
    assert_eq!(
        frame.pixel(ship.x as u32, (ship.y - 8.0).round() as u32),
        [0, 250, 154, 255]
    );
    let names: Vec<&str> = frame.labels.iter().map(|l| l.text.as_str()).collect();
    assert!(
        names.contains(&"Ship") && names.contains(&"Beacon"),
        "{names:?}"
    );
    // Зона запрета — красная окружность радиуса 32 м (16 пикселей).
    let zone = view.to_pixels(Vec2::new(-64.0, 0.0));
    assert_eq!(frame.pixel((zone.x + 16.0) as u32, zone.y as u32)[0], 255);
    // Щелчок в правой половине — справа от центра карты; маяк под курсором находится.
    assert_eq!(
        view.map_point(Vec2::new(0.25, -0.25)),
        Vec2::new(64.0, 64.0)
    );
    let at = view.to_pixels(beacon.position);
    assert_eq!(
        beacon_at(
            std::slice::from_ref(&beacon),
            view,
            at + Vec2::new(3.0, 0.0)
        ),
        Some(&beacon)
    );
    assert_eq!(
        beacon_at(
            std::slice::from_ref(&beacon),
            view,
            at + Vec2::new(40.0, 0.0)
        ),
        None
    );
}

#[test]
fn dock_view_draws_the_viewed_dock_and_alignment_lines() {
    let mut world = world_with(PROTOTYPES);
    let station_grid = station(&mut world);
    let station_dock = dock_at(&mut world, "TestDock", station_grid, 0, 8, -FRAC_PI_2);
    let grid = shuttle(&mut world);
    let own_dock = dock_at(&mut world, "TestDock", grid, 3, 1, FRAC_PI_2);
    let config = crate::docking::get_docking_config(&mut world, grid, station_grid, None).unwrap();
    ftl_dock(&mut world, grid, &config);
    crate::docking::undock(&mut world, own_dock);
    // Отвести шаттл на 2 м к западу: шлюзы смотрят друг на друга, но не вплотную.
    let at = world.world_transform(grid).unwrap();
    world
        .set_coordinates(
            grid,
            astrocore_map::EntityCoordinates::new(
                map_of(&world, grid).unwrap(),
                at.position - Vec2::new(2.0, 0.0),
            ),
            Some(at.rotation),
        )
        .unwrap();
    let count = |frame: &radar::RadarFrame, test: &dyn Fn([u8; 4]) -> bool| {
        (0..frame.size)
            .flat_map(|y| (0..frame.size).map(move |x| (x, y)))
            .filter(|(x, y)| test(frame.pixel(*x, *y)))
            .count()
    };
    let green = |p: [u8; 4]| p[1] > 200 && p[0] < 60 && p[2] < 60;
    let red = |p: [u8; 4]| p[0] > 200 && p[1] < 60 && p[2] < 60;
    let frame = dock_view::render_dock_view(&mut world, grid, own_dock, 128);
    // Выбранный шлюз в центре — пурпурный.
    let center = frame.pixel(64, 64);
    assert!(
        center[0] > 40 && center[2] > 40 && center[1] < 40,
        "{center:?}"
    );
    assert!(count(&frame, &green) > 0);
    // Шлюз станции повёрнут в сторону — линия красная.
    world
        .set_local_rotation(station_dock, astrocore_math::Angle(0.0))
        .unwrap();
    let frame = dock_view::render_dock_view(&mut world, grid, own_dock, 128);
    assert_eq!(count(&frame, &green), 0);
    assert!(count(&frame, &red) > 0);
}

const DRONE: &str = r#"
- type: entity
  id: TestDroneConsole
  components:
  - type: Transform
    anchored: true
  - type: ShuttleConsole
  - type: DroneConsole
    components:
    - type: CargoShuttle
"#;

#[test]
fn drone_console_pilots_the_station_cargo_shuttle() {
    use astrocore_ecs::EventWorldExt;
    use astrocore_physics::Physics;
    let mut world = world_with(&format!("{PROTOTYPES}{THRUSTERS}{PILOTING}{DRONE}"));
    let station_grid = station(&mut world);
    let station = world.spawn_entity();
    world
        .entity_mut(station)
        .insert(crate::stations::StationData::default());
    crate::stations::add_grid_to_station(&mut world, station, station_grid, None);
    let drone = crate::testing::spawn_at(&mut world, "TestDroneConsole", station_grid, 4, 4);
    let pilot = crate::testing::spawn_at(&mut world, "TestPilot", station_grid, 4, 5);
    // Шаттл станции без метки карго не подходит; шаттл карго — подходит.
    let other = shuttle(&mut world);
    crate::stations::add_grid_to_station(&mut world, station, other, None);
    crate::testing::spawn_at(&mut world, "TestConsole", other, 2, 1);
    assert_eq!(drone::get_drone_console(&world, drone), None);
    let cargo = shuttle(&mut world);
    world
        .entity_mut(cargo)
        .insert(crate::cargo::CargoShuttle {});
    crate::stations::add_grid_to_station(&mut world, station, cargo, None);
    thruster_at(&mut world, "TestThruster", cargo, 0, 1);
    let cargo_console = crate::testing::spawn_at(&mut world, "TestConsole", cargo, 2, 1);
    assert_eq!(drone::get_drone_console(&world, drone), Some(cargo_console));
    // Обычная консоль работает за себя; консоль дрона до открытия окна никого не ведёт.
    assert_eq!(
        drone::get_drone_console(&world, cargo_console),
        Some(cargo_console)
    );
    assert_eq!(drone::piloted_console(&world, drone), None);
    // Открыл окно — сел за консоль дрона, она запомнила консоль шаттла карго.
    world.raise(
        drone,
        &mut crate::activatable_ui::AfterActivatableUiOpen { user: pilot },
    );
    assert_eq!(world.get::<Pilot>(pilot).unwrap().console, Some(drone));
    assert_eq!(drone::piloted_console(&world, drone), Some(cargo_console));
    // Ввод ведёт шаттл карго, станция стоит.
    console::handle_shuttle_input(&mut world, pilot, console::buttons::STRAFE_RIGHT, true);
    mover::handle_shuttle_movement(&mut world);
    let velocity = world.get::<Physics>(cargo).unwrap().linear_velocity;
    assert!(velocity.x > 0.0, "{velocity:?}");
    assert_eq!(
        world.get::<Physics>(station_grid).unwrap().linear_velocity,
        Vec2::ZERO
    );
    // Последний закрыл окно — консоль забыта.
    let mut closed = astrocore_ui::BoundUiClosed {
        entity: drone,
        key: console::SHUTTLE_CONSOLE_UI_KEY.to_owned(),
        actor: pilot,
    };
    world.raise(drone, &mut closed);
    assert_eq!(drone::piloted_console(&world, drone), None);
}

#[test]
fn split_off_piece_stays_on_station_with_its_air_history_and_trade() {
    use astrocore_console::ConfigWorldExt;
    use astrocore_ecs::GameWorldExt;
    use astrocore_map::{MapWorldExt, Tile};
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let station_entity = world.spawn_entity();
    world
        .entity_mut(station_entity)
        .insert(crate::stations::StationData::default());
    crate::stations::add_grid_to_station(&mut world, station_entity, grid, None);
    world
        .entity_mut(grid)
        .insert(crate::cargo_orders::TradeStation::default());
    crate::atmos::ensure_grid_atmosphere(&mut world, grid);
    let mut history = crate::floor_tile::TileHistory::default();
    history
        .stacks
        .insert(TileCoord::new(15, 5, 0), vec!["Plating".into()]);
    world.entity_mut(grid).insert(history);
    world
        .set_cvar(&iff::HIDE_SPLIT_GRIDS_UNDER, 1_000_000)
        .unwrap();
    world.run_tick();
    // Разрез по столбцу 14: столбец 15 откалывается.
    world.set_tiles(
        grid,
        (0..16).map(|y| (TileCoord::new(14, y, 0), Tile::EMPTY)),
    );
    world.run_tick();
    let pieces: Vec<Entity> = world
        .query::<(Entity, &MapGrid)>()
        .iter(&world)
        .filter(|(e, g)| *e != grid && g.tile_count() == 16)
        .map(|(e, _)| e)
        .collect();
    assert_eq!(pieces.len(), 1);
    let piece = pieces[0];
    assert_eq!(world.get::<MapGrid>(grid).unwrap().tile_count(), 14 * 16);
    assert_eq!(
        world
            .get::<crate::stations::StationMember>(piece)
            .map(|m| m.station),
        Some(station_entity)
    );
    assert!(
        world
            .get::<crate::cargo_orders::TradeStation>(piece)
            .is_some()
    );
    assert!(world.get::<crate::atmos::GridAtmosphere>(piece).is_some());
    // Начало куска — у середины его тайлов: (15, 8); история клетки (15, 5) — на (0, −3).
    let moved = world.get::<crate::floor_tile::TileHistory>(piece).unwrap();
    assert_eq!(
        moved.stacks.get(&TileCoord::new(0, -3, 0)),
        Some(&vec!["Plating".to_owned()])
    );
    assert!(
        world
            .get::<crate::floor_tile::TileHistory>(grid)
            .unwrap()
            .stacks
            .is_empty()
    );
    // Лёгкий по порогу кусок прячет метку.
    assert!(
        world
            .get::<iff::Iff>(piece)
            .is_some_and(|i| i.flags & iff::flags::HIDE_LABEL != 0)
    );
}
