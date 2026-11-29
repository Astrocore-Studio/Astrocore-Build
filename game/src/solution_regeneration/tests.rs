use super::*;
use crate::solution_container::tests::PROTOTYPES as SOLUTIONS;
use crate::testing::{spawn_at, station, world_with};

const EXTRA: &str = r#"
- type: reagent
  id: Dirt
- type: entity
  id: AdvMop
  components:
  - type: Solution
    id: absorbed
    solution:
      maxVol: 20
  - type: SolutionRegeneration
    generated:
      reagents:
      - ReagentId: Water
        Quantity: 5
  - type: SolutionPurge
    preserve: [ Water ]
    quantity: 10
"#;

fn run(world: &mut World, seconds: f32) {
    let rate = f32::from(world.resource::<GameTime>().tick_rate);
    for _ in 0..(seconds * rate).ceil() as u32 {
        world.run_tick();
    }
}

#[test]
fn advanced_mop_refills_with_water_and_purges_dirt() {
    let mut world = world_with(&format!("{SOLUTIONS}{EXTRA}"));
    let grid = station(&mut world);
    let mop = spawn_at(&mut world, "AdvMop", grid, 1, 1);
    containers::try_add_solution(&mut world, mop, &Solution::of("Dirt", FixedPoint2::new(15)));
    run(&mut world, 1.1);
    let solution = containers::solution(&world, mop).unwrap().clone();
    // Через секунду: −10 грязи, +5 воды.
    assert_eq!(solution.prototype_quantity("Dirt"), FixedPoint2::new(5));
    assert_eq!(solution.prototype_quantity("Water"), FixedPoint2::new(5));
    run(&mut world, 3.0);
    let solution = containers::solution(&world, mop).unwrap().clone();
    assert_eq!(solution.prototype_quantity("Dirt"), FixedPoint2::ZERO);
    assert_eq!(solution.prototype_quantity("Water"), FixedPoint2::new(20));
}
