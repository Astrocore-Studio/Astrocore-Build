use astrocore_ecs::MetaData;
use astrocore_loc::EntityNameWorldExt;

use super::*;
use crate::fixed_point::FixedPoint2;
use crate::solution::Solution;
use crate::solution_container::tests::PROTOTYPES as SOLUTIONS;
use crate::testing::{spawn_at, station, world_with};

const EXTRA: &str = r#"
- type: reagent
  id: Beer
  name: reagent-name-beer
  desc: reagent-desc-beer
- type: entity
  parent: Beaker
  id: DrinkGlass
  name: metamorphic glass
  description: A metamorphic glass.
  components:
  - type: FitsInDispenser
    solution: beaker
  - type: TransformableContainer
"#;

#[test]
fn glass_takes_the_drink_name_and_returns_when_emptied() {
    let mut world = world_with(&format!("{SOLUTIONS}{EXTRA}"));
    let grid = station(&mut world);
    let glass = spawn_at(&mut world, "DrinkGlass", grid, 1, 1);
    assert_eq!(world.entity_name(glass), "metamorphic glass");
    let soln = containers::fits_in_dispenser_solution(&mut world, glass).unwrap();
    containers::try_add_solution(
        &mut world,
        soln,
        &Solution::of("Beer", FixedPoint2::new(10)),
    );
    let component = world.get::<TransformableContainer>(glass).unwrap().clone();
    assert_eq!(component.current_reagent.as_deref(), Some("Beer"));
    assert!(component.transformed);
    assert_ne!(world.entity_name(glass), "metamorphic glass");
    assert!(
        world
            .get::<crate::name_modifier::NameModifier>(glass)
            .is_some()
    );
    assert_ne!(
        world.get::<MetaData>(glass).unwrap().description.as_deref(),
        Some("A metamorphic glass.")
    );

    containers::remove_all_solution(&mut world, soln);
    assert_eq!(world.entity_name(glass), "metamorphic glass");
    assert!(
        world
            .get::<crate::name_modifier::NameModifier>(glass)
            .is_none()
    );
    assert_eq!(
        world.entity_description(glass).as_deref(),
        Some("A metamorphic glass.")
    );
    assert!(
        !world
            .get::<TransformableContainer>(glass)
            .unwrap()
            .transformed
    );
}
