use astrocore_map::ContainerWorldExt;

use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: material
  id: Steel
  price: 0.5
- type: reagent
  id: Water
  pricePerUnit: 0.1
- type: damageType
  id: Blunt
  name: damage-type-blunt
  armorCoefficientPrice: 2
- type: entity
  id: SheetSteel
  components:
  - type: Item
  - type: Material
  - type: PhysicalComposition
    materialComposition:
      Steel: 100
  - type: Stack
    stackType: Steel
    count: 30
  - type: StackPrice
    price: 999
- type: entity
  id: Coin
  components:
  - type: Item
  - type: Stack
    stackType: Coin
    count: 10
  - type: StackPrice
    price: 2
  - type: StaticPrice
    price: 1000
- type: entity
  id: Lamp
  components:
  - type: StaticPrice
    price: 15
- type: entity
  id: Crate
  components:
  - type: StaticPrice
    price: 100
- type: entity
  id: Vest
  components:
  - type: Armor
    modifiers:
      coefficients:
        Blunt: 0.5
- type: entity
  id: Monkey
  components:
  - type: MobState
  - type: MobPrice
    price: 200
- type: entity
  id: Mystery
  components:
  - type: RandomPrice
    maxRandomPrice: 100
"#;

#[test]
fn materials_stacks_and_static_prices() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let sheet = spawn_at(&mut world, "SheetSteel", grid, 1, 1);
    // Материал по составу, цена стопки не прибавляется.
    assert_eq!(get_price(&mut world, sheet, true), 0.5 * 100.0 * 30.0);
    let coin = spawn_at(&mut world, "Coin", grid, 1, 1);
    // Цена стопки вместо постоянной.
    assert_eq!(get_price(&mut world, coin, true), 20.0);
    assert_eq!(get_estimated_price(&mut world, "Coin"), 20.0);
    assert_eq!(get_estimated_price(&mut world, "SheetSteel"), 1500.0);
    let lamp = spawn_at(&mut world, "Lamp", grid, 1, 1);
    let crate_entity = spawn_at(&mut world, "Crate", grid, 1, 1);
    world.ensure_container(
        crate_entity,
        "entity_storage",
        astrocore_map::ContainerKind::List,
    );
    world
        .insert_into_container(lamp, crate_entity, "entity_storage")
        .unwrap();
    assert_eq!(get_price(&mut world, crate_entity, true), 115.0);
    assert_eq!(get_price(&mut world, crate_entity, false), 100.0);
}

#[test]
fn armor_mobs_and_random_prices() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let vest = spawn_at(&mut world, "Vest", grid, 1, 1);
    assert_eq!(get_price(&mut world, vest, true), 2.0 * 100.0 * 0.5);
    let monkey = spawn_at(&mut world, "Monkey", grid, 1, 1);
    assert_eq!(get_price(&mut world, monkey, true), 200.0);
    let mystery = spawn_at(&mut world, "Mystery", grid, 1, 1);
    let price = get_price(&mut world, mystery, true);
    assert!((0.0..=100.0).contains(&price));
    assert_eq!(
        world.get::<RandomPrice>(mystery).unwrap().random_price,
        Some(price)
    );
}

#[test]
fn purer_gas_is_worth_more() {
    let world = world_with(
        "- type: gas\n  id: Oxygen\n  pricePerMole: 1\n- type: gas\n  id: Nitrogen\n  pricePerMole: 1\n",
    );
    let mut pure = crate::atmos::GasMixture::new(100.0);
    pure.moles[0] = 10.0;
    let mut mixed = crate::atmos::GasMixture::new(100.0);
    mixed.moles[0] = 5.0;
    mixed.moles[1] = 5.0;
    assert_eq!(gas_price(&world, &pure), 10.0);
    assert_eq!(gas_price(&world, &mixed), 5.0);
}
