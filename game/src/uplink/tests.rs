use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::surplus::random_content;
use super::*;
use crate::fixed_point::FixedPoint2;
use crate::hands::HandsWorldExt;
use crate::pda::ringer::RingerAccessUplink;
use crate::pda::try_toggle_uplink;
use crate::store::{Store, StoreDiscount};
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: currency
  id: Telecrystal
  displayName: store-currency-display-telecrystal
- type: storeCategory
  id: UplinkWeaponry
  name: store-category-weapons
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
  categories: [ UplinkWeaponry ]
- type: listing
  id: UplinkKnife
  productEntity: Knife
  cost:
    Telecrystal: 1
  categories: [ UplinkWeaponry ]
- type: entity
  id: StorePresetUplink
  abstract: true
  components:
  - type: Store
    name: store-preset-name-uplink
    categories: [ UplinkWeaponry ]
    currencyWhitelist: [ Telecrystal ]
- type: entity
  parent: StorePresetUplink
  id: StorePresetRemoteUplink
  components:
  - type: RingerAccessUplink
- type: entity
  id: Human
  components:
  - type: MindContainer
  - type: Hands
    startingHands:
      hand_right:
        location: Right
- type: entity
  id: TestPDA
  components:
  - type: Item
  - type: Pda
  - type: Ringer
  - type: RingerUplink
  - type: RemoteStore
- type: entity
  id: TestSurplus
  parent: StorePresetUplink
  components:
  - type: EntityStorage
  - type: SurplusBundle
    totalPrice: 5
"#;

fn agent(world: &mut World, grid: Entity) -> (Entity, Entity) {
    let body = spawn_at(world, "Human", grid, 1, 1);
    let mind = crate::mind::create_mind(world, None, Some("Agent"));
    crate::mind::transfer_to(world, mind, Some(body), false, false);
    (body, mind)
}

fn uplink_stores(world: &mut World) -> Vec<Entity> {
    world
        .query::<(Entity, &RingerAccessUplink)>()
        .iter(world)
        .map(|(e, _)| e)
        .collect()
}

#[test]
fn uplink_goes_to_held_pda_with_code_balance_and_discounts() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let (body, mind) = agent(&mut world, grid);
    let pda = spawn_at(&mut world, "TestPDA", grid, 1, 1);
    assert!(world.try_pickup_any_hand(body, pda, false));
    assert_eq!(find_uplink_target(&world, body), Some(pda));
    let (result, code) = add_uplink(&mut world, body, FixedPoint2::new(20), None, true, false);
    assert_eq!(result, AddUplinkResult::Pda);
    let code = code.unwrap();
    assert_eq!(code_text(&code).split('-').count(), 6);
    let stores = uplink_stores(&mut world);
    assert_eq!(stores.len(), 1);
    let store = stores[0];
    let comp = world.get::<Store>(store).unwrap();
    assert_eq!(comp.account_owner, Some(mind));
    assert_eq!(comp.balance[TELECRYSTAL], FixedPoint2::new(20));
    // Скидка разыграна по доступным товарам.
    assert_eq!(
        world.get::<StoreDiscount>(store).unwrap().discounts.len(),
        1
    );
    // Код на звонке открывает этот магазин в КПК.
    assert!(try_toggle_uplink(&mut world, pda, &code));
    assert_eq!(
        crate::pda::system::unlocked_store(&mut world, pda),
        Some(store)
    );
}

#[test]
fn uplink_without_pda_fails_and_removes_store() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let (body, _) = agent(&mut world, grid);
    let (result, code) = add_uplink(&mut world, body, FixedPoint2::new(20), None, false, false);
    assert_eq!(result, AddUplinkResult::Failure);
    assert!(code.is_none());
    assert!(uplink_stores(&mut world).is_empty());
}

#[test]
fn bound_uplink_opens_only_on_its_pda() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let (body, _) = agent(&mut world, grid);
    let pda = spawn_at(&mut world, "TestPDA", grid, 1, 1);
    let other = spawn_at(&mut world, "TestPDA", grid, 2, 1);
    let (_, code) = add_uplink(
        &mut world,
        body,
        FixedPoint2::new(20),
        Some(pda),
        false,
        true,
    );
    let code = code.unwrap();
    assert!(!try_toggle_uplink(&mut world, other, &code));
    assert!(try_toggle_uplink(&mut world, pda, &code));
}

#[test]
fn surplus_bundle_fills_up_to_its_price() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let bundle = spawn_at(&mut world, "TestSurplus", grid, 3, 3);
    let content = random_content(&mut world, bundle);
    let total: i32 = content
        .iter()
        .map(|l| l.cost().values().map(|c| c.0).sum::<i32>())
        .sum();
    assert!(total >= 500, "{total}");
    // Как в SS14: последний товар может выйти за сумму, но не больше одного дорогого.
    assert!(total < 500 + 600, "{total}");
    assert!(!content.is_empty());
}
