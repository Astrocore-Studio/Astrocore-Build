use astrocore_ecs::{GameWorldExt, LifecycleWorldExt, MetaData};
use astrocore_net::{AppearanceValue, AppearanceWorldExt};

use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r##"
- type: reagent
  id: SpaceLube
- type: material
  id: Steel
  stackEntity: SheetSteel1
  name: materials-steel
- type: material
  id: Glass
  stackEntity: SheetGlass1
  name: materials-glass
- type: latheCategory
  id: Tools
  name: lathe-category-tools
- type: latheRecipe
  abstract: true
  id: BaseToolRecipe
  categories: [ Tools ]
  completetime: 1
  materials:
    Steel: 100
- type: latheRecipe
  parent: BaseToolRecipe
  id: Wrench
  result: Wrench
- type: latheRecipe
  parent: BaseToolRecipe
  id: Crowbar
  result: Crowbar
  materials:
    Steel: 101
    Glass: 50
- type: latheRecipe
  id: Instant
  result: Wrench
  completetime: 0
  applyMaterialDiscount: false
  materials:
    Steel: 101
- type: latheRecipe
  id: Secret
  result: Wrench
  materials:
    Plasma: 1
- type: latheRecipePack
  id: BasePack
  recipes: [ Wrench ]
- type: latheRecipePack
  parent: BasePack
  id: ToolsPack
  recipes: [ Crowbar, Instant ]
- type: latheRecipePack
  id: SecretPack
  recipes: [ Secret ]
- type: entity
  id: Wrench
  name: wrench
  components:
  - type: Item
- type: entity
  id: Crowbar
  components:
  - type: Item
- type: entity
  id: SolutionLube
  components:
  - type: Solution
    id: lube
    solution:
      maxVol: 50
      reagents:
      - ReagentId: SpaceLube
        Quantity: 10
- type: entity
  id: Autolathe
  components:
  - type: Appearance
  - type: MaterialStorage
  - type: Lathe
    staticPacks: [ ToolsPack ]
    dynamicPacks: [ SecretPack ]
- type: entity
  parent: Autolathe
  id: Hyperlathe
  components:
  - type: Lathe
    staticPacks: [ ToolsPack ]
    materialUseMultiplier: 0.5
    timeMultiplier: 2
- type: entity
  parent: Autolathe
  id: LubeLathe
  components:
  - type: SolutionManager
    solutions: [ SolutionLube ]
  - type: ReagentSpeed
    solution: lube
    modifiers:
      SpaceLube: 0.25
- type: entity
  parent: Autolathe
  id: HotLathe
  components:
  - type: LatheHeatProducing
"##;

fn setup(machine: &str) -> (World, Entity, Entity) {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let lathe = spawn_at(&mut world, machine, grid, 2, 2);
    materials::try_set_material_amount(&mut world, lathe, "Steel", 1000);
    materials::try_set_material_amount(&mut world, lathe, "Glass", 1000);
    (world, grid, lathe)
}

fn queue(world: &mut World, lathe: Entity, id: &str, quantity: i32) -> bool {
    let recipe = recipe(world, id).expect("рецепт");
    let queued = try_add_to_queue(world, lathe, &recipe, quantity);
    try_start_producing(world, lathe);
    queued
}

fn steel(world: &mut World, lathe: Entity) -> i32 {
    materials::material_amount(world, lathe, "Steel", false)
}

fn count(world: &mut World, prototype: &str) -> usize {
    world.flush_deletions();
    world
        .query::<&MetaData>()
        .iter(world)
        .filter(|m| m.prototype.as_deref() == Some(prototype))
        .count()
}

fn seconds(world: &mut World, seconds: f64) {
    for _ in 0..(seconds * 30.0).round() as usize {
        world.run_tick();
    }
}

fn batches(world: &World, lathe: Entity) -> Vec<(String, i32, i32)> {
    world
        .get::<Lathe>(lathe)
        .unwrap()
        .queue
        .iter()
        .map(|b| (b.recipe.clone(), b.items_printed, b.items_requested))
        .collect()
}

#[test]
fn recipes_come_from_packs_with_parents() {
    let (mut world, _, lathe) = setup("Autolathe");
    // Наборы складываются с родительскими; исследований нет — тайный набор закрыт.
    assert_eq!(
        available_recipes(&mut world, lathe, false),
        ["Crowbar", "Instant", "Wrench"]
    );
    let recipes = lathe_recipes(&mut world).clone();
    let component = world.get::<Lathe>(lathe).unwrap().clone();
    assert!(all_possible_recipes(&recipes, &component).contains("Secret"));
    let wrench = recipe(&mut world, "Wrench").unwrap();
    assert_eq!(wrench.complete_time, 1.0);
    assert_eq!(wrench.categories, ["Tools"]);
    assert_eq!(recipe_name(&world, &wrench), "wrench");
    assert_eq!(recipes_from_entity(&mut world, "Wrench").len(), 3);
    // Белый список материалов — из рецептов машины.
    let whitelist = world
        .get::<crate::materials::MaterialStorage>(lathe)
        .unwrap()
        .material_white_list
        .clone()
        .unwrap();
    assert_eq!(whitelist, ["Glass", "Steel"]);
    assert_eq!(
        world.appearance(lathe, IS_RUNNING_VISUALS),
        Some(&AppearanceValue::Bool(false))
    );
}

#[test]
fn queue_prints_one_by_one_and_merges_batches() {
    let (mut world, _, lathe) = setup("Autolathe");
    assert!(queue(&mut world, lathe, "Wrench", 2));
    assert!(queue(&mut world, lathe, "Wrench", 1));
    // Материалы списаны сразу; первая штука уже в печати.
    assert_eq!(steel(&mut world, lathe), 700);
    assert_eq!(batches(&world, lathe), [("Wrench".into(), 1, 3)]);
    assert_eq!(
        world.get::<Lathe>(lathe).unwrap().current_recipe.as_deref(),
        Some("Wrench")
    );
    assert_eq!(
        world.appearance(lathe, IS_RUNNING_VISUALS),
        Some(&AppearanceValue::Bool(true))
    );
    assert!(queue(&mut world, lathe, "Crowbar", 1));
    assert_eq!(
        batches(&world, lathe),
        [("Wrench".into(), 1, 3), ("Crowbar".into(), 0, 1)]
    );
    // Не хватает, нет рецепта, ноль штук — нельзя.
    assert!(!queue(&mut world, lathe, "Crowbar", 100));
    assert!(!queue(&mut world, lathe, "Secret", 1));
    assert!(!queue(&mut world, lathe, "Wrench", 0));
    seconds(&mut world, 4.5);
    assert_eq!(count(&mut world, "Wrench"), 3);
    assert_eq!(count(&mut world, "Crowbar"), 1);
    assert!(batches(&world, lathe).is_empty());
    assert!(world.get::<LatheProducing>(lathe).is_none());
    assert_eq!(
        world.appearance(lathe, IS_RUNNING_VISUALS),
        Some(&AppearanceValue::Bool(false))
    );
}

#[test]
fn discount_checks_rounding_up_and_spends_rounding_down() {
    let (mut world, _, lathe) = setup("Hyperlathe");
    materials::try_set_material_amount(&mut world, lathe, "Steel", 50);
    // 101 × 0,5: проверка требует 51, хотя списывается 50 — как в SS14.
    assert!(!queue(&mut world, lathe, "Crowbar", 1));
    materials::try_set_material_amount(&mut world, lathe, "Steel", 51);
    assert!(queue(&mut world, lathe, "Crowbar", 1));
    assert_eq!(steel(&mut world, lathe), 1);
    // Время рецепта × множитель машины.
    let producing = *world.get::<LatheProducing>(lathe).unwrap();
    assert_eq!(producing.production_length, 2.0);
    // Без скидки — полная цена; мгновенный рецепт печатается сразу.
    let (mut world, _, lathe) = setup("Hyperlathe");
    assert!(queue(&mut world, lathe, "Instant", 2));
    assert_eq!(steel(&mut world, lathe), 1000 - 202);
    assert_eq!(count(&mut world, "Wrench"), 2);
    assert!(world.get::<LatheProducing>(lathe).is_none());
}

#[test]
fn abort_returns_item_to_queue() {
    let (mut world, _, lathe) = setup("Autolathe");
    // Единственная штука: своя партия.
    assert!(queue(&mut world, lathe, "Wrench", 1));
    abort_production(&mut world, lathe);
    assert_eq!(batches(&world, lathe), [("Wrench".into(), 0, 1)]);
    assert!(world.get::<LatheProducing>(lathe).is_none());
    // Партия начата — минус напечатанный.
    assert!(try_start_producing(&mut world, lathe));
    assert!(queue(&mut world, lathe, "Wrench", 2));
    assert_eq!(batches(&world, lathe), [("Wrench".into(), 0, 2)]);
    abort_production(&mut world, lathe);
    assert_eq!(batches(&world, lathe), [("Wrench".into(), 0, 3)]);
    assert!(try_start_producing(&mut world, lathe));
    assert_eq!(batches(&world, lathe), [("Wrench".into(), 1, 3)]);
    abort_production(&mut world, lathe);
    assert_eq!(batches(&world, lathe), [("Wrench".into(), 0, 3)]);
    // Сверху другой рецепт — новая партия впереди.
    assert!(try_start_producing(&mut world, lathe));
    world.get_mut::<Lathe>(lathe).unwrap().queue[0].recipe = "Crowbar".into();
    abort_production(&mut world, lathe);
    assert_eq!(
        batches(&world, lathe),
        [("Wrench".into(), 0, 1), ("Crowbar".into(), 1, 3)]
    );
}

#[test]
fn delete_move_and_cancel_refund_materials() {
    let (mut world, _, lathe) = setup("Autolathe");
    assert!(queue(&mut world, lathe, "Wrench", 3));
    assert!(queue(&mut world, lathe, "Crowbar", 2));
    assert_eq!(steel(&mut world, lathe), 1000 - 300 - 202);
    move_batch(&mut world, lathe, 1, -1);
    assert_eq!(
        batches(&world, lathe),
        [("Crowbar".into(), 0, 2), ("Wrench".into(), 1, 3)]
    );
    // За пределы очереди — нельзя.
    move_batch(&mut world, lathe, 1, 1);
    move_batch(&mut world, lathe, 0, -1);
    assert_eq!(batches(&world, lathe)[0].0, "Crowbar");
    // Удаление возвращает недопечатанное.
    delete_batch(&mut world, lathe, None, 1);
    assert_eq!(steel(&mut world, lathe), 1000 - 100 - 202);
    delete_batch(&mut world, lathe, None, 5);
    assert_eq!(batches(&world, lathe).len(), 1);
    // Отмена текущей: материалы назад, печатается следующий.
    abort_fabrication(&mut world, lathe, None);
    assert_eq!(steel(&mut world, lathe), 1000 - 202);
    assert_eq!(
        world.get::<Lathe>(lathe).unwrap().current_recipe.as_deref(),
        Some("Crowbar")
    );
    assert_eq!(count(&mut world, "Wrench"), 0);
}

#[test]
fn lube_speeds_up_printing() {
    let (mut world, _, lathe) = setup("LubeLathe");
    assert!(queue(&mut world, lathe, "Wrench", 1));
    let producing = *world.get::<LatheProducing>(lathe).unwrap();
    assert_eq!(producing.production_length, 0.25);
    assert!(queue(&mut world, lathe, "Wrench", 1));
    seconds(&mut world, 1.0);
    assert_eq!(count(&mut world, "Wrench"), 2);
    // Две штуки истратили всю смазку (по 5) — третья без ускорения.
    assert!(queue(&mut world, lathe, "Wrench", 1));
    let producing = *world.get::<LatheProducing>(lathe).unwrap();
    assert_eq!(producing.production_length, 1.0);
}

#[test]
fn hot_lathe_heats_air_while_printing() {
    let (mut world, grid, lathe) = setup("HotLathe");
    crate::atmos::ensure_grid_atmosphere(&mut world, grid);
    seconds(&mut world, 0.2);
    for x in 0..16 {
        for y in 0..16 {
            crate::atmos::with_tile_mixture(&mut world, grid, TileCoord::new(x, y, 0), |air| {
                air.copy_from(&crate::atmos::gas::GasMixture::standard_air(
                    crate::atmos::gas::CELL_VOLUME,
                ))
            });
        }
    }
    let temperature = |world: &World| {
        crate::atmos::tile_mixture(world, grid, TileCoord::new(2, 2, 0))
            .unwrap()
            .temperature()
    };
    let before = temperature(&world);
    assert!(queue(&mut world, lathe, "Wrench", 1));
    world.run_tick();
    assert!(temperature(&world) > before);
}
