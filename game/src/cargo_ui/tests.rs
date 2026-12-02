use super::*;

const PROTOTYPES: &str = r#"
- type: cargoProduct
  id: Lamps
  name: Lamps
  description: bright lights
  product: Lamp
  cost: 300
  category: Engineering
  icon:
    sprite: Objects/Power/lamp.rsi
    state: icon
- type: cargoProduct
  id: Bandages
  name: bandages
  description: soft
  product: Lamp
  cost: 100
  category: Medical
- type: cargoProduct
  id: Wrench
  name: wrench
  description: heavy lamp-shaped tool
  product: Lamp
  cost: 50
  category: Engineering
- type: entity
  id: Lamp
"#;

fn products(world: &GameWorld) -> Vec<CargoProduct> {
    ["Lamps", "Bandages", "Wrench"]
        .iter()
        .filter_map(|id| cargo_product(world, id))
        .collect()
}

fn ids(list: &[CargoProduct]) -> Vec<&str> {
    list.iter().map(|p| p.id.as_str()).collect()
}

#[test]
fn products_are_sorted_and_filtered_by_category_or_search() {
    let world = crate::testing::world_with(PROTOTYPES);
    let all = products(&world);
    assert_eq!(
        categories(&world, &all),
        vec![
            "cargo-console-menu-populate-categories-all-text".to_owned(),
            "Engineering".to_owned(),
            "Medical".to_owned()
        ]
    );
    // По алфавиту без учёта регистра.
    assert_eq!(
        ids(&shown_products(&world, &all, None, "")),
        ["Bandages", "Lamps", "Wrench"]
    );
    assert_eq!(
        ids(&shown_products(&world, &all, Some("Engineering"), "")),
        ["Lamps", "Wrench"]
    );
    // Поиск — по названию и описанию, категория при поиске не учитывается.
    assert_eq!(
        ids(&shown_products(&world, &all, Some("Medical"), " LAMP ")),
        ["Lamps", "Wrench"]
    );
}

#[test]
fn order_amount_and_transfers_follow_the_console_limits() {
    assert!(!amount_allowed(0, 20));
    assert!(amount_allowed(20, 20));
    assert!(!amount_allowed(21, 20));
    let state = CargoConsoleInterfaceState {
        balance: 1999,
        transfer_limit: 0.2,
        next_account_action_time: 60.0,
        ..CargoConsoleInterfaceState::default()
    };
    assert_eq!(transfer_limit(&state), 399);
    assert!(!transfer_allowed(&state, 399, 59.0));
    assert!(transfer_allowed(&state, 399, 60.0));
    assert!(!transfer_allowed(&state, 400, 60.0));
    assert!(!transfer_allowed(&state, 0, 60.0));
}

#[test]
fn menu_resets_for_another_console() {
    let mut world = GameWorld::new();
    let first = world.spawn_empty().id();
    let second = world.spawn_empty().id();
    menu_for(&mut world, first).search = "lamp".into();
    assert_eq!(menu_for(&mut world, first).search, "lamp");
    assert!(menu_for(&mut world, second).search.is_empty());
    assert_eq!(world.resource::<CargoMenu>().console, Some(second));
}

#[test]
fn bounty_rows_show_manifest_countdown_and_time() {
    let mut world = crate::testing::world_with(
        r#"
- type: cargoBounty
  id: BountyBread
  reward: 2000
  entries:
  - name: bread
    amount: 3
    whitelist:
      tags: [ Bread ]
  - name: cheese
    whitelist:
      tags: [ Cheese ]
"#,
    );
    let bounty = cargo_bounty(&world, "BountyBread").unwrap();
    // Без строк перевода — ключи как есть.
    assert_eq!(manifest(&world, &bounty), "bounty-console-manifest-label");
    world.insert_resource(GameTime::default());
    let now = client_seconds(&world);
    assert_eq!(skip_label(&world, now + 75.4).as_deref(), Some("01:15"));
    assert_eq!(skip_label(&world, now), None);
    assert_eq!(timestamp(3723.9), "01:02:03");
}

#[test]
fn product_icon_comes_from_its_prototype() {
    let world = crate::testing::world_with(PROTOTYPES);
    let lamps = cargo_product(&world, "Lamps").unwrap();
    assert_eq!(
        lamps.icon.map(|i| i.ui_texture()),
        Some(UiTexture::rsi("Objects/Power/lamp.rsi", "icon"))
    );
    assert_eq!(cargo_product(&world, "Bandages").unwrap().icon, None);
}
