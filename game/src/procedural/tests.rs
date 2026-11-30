use astrocore_ecs::LifecycleWorldExt;

use super::*;
use crate::testing::world_with;

const PROTOTYPES: &str = r#"
- type: dungeonConfig
  id: Blob
  layers:
  - !type:NoiseDunGen
    tileCap: 100
    capStd: 0
    layers:
    - tile: FloorAsteroidSand
      threshold: -1.0
      noise:
        frequency: 0.02
        fractalType: FBm
  - !type:BiomeDunGen
    biomeTemplate: Rocky
  - !type:OreDunGen
    replacement: AsteroidRock
    entity: OreVein
    count: 2
    minGroupSize: 3
    maxGroupSize: 3
- type: dungeonConfig
  id: Holes
  layers:
  - !type:NoiseDunGen
    tileCap: 500
    capStd: 32
    iterations: 3
    layers:
    - tile: FloorAsteroidSand
      threshold: 0.3
      noise:
        frequency: 0.155
        fractalType: FBm
        octaves: 2
  - !type:WormCorridorDunGen
- type: biomeTemplate
  id: Rocky
  layers:
  - !type:BiomeEntityLayer
    threshold: -1.0
    allowedTiles: [ FloorAsteroidSand ]
    entities: [ AsteroidRock ]
  - !type:BiomeTileLayer
    threshold: -1.0
    tile: FloorAsteroidSand
- type: biomeTemplate
  id: Blocked
  layers:
  - !type:BiomeEntityLayer
    threshold: -1.0
    allowedTiles: [ FloorAsteroidSand ]
    entities: [ AsteroidRock ]
  - !type:BiomeDecalLayer
    threshold: -1.0
    divisions: 2
    allowedTiles: [ FloorAsteroidSand ]
    decals: [ Rock01 ]
- type: oreDunGen
  id: OreIron
  replacement: AsteroidRock
  entity: OreVein
  count: 1
  minGroupSize: 2
  maxGroupSize: 2
- type: tile
  id: FloorAsteroidSand
  variants: 4
  placementVariants: [ 1.0, 0.0, 0.0, 0.0 ]
- type: entity
  id: AsteroidRock
  components:
  - type: Transform
    anchored: true
- type: entity
  id: AsteroidRockGold
  components:
  - type: Transform
    anchored: true
- type: entity
  id: OreVein
  components:
  - type: Transform
    anchored: true
  - type: EntityRemap
    mask:
      AsteroidRock: AsteroidRockGold
"#;

fn world() -> World {
    let mut world = world_with(PROTOTYPES);
    world
        .resource_mut::<TileDefinitions>()
        .register("FloorAsteroidSand", None, 4);
    world
}

fn grid(world: &mut World) -> Entity {
    let (map, _) = world.create_map(true);
    world.create_grid(map)
}

fn count(world: &mut World, grid: Entity, prototype: &str) -> usize {
    world
        .query::<(&MetaData, &Transform)>()
        .iter(world)
        .filter(|(m, t)| m.prototype.as_deref() == Some(prototype) && t.grid() == Some(grid))
        .count()
}

#[test]
fn noise_floods_up_to_the_cap_and_repeats_with_the_seed() {
    let mut world = world();
    let config = dungeon_config(&world, "Blob").unwrap();
    assert!(matches!(config.layers[0], DunGenLayer::Noise(_)));
    let a = grid(&mut world);
    let dungeons = generate_dungeon(&mut world, &config, a, (0, 0), 42);
    assert_eq!(dungeons.len(), 1);
    assert_eq!(dungeons[0].all_tiles.len(), 100);
    assert_eq!(grid_tiles(&world, a).len(), 100);
    // Веса вариантов: только первый.
    assert!(grid_tiles(&world, a).iter().all(|(_, t)| t.variant == 0));

    let b = grid(&mut world);
    let again = generate_dungeon(&mut world, &config, b, (0, 0), 42);
    assert_eq!(again[0].all_tiles, dungeons[0].all_tiles);
    let c = grid(&mut world);
    let other = generate_dungeon(&mut world, &config, c, (0, 0), 7);
    assert_ne!(other[0].all_tiles, dungeons[0].all_tiles);
}

#[test]
fn biome_fills_rocks_and_ore_veins_replace_them_with_remapping() {
    let mut world = world();
    let config = dungeon_config(&world, "Blob").unwrap();
    let g = grid(&mut world);
    generate_dungeon(&mut world, &config, g, (0, 0), 1);
    world.flush_deletions();
    // Камень на каждом тайле, кроме шести под рудой: руда заменяет камень на золотой.
    assert_eq!(count(&mut world, g, "AsteroidRock"), 94);
    assert_eq!(count(&mut world, g, "AsteroidRockGold"), 6);
    assert_eq!(count(&mut world, g, "OreVein"), 0);
    let ore = ore_prototype(&world, "OreIron").unwrap();
    assert_eq!((ore.count, ore.min_group_size), (1, 2));
}

#[test]
fn shallower_noise_leaves_holes_and_unknown_layers_are_skipped() {
    let mut world = world();
    let config = dungeon_config(&world, "Holes").unwrap();
    assert_eq!(
        config.layers[1],
        DunGenLayer::Unsupported("WormCorridorDunGen".into())
    );
    let g = grid(&mut world);
    let dungeons = generate_dungeon(&mut world, &config, g, (5, 5), 3);
    let tiles = dungeons[0].all_tiles.len();
    assert!(tiles > 0 && tiles < 700, "{tiles}");
    assert!(dungeons[0].rooms.len() <= 3);
}

#[test]
fn biome_layers_pick_from_the_top_and_decals_block_entities() {
    let world = world();
    let sand = world
        .resource::<TileDefinitions>()
        .tile("FloorAsteroidSand")
        .unwrap();
    let rocky = biome_template(&world, "Rocky").unwrap();
    assert_eq!(rocky.len(), 2);
    assert!(try_get_tile(&world, (3, 4), &rocky, 9).is_some());
    assert_eq!(
        try_get_entity(&world, (3, 4), &rocky, sand, 9).as_deref(),
        Some("AsteroidRock")
    );
    let blocked = biome_template(&world, "Blocked").unwrap();
    assert!(try_get_entity(&world, (3, 4), &blocked, sand, 9).is_none());
    let decals = try_get_decals(&world, (3, 4), &blocked, sand, 9).unwrap();
    assert_eq!(decals.len(), 4);
    assert!(decals.iter().all(|(id, _)| id == "Rock01"));
    assert_eq!(pick_index(1, 0.7), 0);
    assert_eq!(pick_index(3, 0.0), 0);
    assert_eq!(pick_index(3, 0.5), 1);
    assert_eq!(pick_index(3, 0.99), 2);
}
