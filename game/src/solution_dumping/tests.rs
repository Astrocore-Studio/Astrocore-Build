use super::*;
use crate::solution_container::tests::PROTOTYPES as SOLUTIONS;
use crate::testing::{spawn_at, station, world_with};

const EXTRA: &str = r#"
- type: entity
  parent: Beaker
  id: Bucket
  components:
  - type: Solution
    solution:
      reagents:
      - ReagentId: Water
        Quantity: 50
- type: entity
  parent: Bucket
  id: SealedBucket
  components:
  - type: Openable
- type: entity
  id: Sink
  components:
  - type: Solution
    id: drain
    solution:
      maxVol: 30
  - type: DumpableSolution
    solution: drain
- type: entity
  id: Disposal
  components:
  - type: Solution
    id: drain
    solution:
      maxVol: 10
  - type: DumpableSolution
    solution: drain
    unlimited: true
- type: entity
  id: Person
  components:
  - type: Hands
  - type: ComplexInteraction
"#;

fn volume(world: &World, entity: Entity) -> FixedPoint2 {
    containers::solution(world, entity).unwrap().volume
}

fn drag(world: &mut World, user: Entity, source: Entity, target: Entity) {
    let mut can = CanDropDragged {
        user,
        target,
        handled: false,
        can_drop: false,
    };
    world.raise(source, &mut can);
    assert!(can.can_drop);
    world.raise(
        source,
        &mut DragDropDragged {
            user,
            target,
            handled: false,
        },
    );
}

#[test]
fn dragging_a_bucket_pours_what_fits_or_everything_into_unlimited() {
    let mut world = world_with(&format!("{SOLUTIONS}{EXTRA}"));
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "Person", grid, 1, 1);
    let bucket = spawn_at(&mut world, "Bucket", grid, 1, 1);
    let sink = spawn_at(&mut world, "Sink", grid, 2, 1);
    drag(&mut world, user, bucket, sink);
    assert_eq!(volume(&world, sink), FixedPoint2::new(30));
    assert_eq!(volume(&world, bucket), FixedPoint2::new(20));

    let disposal = spawn_at(&mut world, "Disposal", grid, 2, 2);
    drag(&mut world, user, bucket, disposal);
    assert_eq!(volume(&world, bucket), FixedPoint2::ZERO);
    // Сверх вместимости — без перелива.
    assert_eq!(volume(&world, disposal), FixedPoint2::new(20));

    let sealed = spawn_at(&mut world, "SealedBucket", grid, 1, 2);
    drag(&mut world, user, sealed, disposal);
    assert_eq!(volume(&world, sealed), FixedPoint2::new(50));
}
