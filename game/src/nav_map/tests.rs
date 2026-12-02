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

use astrocore_ecs::EventWorldExt;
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

fn nav_with(tiles: &[((i32, i32), i32)]) -> NavMap {
    let mut nav = NavMap::default();
    for &((x, y), data) in tiles {
        let origin = (x.div_euclid(8), y.div_euclid(8));
        let chunk = nav
            .chunks
            .entry(origin)
            .or_insert_with(|| NavMapChunk::new(origin));
        chunk.tile_data[tile_index(x.rem_euclid(8), y.rem_euclid(8))] = data;
    }
    nav
}

#[test]
fn neighbouring_walls_share_merged_outline_lines() {
    let wall = FLOOR_MASK | WALL_MASK;
    let one = geometry::build(&nav_with(&[((0, 0), wall)]));
    // Четыре края и диагональ.
    assert_eq!(one.lines.len(), 5);
    assert!(one.rects.is_empty());
    // Две стены рядом (и через границу чанка): верх и низ сливаются, общий край пропадает.
    let two = geometry::build(&nav_with(&[((7, 0), wall), ((8, 0), wall)]));
    assert_eq!(two.lines.len(), 2 + 2 + 2);
    assert!(
        two.lines
            .contains(&(Vec2::new(7.0, 0.0), Vec2::new(9.0, 0.0)))
    );
    // Тонкая стена — прямоугольник; шлюз во всю клетку — прямоугольник и черта.
    let thin = geometry::build(&nav_with(&[((0, 0), 1 << components::WALL)]));
    assert_eq!((thin.lines.len(), thin.rects.len()), (0, 1));
    let door = geometry::build(&nav_with(&[((0, 0), AIRLOCK_MASK)]));
    assert_eq!((door.lines.len(), door.rects.len()), (1, 1));
}

#[test]
fn the_rendered_map_shows_walls_and_beacon_labels() {
    let mut world = crate::testing::world_with(PROTOTYPES);
    let grid = crate::testing::station(&mut world);
    crate::testing::spawn_at(&mut world, "TestWall", grid, 8, 8);
    crate::testing::spawn_at(&mut world, "TestNavBeacon", grid, 2, 2);
    let station = world.spawn(crate::stations::StationData::default()).id();
    crate::stations::add_grid_to_station(&mut world, station, grid, None);
    let view = render::NavMapView {
        range: 8.0,
        ..Default::default()
    };
    let frame = render::render_nav_map(
        &world,
        grid,
        64,
        &view,
        None,
        &[],
        &render::BlipImages::default(),
        &render::NavMapLayers::default(),
        false,
    );
    // Середина карты — середина 16×16 клеток: (8, 8); стена у самого центра картинки.
    assert_eq!(frame.pixel(32, 32), [102, 217, 102, 255]);
    assert_eq!(frame.labels.len(), 1);
    assert_eq!(frame.labels[0].text, "station-beacon-bridge");
}

#[test]
fn station_maps_choose_the_largest_station_grid_and_nukeops_the_target() {
    let mut world = crate::testing::world_with(
        r#"
- type: entity
  id: TestStationMap
  components:
  - type: StationMap
    initializeWithStation: true
- type: entity
  id: TestNukeopsMap
  components:
  - type: StationMap
    initializeWithStation: true
  - type: NukeopsStationMap
"#,
    );
    let grid = crate::testing::station(&mut world);
    let station = world.spawn(crate::stations::StationData::default()).id();
    crate::stations::add_grid_to_station(&mut world, station, grid, None);
    let map = crate::testing::spawn_at(&mut world, "TestStationMap", grid, 1, 1);
    assert_eq!(
        world.get::<StationMap>(map).unwrap().target_grid,
        Some(grid)
    );
    // Без правила оперативников — никакой запасной карты.
    let nukeops = crate::testing::spawn_at(&mut world, "TestNukeopsMap", grid, 1, 1);
    assert_eq!(world.get::<StationMap>(nukeops).unwrap().target_grid, None);
    // Смотрящий запоминается при открытии.
    let user = world.spawn_empty().id();
    world.raise(
        map,
        &mut astrocore_ui::BoundUiOpened {
            entity: map,
            key: STATION_MAP_UI_KEY.into(),
            actor: user,
        },
    );
    assert_eq!(world.get::<StationMapUser>(user).map(|u| u.map), Some(map));
}

#[test]
fn configuring_a_beacon_updates_it_the_warp_point_and_the_map() {
    let mut world = crate::testing::world_with(
        r#"
- type: entity
  id: TestConfigurableBeacon
  components:
  - type: Transform
    anchored: true
  - type: NavMapBeacon
    text: Old
  - type: ConfigurableNavMapBeacon
  - type: WarpPoint
"#,
    );
    let grid = crate::testing::station(&mut world);
    let station = world.spawn(crate::stations::StationData::default()).id();
    crate::stations::add_grid_to_station(&mut world, station, grid, None);
    let beacon = crate::testing::spawn_at(&mut world, "TestConfigurableBeacon", grid, 1, 1);
    assert_eq!(
        world
            .get::<crate::ghost::WarpPoint>(beacon)
            .unwrap()
            .location
            .as_deref(),
        Some("Old")
    );
    let actor = world.spawn_empty().id();
    beacons::on_configure(
        &mut world,
        beacon,
        actor,
        &NavMapBeaconConfigure {
            text: Some("Bar".into()),
            enabled: true,
            color: "#FF0000".into(),
        },
    );
    assert_eq!(
        world
            .get::<crate::ghost::WarpPoint>(beacon)
            .unwrap()
            .location
            .as_deref(),
        Some("Bar")
    );
    let nav = world.get::<NavMap>(grid).unwrap();
    assert_eq!(nav.beacons[&beacon.to_bits()].color, "#FF0000");
    // Выключенный маяк исчезает с карты.
    beacons::on_configure(
        &mut world,
        beacon,
        actor,
        &NavMapBeaconConfigure {
            text: Some("Bar".into()),
            enabled: false,
            color: "#FF0000".into(),
        },
    );
    assert!(world.get::<NavMap>(grid).unwrap().beacons.is_empty());
}

#[test]
fn regions_flood_the_room_behind_walls_and_merge_into_rectangles() {
    use regions::{NavMapRegionProperties, flood_fill, flood_next_enqueued, merged_region_tiles};
    // Комната 3×2 пола, справа стена на (3, 0), за ней пол (4, 0).
    let wall = FLOOR_MASK | WALL_MASK;
    let mut tiles = Vec::new();
    for x in 0..3 {
        for y in 0..2 {
            tiles.push(((x, y), FLOOR_MASK));
        }
    }
    tiles.push(((3, 0), wall));
    tiles.push(((4, 0), FLOOR_MASK));
    let mut nav = nav_with(&tiles);
    let properties = NavMapRegionProperties::new("key", [(0, 0)].into_iter().collect());
    let (flooded, chunks) = flood_fill(&nav, &properties);
    assert_eq!(flooded.len(), 6);
    assert!(!flooded.contains(&(4, 0)));
    assert_eq!(chunks.len(), 1);
    assert_eq!(merged_region_tiles(&flooded), vec![((0, 0), (2, 1))]);
    // Предел площади — области нет.
    let small = NavMapRegionProperties {
        max_area: 3,
        ..properties.clone()
    };
    assert!(flood_fill(&nav, &small).0.is_empty());
    // Клиент: состояние ставит область в очередь, заливка — по одной.
    nav.regions.properties.insert(7, properties);
    nav.regions.enqueue(7);
    flood_next_enqueued(&mut nav);
    assert_eq!(
        regions::region_overlays(&nav, "key")[0].1.grid_coords,
        vec![((0, 0), (2, 1))]
    );
    assert!(regions::region_overlays(&nav, "other").is_empty());
    assert!(nav.regions.chunk_to_owners[&(0, 0)].contains(&7));
    assert!(nav.regions.remove(7));
    assert!(nav.regions.chunk_to_owners[&(0, 0)].is_empty());
}

#[test]
fn merged_rectangles_cover_an_l_shape() {
    let tiles = [(0, 0), (1, 0), (2, 0), (0, 1)].into_iter().collect();
    let rects = regions::merged_region_tiles(&tiles);
    assert_eq!(rects, vec![((0, 0), (2, 0)), ((0, 1), (0, 1))]);
}

#[test]
fn blips_are_tinted_pictures_and_skipped_without_one() {
    let mut world = crate::testing::world_with(PROTOTYPES);
    let grid = crate::testing::station(&mut world);
    crate::testing::spawn_at(&mut world, "TestWall", grid, 8, 8);
    let station = world.spawn(crate::stations::StationData::default()).id();
    crate::stations::add_grid_to_station(&mut world, station, grid, None);
    let view = render::NavMapView {
        range: 8.0,
        show_beacons: false,
        ..Default::default()
    };
    let center = render::map_center(&super::geometry::build(world.get::<NavMap>(grid).unwrap()));
    let red = [255, 0, 0, 255];
    let blip = render::NavMapBlip::new(center, render::BEVELED_CIRCLE, red, false);
    let draw = |images: &render::BlipImages| {
        render::render_nav_map(
            &world,
            grid,
            64,
            &view,
            None,
            std::slice::from_ref(&blip),
            images,
            &render::NavMapLayers::default(),
            false,
        )
    };
    // Без картинки — только стена.
    assert_eq!(
        draw(&render::BlipImages::default()).pixel(32, 32),
        [102, 217, 102, 255]
    );
    let mut images = render::BlipImages::default();
    images.insert(
        render::BEVELED_CIRCLE.to_owned(),
        render::BlipImage {
            width: 64,
            height: 64,
            rgba: [255u8; 64 * 64 * 4].to_vec(),
        },
    );
    assert_eq!(draw(&images).pixel(32, 32), red);
}
