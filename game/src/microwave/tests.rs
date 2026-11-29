use astrocore_ecs::{GameWorldExt, LifecycleWorldExt};
use astrocore_map::ContainerWorldExt;
use astrocore_net::AppearanceValue;

use super::*;
use crate::solution_container::tests::PROTOTYPES as SOLUTIONS;
use crate::testing::{spawn_at, station, world_with};

const EXTRA: &str = r#"
- type: microwaveMealRecipe
  id: RecipeBread
  result: FoodBread
  time: 5
  solids:
    FoodDough: 2
  reagents:
    Water: 5
- type: microwaveMealRecipe
  id: RecipeToast
  result: FoodToast
  time: 5
  solids:
    FoodDough: 1
- type: entity
  id: FoodDough
  components:
  - type: Item
- type: entity
  id: FoodBread
  components:
  - type: Item
- type: entity
  id: FoodToast
  components:
  - type: Item
- type: entity
  id: FoodBadRecipe
  components:
  - type: Item
- type: entity
  id: PlasticCup
  components:
  - type: Item
  - type: Tag
    tags: [ Plastic ]
- type: entity
  parent: Beaker
  id: WaterBeakerTen
  components:
  - type: Solution
    solution:
      reagents:
      - ReagentId: Water
        Quantity: 10
- type: entity
  id: KitchenMicrowave
  components:
  - type: Microwave
  - type: Appearance
"#;

fn run(world: &mut World, seconds: f32) {
    let rate = f32::from(world.resource::<GameTime>().tick_rate);
    for _ in 0..(seconds * rate).ceil() as u32 {
        world.run_tick();
    }
}

fn count_of(world: &mut World, prototype: &str) -> usize {
    world
        .query::<&MetaData>()
        .iter(world)
        .filter(|m| m.prototype.as_deref() == Some(prototype))
        .count()
}

fn insert(world: &mut World, microwave: Entity, item: Entity) {
    world
        .insert_into_container(item, microwave, "microwave_entity_container")
        .unwrap();
}

#[test]
fn ingredients_count_portions_by_the_scarcest_part() {
    let mut have = CookingIngredients::default();
    have.add_solid("FoodDough", 3);
    have.add_reagent("Water", FixedPoint2::new(12));
    let mut recipe = CookingIngredients::default();
    recipe.add_solid("FoodDough", 1);
    recipe.add_reagent("Water", FixedPoint2::new(5));
    assert_eq!(have.portion_for_recipe(&recipe), 2);
    assert_eq!(recipe.count(), FixedPoint2::new(2));
    recipe.add_solid("FoodDough", -1);
    assert!(recipe.solids.is_empty());
    assert_eq!(recipe.scaled(3).reagents["Water"], FixedPoint2::new(15));
}

#[test]
fn microwave_cooks_the_most_complex_fitting_recipe_and_ejects_the_rest() {
    let mut world = world_with(&format!("{SOLUTIONS}{EXTRA}"));
    let grid = station(&mut world);
    let microwave = spawn_at(&mut world, "KitchenMicrowave", grid, 5, 5);
    for _ in 0..2 {
        let dough = spawn_at(&mut world, "FoodDough", grid, 5, 5);
        insert(&mut world, microwave, dough);
    }
    let beaker = spawn_at(&mut world, "WaterBeakerTen", grid, 5, 5);
    insert(&mut world, microwave, beaker);
    set_cook_time(&mut world, microwave, 10, 2);
    start_cooking(&mut world, microwave, None);
    assert!(is_active(&world, microwave));
    assert_eq!(
        world.appearance(microwave, VISUAL_STATE),
        Some(&AppearanceValue::Text(COOKING.into()))
    );
    // Пока греет, ничего не положить.
    let late = spawn_at(&mut world, "FoodDough", grid, 5, 5);
    assert!(
        world
            .insert_into_container(late, microwave, "microwave_entity_container")
            .is_err()
    );
    // Хлеб: теста хватает на одну порцию из двух возможных по времени.
    let recipe = world
        .get::<ActiveMicrowave>(microwave)
        .unwrap()
        .portioned_recipe
        .clone();
    assert_eq!(
        recipe,
        Some(PortionedRecipe {
            recipe: "RecipeBread".into(),
            count: 1
        })
    );
    run(&mut world, 10.5);
    world.flush_deletions();
    assert!(!is_active(&world, microwave));
    assert_eq!(count_of(&mut world, "FoodBread"), 1);
    // Тесто ушло, вода списана наполовину, мензурка выгружена.
    assert_eq!(count_of(&mut world, "FoodDough"), 1);
    assert!(!has_contents(&world, microwave));
    let soln = containers::drainable_solution(&mut world, beaker).unwrap();
    assert_eq!(
        containers::solution(&world, soln).unwrap().volume,
        FixedPoint2::new(5)
    );
    assert_eq!(
        world.appearance(microwave, VISUAL_STATE),
        Some(&AppearanceValue::Text(IDLE.into()))
    );
}

#[test]
fn plastic_burns_into_a_mess_and_bad_times_cook_nothing() {
    let mut world = world_with(&format!("{SOLUTIONS}{EXTRA}"));
    let grid = station(&mut world);
    let microwave = spawn_at(&mut world, "KitchenMicrowave", grid, 5, 5);
    let cup = spawn_at(&mut world, "PlasticCup", grid, 5, 5);
    insert(&mut world, microwave, cup);
    // Не кратно 5 — время не меняется.
    set_cook_time(&mut world, microwave, 7, 1);
    assert_eq!(
        world
            .get::<Microwave>(microwave)
            .unwrap()
            .current_cook_timer_time,
        0
    );
    start_cooking(&mut world, microwave, None);
    world.flush_deletions();
    assert!(world.get_entity(cup).is_err());
    assert_eq!(count_of(&mut world, "FoodBadRecipe"), 1);
    assert!(
        world
            .get::<ActiveMicrowave>(microwave)
            .unwrap()
            .portioned_recipe
            .is_none()
    );
}
