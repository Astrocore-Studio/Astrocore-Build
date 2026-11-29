use astrocore_ecs::LifecycleWorldExt;
use astrocore_map::{MapGrid, TileCoord};

use super::*;
use crate::solution_container::tests::PROTOTYPES as SOLUTIONS;
use crate::testing::{spawn_at, station, world_with};

const EXTRA: &str = r##"
- type: edgeSpreader
  id: Smoke
  updatesPerSecond: 8
- type: entity
  id: Smoke
  components:
  - type: Transform
    anchored: true
  - type: Physics
  - type: Fixtures
    fixtures:
      fix1:
        hard: false
        shape:
          !type:PhysShapeAabb
          bounds: "-0.4,-0.4,0.4,0.4"
  - type: Appearance
  - type: Smoke
  - type: ActiveEdgeSpreader
  - type: EdgeSpreader
    id: Smoke
  - type: Solution
    id: solutionArea
    solution:
      maxVol: 600
      canReact: false
- type: entity
  id: SmokeGrenade
  components:
  - type: SmokeOnTrigger
    spreadAmount: 4
    solution:
      reagents:
      - ReagentId: Water
        Quantity: 10
"##;

fn run(world: &mut World, seconds: f32) {
    let rate = f32::from(world.resource::<GameTime>().tick_rate);
    for _ in 0..(seconds * rate).ceil() as u32 {
        world.run_tick();
    }
}

fn smokes(world: &mut World) -> Vec<Entity> {
    world
        .query_filtered::<Entity, bevy_ecs::query::With<Smoke>>()
        .iter(world)
        .collect()
}

#[test]
fn grenade_smoke_spreads_over_neighbouring_tiles_with_copies_of_the_solution() {
    let mut world = world_with(&format!("{SOLUTIONS}{EXTRA}"));
    let grid = station(&mut world);
    let grenade = spawn_at(&mut world, "SmokeGrenade", grid, 8, 8);
    let mut trigger = Trigger {
        user: None,
        key: None,
        handled: false,
    };
    world.raise(grenade, &mut trigger);
    assert!(trigger.handled);
    assert_eq!(smokes(&mut world).len(), 1);
    // Раствор гранаты ушёл в дым.
    assert_eq!(
        world
            .get::<SmokeOnTrigger>(grenade)
            .unwrap()
            .solution
            .volume,
        FixedPoint2::ZERO
    );
    run(&mut world, 1.1);
    // Как в SS14: запас 4 уменьшается на четыре свободных соседа за первое же новое облако,
    // поэтому за шаг появляется одно.
    let clouds = smokes(&mut world);
    assert_eq!(clouds.len(), 2);
    for cloud in clouds {
        let (_, solution) = smoke_solution(&mut world, cloud).unwrap();
        assert_eq!(solution.prototype_quantity("Water"), FixedPoint2::new(10));
    }
    let near: usize = [(8, 9), (8, 7), (9, 8), (7, 8)]
        .iter()
        .map(|(x, y)| {
            world
                .get::<MapGrid>(grid)
                .unwrap()
                .anchored_at(TileCoord::new(*x, *y, 0))
                .len()
        })
        .sum();
    assert_eq!(near, 1);
    // Облака исчезают по времени.
    run(&mut world, 10.5);
    world.flush_deletions();
    assert!(smokes(&mut world).is_empty());
}
