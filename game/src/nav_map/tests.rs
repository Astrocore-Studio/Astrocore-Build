use astrocore_map::{MapCoordinates, TransformWorldExt};
use astrocore_math::Vec2;

use super::*;

#[test]
fn location_is_described_by_the_nearest_enabled_beacon() {
    let mut world = crate::testing::world_with(
        r#"
- type: entity
  id: TestBeacon
  components:
  - type: ConfigurableNavMapBeacon
  - type: NavMapBeacon
    text: Bridge
"#,
    );
    let grid = crate::testing::station(&mut world);
    let map = world.map_coordinates(grid).unwrap().map;
    let here = MapCoordinates::new(map, Vec2::new(2.0, 2.0));
    assert_eq!(
        nearest_beacon_string(&mut world, here),
        "nav-beacon-pos-no-beacons"
    );
    crate::testing::spawn_at(&mut world, "TestBeacon", grid, 1, 1);
    assert_eq!(
        nearest_beacon_string(&mut world, here),
        "nav-beacon-pos-format"
    );
    let far = MapCoordinates::new(map, Vec2::new(60.0, 2.0));
    assert_eq!(
        nearest_beacon_string(&mut world, far),
        "nav-beacon-pos-format-direction"
    );
}

const PROTOTYPES: &str = r#"
- type: entity
  id: TestWall
  components:
  - type: Transform
    anchored: true
  - type: Airtight
  - type: Wall
- type: entity
  id: TestDoor
  components:
  - type: Transform
    anchored: true
  - type: Airtight
  - type: NavMapDoor
- type: entity
  id: TestNavBeacon
  components:
  - type: Transform
    anchored: true
  - type: NavMapBeacon
    defaultText: station-beacon-bridge
"#;

use astrocore_map::{MapWorldExt, Tile, TileCoord};

use components::{AIRLOCK_MASK, FLOOR_MASK, WALL_MASK, tile_index};

fn tile(world: &World, grid: Entity, x: i32, y: i32) -> i32 {
    let nav = world.get::<NavMap>(grid).unwrap();
    nav.chunks
        .get(&(x.div_euclid(8), y.div_euclid(8)))
        .map_or(0, |c| {
            c.tile_data[tile_index(x.rem_euclid(8), y.rem_euclid(8))]
        })
}

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

#[test]
fn the_station_grid_maps_floors_walls_and_airlocks() {
    let mut world = crate::testing::world_with(PROTOTYPES);
    let grid = crate::testing::station(&mut world);
    crate::testing::spawn_at(&mut world, "TestWall", grid, 1, 1);
    let station = world.spawn(crate::stations::StationData::default()).id();
    crate::stations::add_grid_to_station(&mut world, station, grid, None);
    // 16×16 клеток — 4 чанка.
    assert_eq!(world.get::<NavMap>(grid).unwrap().chunks.len(), 4);
    assert_eq!(tile(&world, grid, 0, 0), FLOOR_MASK);
    assert_eq!(tile(&world, grid, 1, 1), FLOOR_MASK | WALL_MASK);
    // Дверь после постройки видна шлюзом.
    crate::testing::spawn_at(&mut world, "TestDoor", grid, 9, 9);
    assert_eq!(tile(&world, grid, 9, 9), FLOOR_MASK | AIRLOCK_MASK);
    // Снос пола: клетка пустеет, пустой чанк убирается.
    for x in 8..16 {
        for y in 0..8 {
            world.set_tile(grid, TileCoord::new(x, y, 0), Tile::EMPTY);
        }
    }
    assert_eq!(tile(&world, grid, 9, 1), 0);
    assert_eq!(world.get::<NavMap>(grid).unwrap().chunks.len(), 3);
}

#[test]
fn anchored_beacons_are_on_the_map_and_sent_by_net_number() {
    let mut world = crate::testing::world_with(PROTOTYPES);
    let grid = crate::testing::station(&mut world);
    let station = world.spawn(crate::stations::StationData::default()).id();
    crate::stations::add_grid_to_station(&mut world, station, grid, None);
    let beacon = crate::testing::spawn_at(&mut world, "TestNavBeacon", grid, 3, 4);
    let nav = world.get::<NavMap>(grid).unwrap().clone();
    let data = &nav.beacons[&beacon.to_bits()];
    assert_eq!(data.text, "station-beacon-bridge");
    assert_eq!(data.position, (3.5, 4.5));
    astrocore_ecs::GameWorldExt::run_tick(&mut world);
    let state = net::state_since(&world, &nav, astrocore_ecs::GameTick::ZERO);
    let mut client = NavMap::default();
    net::apply_state(&mut client, state);
    let data = |nav: &NavMap| -> Vec<((i32, i32), Vec<i32>)> {
        nav.chunks
            .iter()
            .map(|(o, c)| (*o, c.tile_data.to_vec()))
            .collect()
    };
    assert_eq!(data(&client), data(&nav));
    assert_eq!(client.beacons.len(), 1);
    // Частичное состояние: только изменённые позже чанки.
    let later = astrocore_ecs::GameTick(u32::MAX);
    let net::NavMapState::Delta {
        modified_chunks,
        all_chunks,
        ..
    } = net::state_since(&world, &nav, later)
    else {
        panic!("ждали частичное состояние");
    };
    assert!(modified_chunks.is_empty());
    assert_eq!(all_chunks.len(), 4);
}
