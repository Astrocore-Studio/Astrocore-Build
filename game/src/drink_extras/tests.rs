use super::*;
use crate::solution_container::tests::PROTOTYPES as SOLUTIONS;
use crate::testing::{spawn_at, station, world_with};

const EXTRA: &str = r#"
- type: reagent
  id: Cola
- type: reagent
  id: Juice
- type: damageType
  id: Blunt
- type: weightedRandomFillSolution
  id: RandomSoda
  fills:
  - quantity: 15
    weight: 1
    reagents: [ Cola, Juice ]
- type: entity
  id: Can
  components:
  - type: Solution
    id: drink
    solution:
      maxVol: 30
      reagents:
      - ReagentId: Cola
        Quantity: 30
  - type: TrashOnSolutionEmpty
    solution: drink
  - type: Openable
  - type: Sealable
- type: entity
  id: RandomCan
  components:
  - type: Solution
    id: drink
    solution:
      maxVol: 30
  - type: RandomFillSolution
    solution: drink
    weightedRandomId: RandomSoda
"#;

#[test]
fn empty_cans_become_trash_and_seals_break_on_opening() {
    let mut world = world_with(&format!("{SOLUTIONS}{EXTRA}"));
    let grid = station(&mut world);
    let can = spawn_at(&mut world, "Can", grid, 1, 1);
    assert!(!world.has_tag(can, TRASH_TAG));
    let (soln, _) = containers::solution_named(&mut world, can, "drink").unwrap();
    containers::remove_all_solution(&mut world, soln);
    assert!(world.has_tag(can, TRASH_TAG));
    assert!(is_sealed(&world, can));
    crate::openable::try_open(&mut world, can, None);
    assert!(!is_sealed(&world, can));
}

#[test]
fn random_fill_pours_one_reagent_from_the_set() {
    let mut world = world_with(&format!("{SOLUTIONS}{EXTRA}"));
    let grid = station(&mut world);
    let can = spawn_at(&mut world, "RandomCan", grid, 1, 1);
    let (_, solution) = containers::solution_named(&mut world, can, "drink").unwrap();
    assert_eq!(solution.volume, FixedPoint2::new(15));
    let reagent = &solution.contents[0].0.prototype;
    assert!(reagent == "Cola" || reagent == "Juice");
}
