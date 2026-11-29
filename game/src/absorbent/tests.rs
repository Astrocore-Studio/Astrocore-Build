use astrocore_ecs::LifecycleWorldExt;
use astrocore_map::TileCoord;

use super::*;
use crate::solution_container::tests::PROTOTYPES as SOLUTIONS;
use crate::testing::{spawn_at, station, world_with};

const EXTRA: &str = r##"
- type: reagent
  id: Blood
  color: "#FF0000"
- type: reagent
  id: CleanWater
  color: "#0000FF"
  absorbent: true
- type: edgeSpreader
  id: Puddle
  updatesPerSecond: 16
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
- type: entity
  id: PuddleSparkle
  components:
  - type: Transform
    anchored: true
- type: entity
  id: Mop
  components:
  - type: Item
  - type: Solution
    id: absorbed
    solution:
      maxVol: 100
      reagents:
      - ReagentId: CleanWater
        Quantity: 50
  - type: Absorbent
    pickupAmount: 20
- type: entity
  id: Vacuum
  components:
  - type: Item
  - type: Solution
    id: tank
    solution:
      maxVol: 100
  - type: Absorbent
    solutionName: tank
    useAbsorberSolution: false
- type: entity
  parent: Beaker
  id: Bucket
  components:
  - type: Solution
    solution:
      maxVol: 500
      reagents:
      - ReagentId: CleanWater
        Quantity: 100
- type: entity
  id: Person
  components:
  - type: Hands
"##;

fn setup() -> (World, Entity, Entity) {
    let mut world = world_with(&format!("{SOLUTIONS}{EXTRA}"));
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "Person", grid, 1, 1);
    (world, grid, user)
}

fn spill(world: &mut World, grid: Entity, x: i32, y: i32, reagent: &str, amount: i32) -> Entity {
    let coord = TileCoord::new(x, y, 0);
    let tile = astrocore_map::TileRef {
        grid,
        coord,
        tile: world
            .get::<astrocore_map::MapGrid>(grid)
            .unwrap()
            .tile(coord),
    };
    crate::puddle::try_spill_at_tile(
        world,
        tile,
        &Solution::of(reagent, FixedPoint2::new(amount)),
        false,
        true,
    )
    .unwrap()
}

fn quantity(world: &mut World, entity: Entity, name: &str, reagent: &str) -> FixedPoint2 {
    containers::solution_named(world, entity, name)
        .unwrap()
        .1
        .prototype_quantity(reagent)
}

#[test]
fn mop_swaps_water_for_the_mess_and_rinses_in_a_bucket() {
    let (mut world, grid, user) = setup();
    let mop_entity = spawn_at(&mut world, "Mop", grid, 1, 1);
    let puddle = spill(&mut world, grid, 2, 1, "Blood", 30);
    mop(&mut world, mop_entity, user, puddle);
    // 20 крови в швабру, 20 воды в лужу.
    assert_eq!(
        quantity(&mut world, mop_entity, "absorbed", "Blood"),
        FixedPoint2::new(20)
    );
    assert_eq!(
        quantity(&mut world, mop_entity, "absorbed", "CleanWater"),
        FixedPoint2::new(30)
    );
    assert_eq!(
        quantity(&mut world, puddle, "puddle", "Blood"),
        FixedPoint2::new(10)
    );
    assert_eq!(
        quantity(&mut world, puddle, "puddle", "CleanWater"),
        FixedPoint2::new(20)
    );

    let bucket = spawn_at(&mut world, "Bucket", grid, 1, 2);
    mop(&mut world, mop_entity, user, bucket);
    // Кровь — в ведро, вода — до 20 за раз обратно.
    assert_eq!(
        quantity(&mut world, bucket, "beaker", "Blood"),
        FixedPoint2::new(20)
    );
    assert_eq!(
        quantity(&mut world, mop_entity, "absorbed", "Blood"),
        FixedPoint2::ZERO
    );
    assert_eq!(
        quantity(&mut world, mop_entity, "absorbed", "CleanWater"),
        FixedPoint2::new(50)
    );
}

#[test]
fn vacuum_sucks_puddles_up_and_leaves_a_sparkle() {
    let (mut world, grid, user) = setup();
    let vacuum = spawn_at(&mut world, "Vacuum", grid, 1, 1);
    let puddle = spill(&mut world, grid, 3, 3, "Blood", 30);
    mop(&mut world, vacuum, user, puddle);
    assert_eq!(
        quantity(&mut world, vacuum, "tank", "Blood"),
        FixedPoint2::new(30)
    );
    world.flush_deletions();
    assert!(world.get_entity(puddle).is_err());
}
