use astrocore_ecs::LifecycleWorldExt;
use astrocore_map::{
    EntityCoordinates, MapSaveOptions, MapSaveWorldExt, MapWorldExt, SpawnWorldExt, TileCoord,
    Transform,
};
use astrocore_math::Vec2;

use super::*;
use crate::antag_selection::{AntagSelectLocation, AntagSpecifier};
use crate::game_ticker::{GameRule, add_game_rule};
use crate::rule_grids::{AntagGridSpawnPoint, RuleGrids};
use crate::testing::{TempDir, world_with};

const PROTOTYPES: &str = r#"
- type: entity
  id: SpawnPointNukies
  components:
  - type: SpawnPoint
- type: entity
  id: SpawnPointWizard
  components:
  - type: SpawnPoint
  - type: AntagGridSpawnPoint
    whitelist: [ Wizard ]
- type: entity
  id: OutpostRule
  components:
  - type: GameRule
  - type: LoadMapRule
    mapPath: /Maps/outpost.yml
  - type: RuleGrids
- type: entity
  id: ShuttleRule
  components:
  - type: GameRule
  - type: LoadMapRule
    gridPath: /Maps/shuttle.yml
  - type: RuleGrids
- type: entity
  id: BrokenRule
  components:
  - type: GameRule
  - type: LoadMapRule
    gridPath: /Maps/missing.yml
  - type: RuleGrids
"#;

/// Карта с гридом 4×4 и точками появления: общей и только для волшебника.
fn save_files(world: &mut World, dir: &TempDir) {
    let (map, _) = world.create_map(false);
    let grid = world.create_grid(map);
    let tile = world
        .resource::<astrocore_map::TileDefinitions>()
        .tile("Plating")
        .unwrap_or(astrocore_map::Tile::new(1));
    world.set_tiles(
        grid,
        (0..4).flat_map(|x| (0..4).map(move |y| (TileCoord::new(x, y, 0), tile))),
    );
    for (prototype, x) in [("SpawnPointNukies", 1.5), ("SpawnPointWizard", 2.5)] {
        world
            .spawn_attached(prototype, EntityCoordinates::new(grid, Vec2::new(x, 1.5)))
            .unwrap();
    }
    let map_file = world.save_map(map, MapSaveOptions::default()).unwrap();
    std::fs::write(
        dir.path().join("Maps/outpost.yml"),
        astrocore_data::to_yaml_string(&map_file.document),
    )
    .unwrap();
    let grid_file = world.save_grid(grid, MapSaveOptions::default()).unwrap();
    std::fs::write(
        dir.path().join("Maps/shuttle.yml"),
        astrocore_data::to_yaml_string(&grid_file.document),
    )
    .unwrap();
    world.delete_entity(map);
}

fn setup() -> (World, TempDir) {
    let mut world = world_with(PROTOTYPES);
    let dir = TempDir::new();
    save_files(&mut world, &dir);
    dir.mount(&mut world);
    (world, dir)
}

fn locations(world: &mut World, rule: Entity, antag: &str) -> usize {
    let mut event = AntagSelectLocation {
        rule,
        antag: std::sync::Arc::new(AntagSpecifier {
            id: antag.into(),
            ..AntagSpecifier::default()
        }),
        session: None,
        coordinates: Vec::new(),
    };
    world.raise(rule, &mut event);
    event.coordinates.len()
}

#[test]
fn a_map_file_is_loaded_initialized_and_its_grids_are_remembered() {
    let (mut world, _dir) = setup();
    let rule = add_game_rule(&mut world, "OutpostRule", true).unwrap();
    let grids = world.get::<RuleGrids>(rule).unwrap().clone();
    assert_eq!(grids.map_grids.len(), 1);
    let map = world.map_entity(grids.map.unwrap()).unwrap();
    assert!(world.get::<astrocore_map::Map>(map).unwrap().initialized);
    let grid = grids.map_grids[0];
    assert_eq!(world.get::<Transform>(grid).unwrap().map(), Some(map));
    // Общая точка — для всех, точка волшебника — только для него.
    assert_eq!(locations(&mut world, rule, "Nukeops"), 1);
    assert_eq!(locations(&mut world, rule, "Wizard"), 2);
    // Белый список правила отсекает точки без нужного компонента.
    world.get_mut::<RuleGrids>(rule).unwrap().spawner_whitelist = Some(
        astrocore_data::from_node(
            &astrocore_data::parse_yaml("components: [ AntagGridSpawnPoint ]").unwrap(),
        )
        .unwrap(),
    );
    assert_eq!(locations(&mut world, rule, "Wizard"), 1);
    assert!(world.get::<AntagGridSpawnPoint>(grid).is_none());
}

#[test]
fn a_grid_file_gets_a_new_map_and_a_missing_file_ends_the_rule() {
    let (mut world, _dir) = setup();
    let rule = add_game_rule(&mut world, "ShuttleRule", true).unwrap();
    let grids = world.get::<RuleGrids>(rule).unwrap().clone();
    assert_eq!(grids.map_grids.len(), 1);
    assert!(world.get::<GameRule>(rule).is_some());
    assert_eq!(locations(&mut world, rule, "Nukeops"), 1);

    let broken = add_game_rule(&mut world, "BrokenRule", true).unwrap();
    assert!(world.get::<GameRule>(broken).is_none());
    assert!(world.get::<RuleGrids>(broken).unwrap().map.is_none());
}
