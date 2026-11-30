use astrocore_map::ContainerWorldExt;

use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: latheRecipe
  id: Drill
  name: drill
- type: latheRecipe
  id: Wrench
  name: wrench
- type: latheRecipePack
  id: Basic
  recipes: [ Wrench ]
- type: entity
  id: Autolathe
  components:
  - type: MaterialStorage
  - type: Lathe
    staticPacks: [ Basic ]
  - type: BlueprintReceiver
    whitelist:
      components: [ Blueprint ]
- type: entity
  id: DrillBlueprint
  components:
  - type: Item
  - type: Blueprint
    providedRecipes: [ Drill ]
- type: entity
  id: Scientist
  components:
  - type: Item
"#;

#[test]
fn blueprints_add_recipes_once() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let lathe = spawn_at(&mut world, "Autolathe", grid, 1, 1);
    let user = spawn_at(&mut world, "Scientist", grid, 2, 1);
    let first = spawn_at(&mut world, "DrillBlueprint", grid, 2, 1);
    let second = spawn_at(&mut world, "DrillBlueprint", grid, 2, 1);
    assert_eq!(
        crate::lathe::available_recipes(&mut world, lathe, false),
        ["Wrench"]
    );
    assert!(try_insert_blueprint(&mut world, lathe, first, Some(user)));
    assert_eq!(
        world.containing_container(first).map(|c| c.owner),
        Some(lathe)
    );
    assert_eq!(
        crate::lathe::available_recipes(&mut world, lathe, false),
        ["Drill", "Wrench"]
    );
    // Новых рецептов нет — не вставить; не по белому списку — тоже.
    assert!(!try_insert_blueprint(&mut world, lathe, second, Some(user)));
    assert!(!try_insert_blueprint(&mut world, lathe, user, Some(user)));
    // Белый список материалов учитывает чертежи (недоступные рецепты тоже).
    assert_eq!(blueprint_recipes(&world, lathe).len(), 1);
}
