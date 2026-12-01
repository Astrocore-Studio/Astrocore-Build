use bevy_ecs::world::World as GameWorld;

use super::icons::listing_sprite;
use super::listing::*;
use super::withdraw::{clamp_amount, max_withdraw, withdraw_buttons};
use crate::fixed_point::FixedPoint2;
use crate::store::data::{Currencies, Listing, ListingIcon};
use crate::testing::world_with;

const PROTOTYPES: &str = r#"
- type: currency
  id: Telecrystal
  displayName: store-currency-display-telecrystal
  cash:
    1: Telecrystal1
- type: currency
  id: StolenEssence
  displayName: store-currency-display-stolen-essence
  canWithdraw: false
- type: storeCategory
  id: Weapons
  name: store-category-weapons
  priority: 1
- type: storeCategory
  id: Ammo
  name: store-category-ammo
  priority: 0
- type: entity
  id: Pistol
  name: pistol
  description: shoots
  components:
  - type: Sprite
    sprite: Objects/Weapons/pistol.rsi
    state: icon
- type: entity
  id: Knife
  name: knife
  components:
  - type: Icon
    sprite: Objects/Weapons/knife.rsi
    state: icon
"#;

fn world() -> GameWorld {
    world_with(PROTOTYPES)
}

fn tc(n: i32) -> Currencies {
    [("Telecrystal".to_owned(), FixedPoint2::new(n))].into()
}

fn listing(id: &str, entity: &str, cost: i32, categories: &[&str]) -> Listing {
    Listing {
        id: id.to_owned(),
        product_entity: Some(entity.to_owned()),
        original_cost: tc(cost),
        categories: categories.iter().map(|c| (*c).to_owned()).collect(),
        ..Listing::default()
    }
}

#[test]
fn search_sorts_and_picks_categories() {
    let world = world();
    let listings = vec![
        listing("Pistol", "Pistol", 6, &["Weapons"]),
        listing("Knife", "Knife", 2, &["Weapons", "Ammo"]),
    ];
    // По описанию тоже ищется, без учёта регистра.
    let found = search_listings(&world, &listings, "  SHOOTS ");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, "Pistol");
    let sorted = sorted_listings(&listings);
    assert_eq!(sorted[0].id, "Knife");
    let (tabs, current) = categories(&world, &listings, "");
    let ids: Vec<&str> = tabs.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["Ammo", "Weapons"]);
    assert_eq!(current, "Ammo");
    // Выбранной категории нет среди найденного — первая.
    let (_, current) = categories(&world, &found, "Ammo");
    assert_eq!(current, "Weapons");
}

#[test]
fn rows_show_price_lock_and_restock() {
    let world = world();
    let mut pistol = listing("Pistol", "Pistol", 6, &["Weapons"]);
    let row = listing_row(&world, &pistol, &tc(10), 0.0);
    assert_eq!(row.name, "pistol");
    assert_eq!(row.description, "shoots");
    assert!(
        row.button.starts_with("store-ui-price-display"),
        "{}",
        row.button
    );
    assert!(row.can_buy);
    assert!(!listing_row(&world, &pistol, &tc(5), 0.0).can_buy);
    pistol.locked = true;
    let row = listing_row(&world, &pistol, &tc(10), 0.0);
    assert_eq!(row.button, "store-listing-locked");
    assert!(!row.can_buy);
    pistol.locked = false;
    pistol.restock_time = 1800.0;
    let row = listing_row(&world, &pistol, &tc(10), 1000.0);
    assert_eq!(row.button, "13:20");
    assert!(row.name.ends_with("store-ui-button-out-of-stock"));
    assert!(!row.can_buy);
    let free = Listing::default();
    assert_eq!(price_text(&world, &free), "store-currency-free");
}

#[test]
fn discount_text_matches_ss14_format() {
    let world = world();
    let mut pistol = listing("Pistol", "Pistol", 6, &["Weapons"]);
    assert_eq!(discount_text(&world, &pistol), "");
    pistol.add_cost_modifier("usualDiscounts", tc(-3));
    assert_eq!(discount_text(&world, &pistol), "store-ui-discount-display");
    assert_eq!(percent(-0.5), "-50%");
    assert_eq!(percent(-0.125), "-13%");
    // Две валюты: запятая и перед первой.
    pistol
        .original_cost
        .insert("StolenEssence".to_owned(), FixedPoint2::new(4));
    pistol.add_cost_modifier(
        "other",
        [("StolenEssence".to_owned(), FixedPoint2::new(-1))].into(),
    );
    let text = discount_text(&world, &pistol);
    assert!(
        text.starts_with("(, store-ui-discount-display-with-currency"),
        "{text}"
    );
    assert!(text.ends_with(')'));
}

#[test]
fn balance_and_withdraw_controls() {
    let world = world();
    let mut balance = tc(7);
    balance.insert("StolenEssence".to_owned(), FixedPoint2::new(12));
    assert!(can_withdraw_any(&world, &balance));
    assert!(!can_withdraw_any(&world, &tc(0)));
    let essence: Currencies = [("StolenEssence".to_owned(), FixedPoint2::new(5))].into();
    assert!(!can_withdraw_any(&world, &essence));
    assert_eq!(balance_text(&world, &balance).lines().count(), 2);
    let buttons = withdraw_buttons(&world, &balance);
    assert_eq!(buttons.len(), 1);
    assert_eq!(buttons[0].currency, "Telecrystal");
    assert_eq!(buttons[0].amount, 7);
    // Предел — наибольший баланс среди всех валют, как в SS14.
    assert_eq!(max_withdraw(&balance), 12);
    assert_eq!(clamp_amount(0, 12), 1);
    assert_eq!(clamp_amount(20, 12), 12);
}

#[test]
fn listing_icons_prefer_own_then_prototype() {
    let world = world();
    let pistol = listing("Pistol", "Pistol", 6, &["Weapons"]);
    let sprite = listing_sprite(&world, &pistol).unwrap();
    assert_eq!(sprite.state.as_deref(), Some("icon"));
    assert_eq!(sprite.sprite.as_deref(), Some("Objects/Weapons/pistol.rsi"));
    let knife = listing("Knife", "Knife", 2, &["Weapons"]);
    let sprite = listing_sprite(&world, &knife).unwrap();
    assert_eq!(sprite.sprite.as_deref(), Some("Objects/Weapons/knife.rsi"));
    let mut own = pistol.clone();
    own.icon = Some(ListingIcon::Rsi {
        sprite: "Objects/Misc/pens.rsi".to_owned(),
        state: "pen".to_owned(),
    });
    let sprite = listing_sprite(&world, &own).unwrap();
    assert_eq!(sprite.sprite.as_deref(), Some("Objects/Misc/pens.rsi"));
    assert!(listing_sprite(&world, &Listing::default()).is_none());
}
