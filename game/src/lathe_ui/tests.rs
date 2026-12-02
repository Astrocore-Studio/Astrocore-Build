use super::*;

const PROTOTYPES: &str = r#"
- type: material
  id: Steel
  stackEntity: SheetSteel1
  name: materials-steel
- type: entity
  id: SheetSteel1
  components:
  - type: PhysicalComposition
    materialComposition:
      Steel: 100
- type: latheCategory
  id: Tools
  name: Tools
- type: latheCategory
  id: Armor
  name: Armor
- type: latheRecipe
  id: Wrench
  name: wrench
  description: heavy
  categories: [ Tools ]
  materials:
    Steel: 150
- type: latheRecipe
  id: Helmet
  name: Helmet
  categories: [ Armor, Tools ]
  materials:
    Steel: 101
- type: latheRecipe
  id: Crowbar
  name: crowbar
  result: CrowbarEntity
- type: latheRecipe
  id: Beaker
  result: BeakerEntity
  icon: /Textures/beaker.png
"#;

fn recipes() -> Vec<String> {
    ["Wrench", "Helmet", "Crowbar"].map(str::to_owned).to_vec()
}

fn names(list: &[(Arc<LatheRecipe>, String)]) -> Vec<&str> {
    list.iter().map(|(r, _)| r.id.as_str()).collect()
}

#[test]
fn recipes_are_sorted_and_filtered() {
    let world = crate::testing::world_with(PROTOTYPES);
    assert_eq!(
        names(&shown_recipes(&world, &recipes(), None, "")),
        ["Helmet", "Crowbar", "Wrench"]
    );
    assert_eq!(
        names(&shown_recipes(&world, &recipes(), Some("Tools"), "")),
        ["Helmet", "Wrench"]
    );
    // Поиск — по названию без учёта регистра, вместе с категорией.
    assert_eq!(
        names(&shown_recipes(&world, &recipes(), Some("Tools"), " WRE ")),
        ["Wrench"]
    );
    assert_eq!(
        categories(&world, &recipes()),
        [
            ("Armor".to_owned(), "Armor".to_owned()),
            ("Tools".to_owned(), "Tools".to_owned())
        ]
    );
}

#[test]
fn tooltip_shows_price_missing_part_and_description() {
    let world = crate::testing::world_with(PROTOTYPES);
    let all = lathe_recipes_of(&world);
    let wrench = all.recipes.get("Wrench").unwrap();
    let stored = BTreeMap::from([("Steel".to_owned(), 100)]);
    let lines = tooltip(&world, wrench, 1.0, &stored);
    assert_eq!(lines.len(), 2);
    assert!(lines[0].starts_with("lathe-menu-material-amount-missing"));
    assert!(lines[1].starts_with("lathe-menu-description-display"));
    let enough = BTreeMap::from([("Steel".to_owned(), 150)]);
    assert!(tooltip(&world, wrench, 1.0, &enough)[0].starts_with("lathe-menu-tooltip-display"));
    // Скидка проверяется с округлением вверх: 101 × 0,5 → 51.
    let helmet = all.recipes.get("Helmet").unwrap();
    assert!(has_materials(
        &BTreeMap::from([("Steel".to_owned(), 51)]),
        helmet,
        0.5,
        1
    ));
    assert!(!has_materials(
        &BTreeMap::from([("Steel".to_owned(), 50)]),
        helmet,
        0.5,
        1
    ));
    assert_eq!(material_line(&world, "Steel", 250).1, 2);
}

#[test]
fn amount_field_is_clamped() {
    assert_eq!(clamp_amount("20000"), "10000");
    assert_eq!(clamp_amount("15"), "15");
    assert_eq!(quantity(""), 1);
    assert_eq!(quantity("0"), 1);
    assert_eq!(quantity("7"), 7);
    let world = crate::testing::world_with(PROTOTYPES);
    let batch = LatheRecipeBatch::new("Wrench", 1, 3);
    assert!(batch_text(&world, 0, &batch).starts_with("lathe-menu-item-batch"));
    let single = LatheRecipeBatch::new("Wrench", 0, 1);
    assert!(batch_text(&world, 0, &single).starts_with("lathe-menu-item-single"));
}

#[test]
fn recipe_icon_prefers_own_then_result() {
    let world = crate::testing::world_with(PROTOTYPES);
    let all = lathe_recipes_of(&world);
    let texture = |id: &str| recipe_texture(&all.recipes[id]);
    assert_eq!(
        texture("Beaker"),
        Some(UiTexture::path("/Textures/beaker.png"))
    );
    assert_eq!(
        texture("Crowbar"),
        Some(UiTexture::prototype("CrowbarEntity"))
    );
    assert_eq!(texture("Wrench"), None);
}
