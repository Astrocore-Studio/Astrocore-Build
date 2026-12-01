use astrocore_ecs::{EventWorldExt, GameTime};
use astrocore_map::TransformWorldExt;
use astrocore_ui::BoundUiMessage;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{
    StoreBuyListingMessage, StoreRequestRefundMessage, StoreRequestWithdrawMessage,
};
use super::discounts::DISCOUNTED_CATEGORY;
use super::*;
use crate::fixed_point::FixedPoint2;
use crate::hands::HandsWorldExt;
use crate::interaction::{AfterInteract, UseInHand};
use crate::stack::Stack;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: currency
  id: Telecrystal
  displayName: store-currency-display-telecrystal
  cash:
    1: Telecrystal1
- type: currency
  id: StolenEssence
  canWithdraw: false
- type: stack
  id: Telecrystal
  spawn: Telecrystal1
  maxCount: 100
- type: entity
  id: Telecrystal1
  components:
  - type: Item
  - type: Stack
    stackType: Telecrystal
    count: 1
  - type: Currency
    price:
      Telecrystal: 1
- type: entity
  id: Telecrystal5
  parent: Telecrystal1
  components:
  - type: Stack
    stackType: Telecrystal
    count: 5
- type: storeCategory
  id: UplinkWeapons
  name: store-category-weapons
- type: storeCategory
  id: Other
  name: store-category-other
- type: discountCategory
  id: usualDiscounts
  weight: 80
- type: entity
  id: Pistol
  components:
  - type: Item
- type: entity
  id: Knife
  components:
  - type: Item
- type: listing
  id: UplinkPistol
  productEntity: Pistol
  discountCategory: usualDiscounts
  discountDownTo:
    Telecrystal: 2
  cost:
    Telecrystal: 6
  categories:
  - UplinkWeapons
- type: listing
  id: UplinkKnife
  name: uplink-knife-name
  productEntity: Knife
  cost:
    Telecrystal: 2
  categories:
  - UplinkWeapons
  conditions:
  - !type:ListingLimitedStockCondition
    stock: 1
- type: listing
  id: UplinkLocked
  productEntity: Knife
  cost:
    Telecrystal: 1
  categories:
  - UplinkWeapons
  conditions:
  - !type:BuyBeforeCondition
    lock: true
    whitelist:
    - UplinkKnife
- type: listing
  id: OtherThing
  productEntity: Knife
  cost:
    Telecrystal: 1
  categories:
  - Other
- type: entity
  id: Human
  components:
  - type: Hands
    startingHands:
      hand_right:
        location: Right
      hand_left:
        location: Left
- type: entity
  id: TestUplink
  components:
  - type: Item
  - type: Store
    refundAllowed: true
    categories:
    - UplinkWeapons
    currencyWhitelist:
    - Telecrystal
    balance:
      Telecrystal: 10
- type: entity
  id: TestPda
  components:
  - type: RemoteStore
  - type: UserInterface
    interfaces:
      enum.StoreUiKey.Key:
        type: StoreBoundUserInterface
- type: entity
  id: TestCocoon
  components:
  - type: StoreCurrencyGenerator
    currency: Telecrystal
    generationDelay: 10
    maxAmount: 2
"#;

fn advance(world: &mut World, seconds: u32) {
    let rate = u32::from(world.resource::<GameTime>().tick_rate);
    world.resource_mut::<GameTime>().tick.0 += rate * seconds;
}

fn setup() -> (World, Entity, Entity, Entity) {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let buyer = spawn_at(&mut world, "Human", grid, 1, 1);
    let store = spawn_at(&mut world, "TestUplink", grid, 1, 1);
    (world, grid, buyer, store)
}

fn balance(world: &World, store: Entity) -> FixedPoint2 {
    world.get::<Store>(store).unwrap().balance["Telecrystal"]
}

fn send<M: Clone + Send + Sync + 'static>(
    world: &mut World,
    ui: Entity,
    actor: Entity,
    message: M,
) {
    let mut event = BoundUiMessage {
        entity: ui,
        key: STORE_UI_KEY.to_owned(),
        actor,
        message,
    };
    world.raise(ui, &mut event);
}

fn buy(world: &mut World, store: Entity, buyer: Entity, listing: &str) {
    let message = StoreBuyListingMessage {
        listing: listing.to_owned(),
        sound_source: None,
    };
    send(world, store, buyer, message);
}

fn catalog_entry(world: &World, store: Entity, id: &str) -> Listing {
    world
        .get::<Store>(store)
        .unwrap()
        .full_listings_catalog
        .iter()
        .find(|l| l.id == id)
        .unwrap()
        .clone()
}

#[test]
fn cost_modifiers_stack_clamp_and_keep_first_source() {
    let mut listing = Listing {
        original_cost: [("Telecrystal".to_owned(), FixedPoint2::new(6))].into(),
        ..Default::default()
    };
    let minus = |n| [("Telecrystal".to_owned(), FixedPoint2::new(n))].into();
    listing.add_cost_modifier("a", minus(-4));
    listing.add_cost_modifier("a", minus(-1));
    assert_eq!(listing.cost()["Telecrystal"], FixedPoint2::new(2));
    listing.add_cost_modifier("b", minus(-5));
    assert_eq!(listing.cost()["Telecrystal"], FixedPoint2::ZERO);
    let relative = listing.modifiers_summary_relative();
    assert!((relative["Telecrystal"] + 1.5).abs() < 1e-6);
    listing.remove_cost_modifier("b");
    assert_eq!(listing.cost()["Telecrystal"], FixedPoint2::new(2));
    let poor = [("Telecrystal".to_owned(), FixedPoint2::new(1))].into();
    assert!(!listing.can_buy_with(&poor));
}

#[test]
fn store_map_init_loads_catalog_and_interface() {
    let (world, _, _, store) = setup();
    let comp = world.get::<Store>(store).unwrap();
    let ids: Vec<&str> = comp
        .full_listings_catalog
        .iter()
        .map(|l| l.id.as_str())
        .collect();
    assert_eq!(
        ids,
        ["OtherThing", "UplinkKnife", "UplinkLocked", "UplinkPistol"]
    );
    assert!(comp.starting_map.is_some());
    let ui = world.get::<astrocore_ui::UserInterface>(store).unwrap();
    assert_eq!(ui.interfaces[STORE_UI_KEY].kind, "StoreBoundUserInterface");
}

#[test]
fn currency_stack_is_inserted_and_consumed() {
    let (mut world, grid, buyer, store) = setup();
    let crystals = spawn_at(&mut world, "Telecrystal5", grid, 1, 1);
    let click = world.map_coordinates(store).unwrap();
    let mut event = AfterInteract {
        user: buyer,
        used: crystals,
        target: Some(store),
        click,
        can_reach: true,
        handled: false,
    };
    world.raise(crystals, &mut event);
    assert!(event.handled);
    assert_eq!(balance(&world, store), FixedPoint2::new(15));
    assert!(
        world
            .get::<Currency>(crystals)
            .is_none_or(|c| c.price.is_empty())
    );
    // Валюта вне белого списка не принимается целиком.
    let essence = [
        ("Telecrystal".to_owned(), FixedPoint2::new(1)),
        ("StolenEssence".to_owned(), FixedPoint2::new(1)),
    ]
    .into();
    assert!(!try_add_currency(&mut world, &essence, store));
    assert_eq!(balance(&world, store), FixedPoint2::new(15));
}

#[test]
fn available_listings_filter_categories_and_lock() {
    let (mut world, _, buyer, store) = setup();
    let available = get_available_listings(&mut world, buyer, store);
    let ids: Vec<&str> = available.iter().map(|l| l.id.as_str()).collect();
    assert_eq!(ids, ["UplinkKnife", "UplinkLocked", "UplinkPistol"]);
    assert!(
        available
            .iter()
            .find(|l| l.id == "UplinkLocked")
            .unwrap()
            .locked
    );
    // Заперт — купить нельзя.
    buy(&mut world, store, buyer, "UplinkLocked");
    assert_eq!(balance(&world, store), FixedPoint2::new(10));
    // Купили нож — заперто открылось, а нож распродан (запас 1).
    buy(&mut world, store, buyer, "UplinkKnife");
    let available = get_available_listings(&mut world, buyer, store);
    let ids: Vec<&str> = available.iter().map(|l| l.id.as_str()).collect();
    assert_eq!(ids, ["UplinkLocked", "UplinkPistol"]);
    assert!(!available[0].locked);
}

#[test]
fn buy_spends_balance_gives_item_and_refund_restores() {
    let (mut world, _, buyer, store) = setup();
    buy(&mut world, store, buyer, "UplinkPistol");
    assert_eq!(balance(&world, store), FixedPoint2::new(4));
    let held = world.held_items(buyer);
    assert_eq!(held.len(), 1);
    let pistol = held[0];
    let comp = world.get::<Store>(store).unwrap();
    assert_eq!(comp.bought_entities, vec![pistol]);
    assert_eq!(comp.balance_spent["Telecrystal"], FixedPoint2::new(6));
    assert_eq!(
        world.get::<StoreRefund>(pistol).unwrap().store_entity,
        Some(store)
    );
    assert_eq!(
        catalog_entry(&world, store, "UplinkPistol").purchase_amount,
        1
    );
    // Не хватает денег — ничего.
    buy(&mut world, store, buyer, "UplinkPistol");
    assert_eq!(balance(&world, store), FixedPoint2::new(4));
    assert_eq!(world.held_items(buyer).len(), 1);
    // Возврат.
    send(&mut world, store, buyer, StoreRequestRefundMessage);
    assert!(world.get_entity(pistol).is_err());
    let comp = world.get::<Store>(store).unwrap();
    assert_eq!(comp.balance["Telecrystal"], FixedPoint2::new(10));
    assert!(comp.bought_entities.is_empty());
    assert!(comp.balance_spent.is_empty());
    assert_eq!(
        catalog_entry(&world, store, "UplinkPistol").purchase_amount,
        0
    );
}

#[test]
fn using_purchase_after_refund_window_disables_refund() {
    let (mut world, _, buyer, store) = setup();
    buy(&mut world, store, buyer, "UplinkPistol");
    let pistol = world.held_items(buyer)[0];
    let mut use_in_hand = UseInHand {
        user: buyer,
        used: pistol,
        handled: false,
        apply_delay: false,
    };
    world.raise(pistol, &mut use_in_hand);
    assert!(world.get::<Store>(store).unwrap().refund_allowed);
    advance(&mut world, 301);
    world.raise(pistol, &mut use_in_hand);
    assert!(!world.get::<Store>(store).unwrap().refund_allowed);
    send(&mut world, store, buyer, StoreRequestRefundMessage);
    assert!(world.get_entity(pistol).is_ok());
    assert_eq!(balance(&world, store), FixedPoint2::new(4));
}

#[test]
fn deleted_purchase_is_forgotten() {
    let (mut world, _, buyer, store) = setup();
    buy(&mut world, store, buyer, "UplinkPistol");
    let pistol = world.held_items(buyer)[0];
    astrocore_ecs::LifecycleWorldExt::delete_entity(&mut world, pistol);
    assert!(
        world
            .get::<Store>(store)
            .unwrap()
            .bought_entities
            .is_empty()
    );
}

#[test]
fn withdraw_spawns_cash_stack_in_hand() {
    let (mut world, _, buyer, store) = setup();
    let message = StoreRequestWithdrawMessage {
        currency: "Telecrystal".to_owned(),
        amount: 7,
    };
    send(&mut world, store, buyer, message);
    assert_eq!(balance(&world, store), FixedPoint2::new(3));
    let held = world.held_items(buyer);
    assert_eq!(held.len(), 1);
    assert_eq!(world.get::<Stack>(held[0]).unwrap().count, 7);
    // Больше баланса — ничего.
    let message = StoreRequestWithdrawMessage {
        currency: "Telecrystal".to_owned(),
        amount: 4,
    };
    send(&mut world, store, buyer, message);
    assert_eq!(balance(&world, store), FixedPoint2::new(3));
}

#[test]
fn discounts_apply_and_end_after_purchase() {
    let (mut world, _, buyer, store) = setup();
    let listings = get_available_listings(&mut world, buyer, store)
        .into_iter()
        .map(|l| l.id)
        .collect();
    world.raise_broadcast(&mut StoreInitialized {
        target_user: buyer,
        store,
        use_discounts: true,
        listings,
    });
    let discounts = world.get::<StoreDiscount>(store).unwrap().discounts.clone();
    // Единственный скидочный товар выбирается один раз.
    assert_eq!(discounts.len(), 1);
    assert_eq!(discounts[0].listing_id, "UplinkPistol");
    let pistol = catalog_entry(&world, store, "UplinkPistol");
    let cost = pistol.cost()["Telecrystal"];
    assert!(
        cost >= FixedPoint2::new(2) && cost < FixedPoint2::new(6),
        "{cost}"
    );
    assert!(pistol.categories.iter().any(|c| c == DISCOUNTED_CATEGORY));
    buy(&mut world, store, buyer, "UplinkPistol");
    assert_eq!(balance(&world, store), FixedPoint2::new(10) - cost);
    let pistol = catalog_entry(&world, store, "UplinkPistol");
    assert_eq!(pistol.cost()["Telecrystal"], FixedPoint2::new(6));
    assert!(!pistol.categories.iter().any(|c| c == DISCOUNTED_CATEGORY));
    // Скидки сохраняются при обновлении каталога.
    world.raise_broadcast(&mut StoreInitialized {
        target_user: buyer,
        store,
        use_discounts: true,
        listings: vec!["UplinkPistol".to_owned()],
    });
    let discounted = catalog_entry(&world, store, "UplinkPistol").cost();
    refresh_all_listings(&mut world, store);
    assert_eq!(
        catalog_entry(&world, store, "UplinkPistol").cost(),
        discounted
    );
}

#[test]
fn generator_accumulates_until_full_and_store_collects() {
    let (mut world, grid, buyer, store) = setup();
    let cocoon = spawn_at(&mut world, "TestCocoon", grid, 2, 1);
    for _ in 0..4 {
        advance(&mut world, 10);
        super::generator::update_generators(&mut world);
    }
    let amount = world.get::<StoreCurrencyGenerator>(cocoon).unwrap().amount;
    assert_eq!(amount, FixedPoint2::new(2));
    // Не магазин — ничего.
    super::generator::attempt_collection(&mut world, cocoon, buyer, buyer);
    assert_eq!(balance(&world, store), FixedPoint2::new(10));
    super::generator::attempt_collection(&mut world, cocoon, store, buyer);
    assert_eq!(balance(&world, store), FixedPoint2::new(12));
    let amount = world.get::<StoreCurrencyGenerator>(cocoon).unwrap().amount;
    assert_eq!(amount, FixedPoint2::ZERO);
}

#[test]
fn remote_store_relays_purchase() {
    let (mut world, grid, buyer, store) = setup();
    let pda = spawn_at(&mut world, "TestPda", grid, 1, 1);
    super::balance::set_remote_store(&mut world, pda, Some(store));
    assert_eq!(get_store(&mut world, pda), Some(store));
    buy(&mut world, pda, buyer, "UplinkKnife");
    assert_eq!(balance(&world, store), FixedPoint2::new(8));
    assert_eq!(world.held_items(buyer).len(), 1);
}

#[test]
fn owner_only_store_rejects_other_minds() {
    let (mut world, grid, buyer, store) = setup();
    world.get_mut::<Store>(store).unwrap().owner_only = true;
    let other = spawn_at(&mut world, "Human", grid, 2, 1);
    for (body, name) in [(buyer, "Owner"), (other, "Other")] {
        let mind = crate::mind::create_mind(&mut world, None, Some(name));
        crate::mind::transfer_to(&mut world, mind, Some(body), false, false);
    }
    let mut attempt = crate::activatable_ui::ActivatableUiOpenAttempt {
        user: buyer,
        cancelled: false,
    };
    world.raise(store, &mut attempt);
    assert!(!attempt.cancelled);
    let mut attempt = crate::activatable_ui::ActivatableUiOpenAttempt {
        user: other,
        cancelled: false,
    };
    world.raise(store, &mut attempt);
    assert!(attempt.cancelled);
}

#[test]
fn buy_before_whitelist_uses_last_found_listing() {
    let (mut world, _, _, store) = setup();
    let node = astrocore_data::parse_yaml(
        "!type:BuyBeforeCondition\nwhitelist: [UplinkKnife, UplinkPistol]\n",
    )
    .unwrap();
    let condition = super::conditions::ListingCondition::parse(&node).unwrap();
    let listing = Listing::default();
    let check = |world: &World| {
        let args = super::conditions::ConditionArgs {
            buyer: store,
            store: Some(store),
            listing: &listing,
        };
        condition.check(world, &args)
    };
    assert!(!check(&world));
    // Куплен только первый из списка — решает последний найденный.
    for l in &mut world.get_mut::<Store>(store).unwrap().full_listings_catalog {
        if l.id == "UplinkKnife" {
            l.purchase_amount = 1;
        }
    }
    assert!(!check(&world));
    for l in &mut world.get_mut::<Store>(store).unwrap().full_listings_catalog {
        if l.id == "UplinkPistol" {
            l.purchase_amount = 1;
        }
    }
    assert!(check(&world));
}
