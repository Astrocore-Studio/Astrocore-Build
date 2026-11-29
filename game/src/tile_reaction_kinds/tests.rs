use astrocore_ecs::GameWorldExt;
use astrocore_map::{MapGrid, MapWorldExt, TileCoord, TileDefinitions};

use super::*;
use crate::testing::{station, world_with};
use crate::tile_reactions::reaction_tile;

const PROTOTYPES: &str = r##"
- type: edgeSpreader
  id: Puddle
  updatesPerSecond: 16
- type: reagent
  id: Water
  color: "#0000FF"
- type: reagent
  id: Blood
  color: "#FF0000"
  tileReactions:
  - !type:SpillTileReaction {}
- type: reagent
  id: Oil
  tileReactions:
  - !type:SpillIfPuddlePresentTileReaction {}
- type: reagent
  id: SpaceCleaner
  tileReactions:
  - !type:CleanDecalsReaction {}
  - !type:CleanTileReaction {}
- type: reagent
  id: Carpetium
  tileReactions:
  - !type:CreateEntityTileReaction
    entity: Carpet
    maxOnTileWhitelist:
      tags: [ Carpet ]
- type: reagent
  id: Thermite
  tileReactions:
  - !type:PryTileReaction
- type: reagent
  id: WeldingFuel
  tileReactions:
  - !type:FlammableTileReaction {}
- type: reagent
  id: Foam
  tileReactions:
  - !type:ExtinguishTileReaction {}
- type: tile
  id: Plating
- type: tile
  id: FloorSteel
  baseTurf: Plating
  deconstructTools: [ Prying ]
- type: entity
  id: Carpet
  components:
  - type: Transform
    anchored: true
  - type: Tag
    tags: [ Carpet ]
- type: entity
  id: Puddle
  components:
  - type: Transform
    anchored: true
  - type: Puddle
  - type: Solution
    id: puddle
  - type: EdgeSpreader
    id: Puddle
"##;

fn setup() -> (World, Entity) {
    let mut world = world_with(PROTOTYPES);
    for tile in ["Plating", "FloorSteel"] {
        world
            .resource_mut::<TileDefinitions>()
            .register(tile, None, 1);
    }
    let grid = station(&mut world);
    (world, grid)
}

fn tile_ref(world: &World, grid: Entity, x: i32, y: i32) -> TileRef {
    let coord = TileCoord::new(x, y, 0);
    TileRef {
        grid,
        coord,
        tile: world.get::<MapGrid>(grid).unwrap().tile(coord),
    }
}

fn react(
    world: &mut World,
    grid: Entity,
    x: i32,
    y: i32,
    reagent: &str,
    volume: i32,
) -> FixedPoint2 {
    let tile = tile_ref(world, grid, x, y);
    let id = ReagentId {
        prototype: reagent.to_owned(),
        data: Vec::new(),
    };
    reaction_tile(world, tile, &id, FixedPoint2::new(volume))
}

fn puddle_quantity(world: &mut World, grid: Entity, x: i32, y: i32, reagent: &str) -> FixedPoint2 {
    let puddle = crate::puddle::puddle_at(world, grid, TileCoord::new(x, y, 0)).expect("лужа");
    crate::puddle::puddle_solution_of(world, puddle)
        .unwrap()
        .1
        .prototype_quantity(reagent)
}

#[test]
fn spill_reactions_make_puddles_only_where_allowed() {
    let (mut world, grid) = setup();
    // Масло растекается только к уже лежащей луже.
    assert_eq!(react(&mut world, grid, 3, 3, "Oil", 5), FixedPoint2::ZERO);
    assert!(crate::puddle::puddle_at(&world, grid, TileCoord::new(3, 3, 0)).is_none());
    assert_eq!(
        react(&mut world, grid, 3, 3, "Blood", 5),
        FixedPoint2::new(5)
    );
    assert_eq!(
        puddle_quantity(&mut world, grid, 3, 3, "Blood"),
        FixedPoint2::new(5)
    );
    assert_eq!(react(&mut world, grid, 3, 3, "Oil", 5), FixedPoint2::new(5));
    assert_eq!(
        puddle_quantity(&mut world, grid, 3, 3, "Oil"),
        FixedPoint2::new(5)
    );
}

#[test]
fn cleaner_turns_puddles_into_water_and_wipes_cleanable_decals() {
    let (mut world, grid) = setup();
    react(&mut world, grid, 3, 3, "Blood", 10);
    for (x, cleanable) in [(3.2, true), (3.6, true), (2.5, false), (6.0, true)] {
        crate::decals::place(
            &mut world,
            grid,
            Vec2::new(x, 3.0),
            crate::decals::Decal {
                coordinates: Vec2::ZERO,
                id: "Dirt".into(),
                color: None,
                angle: 0.0,
                z_index: 0,
                cleanable,
            },
        );
    }
    // 1 единица: декали по 0,25 (две ближних смываемых), остальное — на лужу по 0,25 за единицу.
    let used = react(&mut world, grid, 3, 3, "SpaceCleaner", 1);
    let left = world
        .get::<crate::decals::GridDecals>(grid)
        .unwrap()
        .decals
        .len();
    assert_eq!(left, 2);
    assert_eq!(
        puddle_quantity(&mut world, grid, 3, 3, "Water"),
        FixedPoint2::new(2)
    );
    assert_eq!(
        puddle_quantity(&mut world, grid, 3, 3, "Blood"),
        FixedPoint2::new(8)
    );
    assert_eq!(used, FixedPoint2::new(1));
}

#[test]
fn created_entities_respect_the_limit_per_tile() {
    let (mut world, grid) = setup();
    assert_eq!(
        react(&mut world, grid, 5, 5, "Carpetium", 3),
        FixedPoint2::new(1)
    );
    assert_eq!(
        react(&mut world, grid, 5, 5, "Carpetium", 3),
        FixedPoint2::ZERO
    );
    let carpets = world
        .get::<MapGrid>(grid)
        .unwrap()
        .anchored_at(TileCoord::new(5, 5, 0))
        .len();
    assert_eq!(carpets, 1);
}

#[test]
fn thermite_pries_up_floor_tiles() {
    let (mut world, grid) = setup();
    let steel = world
        .resource::<TileDefinitions>()
        .tile("FloorSteel")
        .unwrap();
    world.set_tile(grid, TileCoord::new(4, 4, 0), steel);
    assert_eq!(
        react(&mut world, grid, 4, 4, "Thermite", 2),
        FixedPoint2::new(2)
    );
    let plating = world.resource::<TileDefinitions>().tile("Plating").unwrap();
    assert_eq!(
        world
            .get::<MapGrid>(grid)
            .unwrap()
            .tile(TileCoord::new(4, 4, 0))
            .type_id,
        plating.type_id
    );
}

#[test]
fn fuel_heats_and_foam_puts_out_a_burning_tile() {
    let (mut world, grid) = setup();
    crate::atmos::ensure_grid_atmosphere(&mut world, grid);
    for _ in 0..6 {
        world.run_tick();
    }
    let coord = TileCoord::new(6, 6, 0);
    crate::atmos::with_tile_mixture(&mut world, grid, coord, |air| {
        air.copy_from(&crate::atmos::gas::GasMixture::standard_air(
            crate::atmos::gas::CELL_VOLUME,
        ));
    })
    .expect("воздух");
    // Без огня горючее не тратится.
    assert_eq!(
        react(&mut world, grid, 6, 6, "WeldingFuel", 4),
        FixedPoint2::ZERO
    );
    {
        let mut atmos = world
            .get_mut::<crate::atmos::grid::GridAtmosphere>(grid)
            .unwrap();
        let index = atmos.tile_index(coord).unwrap();
        atmos.tile_mut(index).hotspot.valid = true;
    }
    let before = crate::atmos::tile_mixture(&world, grid, coord)
        .unwrap()
        .temperature();
    assert_eq!(
        react(&mut world, grid, 6, 6, "WeldingFuel", 4),
        FixedPoint2::new(4)
    );
    let heated = crate::atmos::tile_mixture(&world, grid, coord)
        .unwrap()
        .temperature();
    assert!((heated - before - 4.6).abs() < 0.01, "{before} → {heated}");
    // Пена гасит и остужает, сама не тратится.
    assert_eq!(react(&mut world, grid, 6, 6, "Foam", 4), FixedPoint2::ZERO);
    assert!(!crate::atmos::is_hotspot_active(&world, grid, coord));
    let cooled = crate::atmos::tile_mixture(&world, grid, coord)
        .unwrap()
        .temperature();
    // Как в SS14: из двух вариантов остывания берётся меньший — ниже 4000 K воздух
    // остывает до температуры космоса.
    assert_eq!(cooled, crate::atmos::gas::TCMB, "{heated} → {cooled}");
}
