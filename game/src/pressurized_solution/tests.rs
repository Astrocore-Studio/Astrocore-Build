use super::*;
use crate::solution_container::tests::PROTOTYPES as SOLUTIONS;
use crate::testing::{spawn_at, station, world_with};

const EXTRA: &str = r#"
- type: reagent
  id: SpaceCola
  fizziness: 0.8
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
  id: ColaCan
  components:
  - type: Item
  - type: Solution
    id: drink
    solution:
      maxVol: 30
      reagents:
      - ReagentId: SpaceCola
        Quantity: 30
  - type: Openable
  - type: Shakeable
  - type: PressurizedSolution
- type: entity
  id: Person
  components:
  - type: Hands
"#;

fn volume(world: &mut World, can: Entity) -> FixedPoint2 {
    containers::solution_named(world, can, "drink")
        .unwrap()
        .1
        .volume
}

#[test]
fn shaking_builds_fizz_and_opening_then_sprays_everything() {
    let mut world = world_with(&format!("{SOLUTIONS}{EXTRA}"));
    let grid = station(&mut world);
    let can = spawn_at(&mut world, "ColaCan", grid, 3, 3);
    assert_eq!(fizziness(&world, can), 0.0);
    assert!(crate::shakeable::try_shake(&mut world, can, None));
    // 1 × 0,8 × 120 с = 96 с из 120: 0,8 → InOutCubic.
    assert!((fizziness(&world, can) - f64::from(in_out_cubic(0.8))).abs() < 1e-3);
    // Встряхнутое не брызжет: порог шанса −1.
    assert_eq!(volume(&mut world, can), FixedPoint2::new(30));

    if let Some(mut component) = world.get_mut::<PressurizedSolution>(can) {
        component.spray_fizziness_threshold_roll = 0.5;
    }
    assert!(crate::openable::try_open(&mut world, can, None));
    assert_eq!(volume(&mut world, can), FixedPoint2::ZERO);
    assert_eq!(fizziness(&world, can), 0.0);
    // Открытое больше не встряхнуть.
    assert!(!crate::shakeable::can_shake(&mut world, can, None));
}

#[test]
fn calm_cans_open_without_spraying() {
    let mut world = world_with(&format!("{SOLUTIONS}{EXTRA}"));
    let grid = station(&mut world);
    let can = spawn_at(&mut world, "ColaCan", grid, 3, 3);
    assert!(crate::openable::try_open(&mut world, can, None));
    assert_eq!(volume(&mut world, can), FixedPoint2::new(30));
}
