use astrocore_ecs::LifecycleWorldExt;
use astrocore_map::{MapGrid, MapSaveOptions, MapSaveWorldExt, SpawnWorldExt, Transform};
use astrocore_resources::Resources;

use super::*;
use crate::testing::{station, world_with};

struct TempDir(std::path::PathBuf);

impl TempDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "astrocore-gridspawn-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(path.join("Maps")).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const PROTOTYPES: &str = r#"
- type: entity
  id: Station
  components:
  - type: StationData
  - type: GridSpawn
    groups:
      trade: !type:GridSpawnGroup
        addComponents:
        - type: StaticPrice
          price: 5
        paths:
        - /Maps/outpost.yml
      dungeon: !type:DungeonSpawnGroup
        protos: [ Something ]
"#;

fn world_tile(world: &World) -> astrocore_map::Tile {
    world
        .resource::<astrocore_map::TileDefinitions>()
        .tile("Plating")
        .unwrap()
}

/// Грид-шаттл в файле `Maps/outpost.yml`.
fn save_outpost(world: &mut World, dir: &TempDir) {
    // Файлы карт сохраняются до инициализации.
    let (map, _) = world.create_map(false);
    let outpost = world.create_grid(map);
    let tile = world_tile(world);
    world.set_tiles(
        outpost,
        (0..4).flat_map(|x| (0..4).map(move |y| (astrocore_map::TileCoord::new(x, y, 0), tile))),
    );
    world.entity_mut(outpost).insert(MapPreserved {
        components: vec![astrocore_data::parse_yaml("type: Shuttle\n").unwrap()],
        ..MapPreserved::default()
    });
    let saved = world.save_grid(outpost, MapSaveOptions::default()).unwrap();
    std::fs::write(
        dir.0.join("Maps/outpost.yml"),
        astrocore_data::to_yaml_string(&saved.document),
    )
    .unwrap();
    world.delete_entity(map);
}

#[test]
fn trade_outpost_is_loaded_next_to_the_station() {
    let mut world = world_with(PROTOTYPES);
    crate::content::register_cvars(&mut world);
    world
        .resource_mut::<astrocore_map::TileDefinitions>()
        .register("Plating", None, 1);
    let dir = TempDir::new();
    save_outpost(&mut world, &dir);
    let mut resources = Resources::default();
    resources.mount(&dir.0);
    world.insert_resource(resources);

    let home = station(&mut world);
    let station_entity = world
        .spawn_attached(
            "Station",
            astrocore_map::EntityCoordinates::new(home, Vec2::ZERO),
        )
        .unwrap();
    crate::stations::add_grid_to_station(&mut world, station_entity, home, None);
    let component = world.get::<GridSpawn>(station_entity).unwrap().clone();
    // Подземелья пока пропускаются.
    assert_eq!(grid_groups(&component).len(), 1);

    grid_spawns(&mut world, station_entity);
    let grids = world
        .get::<crate::stations::StationData>(station_entity)
        .unwrap()
        .grids
        .clone();
    assert_eq!(grids.len(), 2);
    let outpost = grids[1];
    assert!(world.get::<MapGrid>(outpost).is_some());
    // Рядом со станцией, на её карте.
    let home_map = world.get::<Transform>(home).unwrap().map();
    assert_eq!(world.get::<Transform>(outpost).unwrap().map(), home_map);
    assert!(world.get::<crate::pricing::StaticPrice>(outpost).is_some());
}

#[test]
fn file_stem_drops_folders_and_extension() {
    assert_eq!(file_stem("/Maps/Ruins/derelict.yml"), "derelict");
}

const FILL: &str = r#"
- type: entity
  id: TestDock
  components:
  - type: Docking
- type: entity
  id: TestFillDock
  components:
  - type: Docking
  - type: GridFill
    path: /Maps/pod.yml
    addComponents:
    - type: StaticPrice
      price: 7
"#;

#[test]
fn grid_fill_docks_a_pod_to_its_airlock() {
    use std::f32::consts::FRAC_PI_2;
    let mut world = world_with(&format!("{PROTOTYPES}{FILL}"));
    crate::content::register_cvars(&mut world);
    world
        .resource_mut::<astrocore_map::TileDefinitions>()
        .register("Plating", None, 1);
    let dir = TempDir::new();
    // Капсула 2×2 со шлюзом на восточном краю, смотрящим на восток.
    let (map, _) = world.create_map(false);
    let pod = world.create_grid(map);
    let tile = world_tile(&world);
    world.set_tiles(
        pod,
        (0..2).flat_map(|x| (0..2).map(move |y| (astrocore_map::TileCoord::new(x, y, 0), tile))),
    );
    crate::docking::tests::dock_at(&mut world, "TestDock", pod, 1, 0, FRAC_PI_2);
    let saved = world.save_grid(pod, MapSaveOptions::default()).unwrap();
    std::fs::write(
        dir.0.join("Maps/pod.yml"),
        astrocore_data::to_yaml_string(&saved.document),
    )
    .unwrap();
    world.delete_entity(map);
    let mut resources = Resources::default();
    resources.mount(&dir.0);
    world.insert_resource(resources);

    let home = station(&mut world);
    let station_entity = world
        .spawn_attached(
            "Station",
            astrocore_map::EntityCoordinates::new(home, Vec2::ZERO),
        )
        .unwrap();
    crate::stations::add_grid_to_station(&mut world, station_entity, home, None);
    // Шлюз станции на западном краю смотрит на запад.
    let airlock =
        crate::docking::tests::dock_at(&mut world, "TestFillDock", home, 0, 8, -FRAC_PI_2);
    grid_fill(&mut world, airlock);
    let docked = world
        .get::<crate::docking::Docking>(airlock)
        .unwrap()
        .docked_with
        .expect("капсула пристыкована");
    let pod = world
        .get::<Transform>(docked)
        .and_then(Transform::grid)
        .unwrap();
    assert_ne!(pod, home);
    assert_eq!(
        world.get::<Transform>(pod).unwrap().map(),
        world.get::<Transform>(home).unwrap().map()
    );
    assert!(
        world
            .get::<crate::stations::StationData>(station_entity)
            .unwrap()
            .grids
            .contains(&pod)
    );
    assert!(world.get::<crate::pricing::StaticPrice>(pod).is_some());
}
