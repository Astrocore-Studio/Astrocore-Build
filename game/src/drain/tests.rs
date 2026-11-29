use astrocore_ecs::LifecycleWorldExt;
use astrocore_map::{MapWorldExt, TileCoord, TransformWorldExt};

use super::*;
use crate::solution_container::tests::PROTOTYPES as SOLUTIONS;
use crate::testing::{spawn_at, station, world_with};

const EXTRA: &str = r##"
- type: reagent
  id: Blood
  color: "#FF0000"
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
  id: FloorDrain
  components:
  - type: Transform
    anchored: true
  - type: Solution
    id: drainBuffer
    solution:
      maxVol: 20
  - type: Drain
    unclogProbability: 1
- type: entity
  parent: Beaker
  id: Cup
  components:
  - type: Spillable
    solution: beaker
  - type: Solution
    solution:
      reagents:
      - ReagentId: Water
        Quantity: 50
- type: entity
  id: Plunger
  components:
  - type: Item
  - type: Tag
    tags: [ Plunger ]
- type: entity
  id: Person
  components:
  - type: Hands
  - type: DoAfter
"##;

fn run(world: &mut World, seconds: f32) {
    let rate = f32::from(world.resource::<GameTime>().tick_rate);
    for _ in 0..(seconds * rate).ceil() as u32 {
        world.run_tick();
    }
}

fn buffer_volume(world: &mut World, drain: Entity) -> FixedPoint2 {
    buffer(world, drain).unwrap().1.volume
}

#[test]
fn drains_suck_up_nearby_puddles_and_slowly_destroy_the_buffer() {
    let mut world = world_with(&format!("{SOLUTIONS}{EXTRA}"));
    let grid = station(&mut world);
    let drain = spawn_at(&mut world, "FloorDrain", grid, 5, 5);
    // Первый шаг — через полсекунды (при появлении сдвиг случайный).
    let start = now(&world) + 0.5;
    world.get_mut::<Drain>(drain).unwrap().next_update = start;
    let coord = TileCoord::new(6, 5, 0);
    let tile = astrocore_map::TileRef {
        grid,
        coord,
        tile: world
            .get::<astrocore_map::MapGrid>(grid)
            .unwrap()
            .tile(coord),
    };
    let puddle = crate::puddle::try_spill_at_tile(
        &mut world,
        tile,
        &Solution::of("Blood", FixedPoint2::new(10)),
        false,
        true,
    )
    .unwrap();
    run(&mut world, 2.1);
    // Два шага по 6 единиц: лужа ушла, в буфере 10 − 3 (второй шаг сжигает 3).
    world.flush_deletions();
    assert!(world.get_entity(puddle).is_err());
    assert_eq!(buffer_volume(&mut world, drain), FixedPoint2::new(7));
}

#[test]
fn emptying_into_a_full_drain_spills_and_a_plunger_unclogs_it() {
    let mut world = world_with(&format!("{SOLUTIONS}{EXTRA}"));
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "Person", grid, 1, 1);
    let drain = spawn_at(&mut world, "FloorDrain", grid, 2, 1);
    if let Some(mut d) = world.get_mut::<Drain>(drain) {
        d.auto_drain = false;
        d.units_destroyed_per_second = 0.0;
    }
    let cup = spawn_at(&mut world, "Cup", grid, 1, 1);
    empty(&mut world, drain, user, cup);
    assert_eq!(buffer_volume(&mut world, drain), FixedPoint2::new(20));
    let at = world.map_coordinates(drain).unwrap();
    let tile = world.tile_at(at).unwrap();
    let puddle = crate::puddle::puddle_at(&world, tile.grid, tile.coord).expect("лужа");
    assert_eq!(
        crate::puddle::current_volume(&mut world, puddle),
        FixedPoint2::new(30)
    );

    let plunger = spawn_at(&mut world, "Plunger", grid, 1, 1);
    let mut event = AfterInteractUsing {
        user,
        used: plunger,
        target: drain,
        click: at,
        can_reach: true,
        handled: false,
    };
    world.raise(drain, &mut event);
    run(&mut world, 1.2);
    assert_eq!(buffer_volume(&mut world, drain), FixedPoint2::ZERO);
}
