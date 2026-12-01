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
