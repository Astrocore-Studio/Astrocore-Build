use astrocore_ecs::GameWorldExt;

use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: accessLevel
  id: Bar
- type: entity
  id: Human
  components:
  - type: DoAfter
  - type: Hands
    startingHands:
      hand_right:
        location: Right
- type: entity
  id: Chips
  components:
  - type: Item
- type: entity
  id: Cola
  components:
  - type: Item
- type: entity
  id: Shotgun
  components:
  - type: Item
- type: entity
  id: Knife
  components:
  - type: Item
- type: vendingMachineInventory
  id: SnackInventory
  categories:
  - name: vending-machine-category-snacks
    icon: { entity: Chips }
    startingInventory:
      Chips: 2
      Missing: 5
  - name: vending-machine-category-soft-drinks
    icon: { entity: Cola }
    startingInventory:
      Cola: 1
    contrabandInventory:
      Shotgun: 1
    emaggedInventory:
      Knife: 1
- type: entity
  id: SnackVend
  components:
  - type: ApcPowerReceiver
    needsPower: false
  - type: Appearance
  - type: WiresPanel
  - type: VendingMachine
    pack: SnackInventory
  - type: VendingMachineEject
- type: entity
  id: BarVend
  parent: SnackVend
  components:
  - type: AccessReader
    access: [ [ Bar ] ]
- type: vendingMachineInventory
  id: PlainInventory
  categories:
  - name: vending-machine-category-snacks
    startingInventory:
      Chips: 1
- type: entity
  id: Plain
  parent: SnackVend
  components:
  - type: VendingMachine
    pack: PlainInventory
- type: entity
  id: SnackRestock
  components:
  - type: Item
  - type: VendingMachineRestock
    canRestock: [ SnackInventory ]
"#;

fn run(world: &mut World, seconds: f32) {
    let rate = f32::from(world.resource::<GameTime>().tick_rate);
    for _ in 0..(seconds * rate).ceil() as u32 {
        world.run_tick();
    }
}

fn count(world: &mut World, prototype: &str) -> usize {
    world
        .query::<&astrocore_ecs::MetaData>()
        .iter(world)
        .filter(|m| m.prototype.as_deref() == Some(prototype))
        .count()
}

fn visual(world: &World, entity: Entity) -> Option<String> {
    match world.appearance(entity, VISUAL_STATE) {
        Some(astrocore_net::AppearanceValue::Text(state)) => Some(state.clone()),
        _ => None,
    }
}

#[test]
fn stock_comes_from_the_pack_and_items_are_vended_one_at_a_time() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "Human", grid, 1, 1);
    let vend = spawn_at(&mut world, "SnackVend", grid, 2, 2);
    // Неизвестный прототип пропускается.
    let stock = regular_amounts(&world, vend);
    assert_eq!(stock.get("Chips"), Some(&2));
    assert_eq!(stock.get("Cola"), Some(&1));
    assert!(!stock.contains_key("Missing"));
    assert_eq!(visual(&world, vend).as_deref(), Some("Normal"));

    authorized_vend(&mut world, vend, user, InventoryType::Regular, "Chips");
    assert_eq!(visual(&world, vend).as_deref(), Some("Eject"));
    // Пока выдаёт — второй заказ не принимается.
    authorized_vend(&mut world, vend, user, InventoryType::Regular, "Cola");
    assert_eq!(regular_amounts(&world, vend).get("Cola"), Some(&1));
    run(&mut world, 1.3);
    assert_eq!(count(&mut world, "Chips"), 1);
    assert_eq!(regular_amounts(&world, vend).get("Chips"), Some(&1));
    assert_eq!(visual(&world, vend).as_deref(), Some("Normal"));

    authorized_vend(&mut world, vend, user, InventoryType::Regular, "Cola");
    run(&mut world, 1.3);
    // Кончилось — отказ.
    authorized_vend(&mut world, vend, user, InventoryType::Regular, "Cola");
    assert_eq!(visual(&world, vend).as_deref(), Some("Deny"));
    run(&mut world, 2.1);
    assert_eq!(visual(&world, vend).as_deref(), Some("Normal"));
    assert_eq!(count(&mut world, "Cola"), 1);
}

#[test]
fn access_and_contraband_limit_what_is_vended() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "Human", grid, 1, 1);
    let bar = spawn_at(&mut world, "BarVend", grid, 2, 2);
    authorized_vend(&mut world, bar, user, InventoryType::Regular, "Chips");
    assert_eq!(visual(&world, bar).as_deref(), Some("Deny"));
    assert_eq!(regular_amounts(&world, bar).get("Chips"), Some(&2));

    let vend = spawn_at(&mut world, "SnackVend", grid, 3, 3);
    assert!(
        !available_inventory(&world, vend)
            .iter()
            .any(|e| e.id == "Shotgun")
    );
    // Контрабанду без провода не выдать.
    authorized_vend(&mut world, vend, user, InventoryType::Contraband, "Shotgun");
    run(&mut world, 2.5);
    assert_eq!(count(&mut world, "Shotgun"), 0);
    set_contraband(&mut world, vend, true);
    assert!(
        available_inventory(&world, vend)
            .iter()
            .any(|e| e.id == "Shotgun")
    );
    authorized_vend(&mut world, vend, user, InventoryType::Contraband, "Shotgun");
    run(&mut world, 1.3);
    assert_eq!(count(&mut world, "Shotgun"), 1);
}

#[test]
fn broken_machine_refuses_and_heals_back() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "Human", grid, 1, 1);
    let vend = spawn_at(&mut world, "SnackVend", grid, 2, 2);
    world.raise(vend, &mut Broken);
    assert_eq!(visual(&world, vend).as_deref(), Some("Broken"));
    let mut attempt = ActivatableUiOpenAttempt {
        user,
        cancelled: false,
    };
    world.raise(vend, &mut attempt);
    assert!(attempt.cancelled);
    authorized_vend(&mut world, vend, user, InventoryType::Regular, "Chips");
    run(&mut world, 1.3);
    assert_eq!(count(&mut world, "Chips"), 0);
    let mut healed = DamageChanged {
        delta: None,
        damage_increased: false,
        interrupts_do_afters: false,
        origin: None,
    };
    world.raise(vend, &mut healed);
    assert!(!world.get::<VendingMachine>(vend).unwrap().broken);
}

#[test]
fn restock_needs_an_open_panel_and_caps_at_three_packs() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "Human", grid, 1, 1);
    let vend = spawn_at(&mut world, "SnackVend", grid, 1, 1);
    let mut kit = spawn_at(&mut world, "SnackRestock", grid, 1, 1);
    let click = world.map_coordinates(vend).unwrap();
    let use_kit = |world: &mut World, kit: Entity| {
        let mut event = AfterInteract {
            user,
            used: kit,
            target: Some(vend),
            click,
            can_reach: true,
            handled: false,
        };
        world.raise(kit, &mut event);
        event.handled
    };
    assert!(!use_kit(&mut world, kit));
    world
        .get_mut::<crate::wires::WiresPanel>(vend)
        .unwrap()
        .open = true;
    for _ in 0..3 {
        assert!(use_kit(&mut world, kit));
        run(&mut world, 5.2);
        world.flush_deletions();
        assert!(world.get_entity(kit).is_err());
        kit = spawn_at(&mut world, "SnackRestock", grid, 1, 1);
    }
    // 2 + 2 + 2 + 2, но не больше трёх запасов набора.
    assert_eq!(regular_amounts(&world, vend).get("Chips"), Some(&6));
}

#[test]
fn shooting_wire_and_random_eject_use_the_stock() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let vend = spawn_at(&mut world, "SnackVend", grid, 2, 2);
    set_shooting(&mut world, vend, true);
    assert!(world.get::<VendingMachineShoot>(vend).is_some());
    eject_random(&mut world, vend, true, true);
    let left: u32 = available_inventory(&world, vend)
        .iter()
        .map(|e| e.amount)
        .sum();
    assert_eq!(left, 2);
    assert_eq!(count(&mut world, "Chips") + count(&mut world, "Cola"), 1);
}

#[test]
fn categories_are_read_from_the_pack() {
    let world = world_with(PROTOTYPES);
    let categories = inventory_categories(&world, "SnackInventory");
    assert_eq!(categories.len(), 2);
    assert_eq!(categories[0].name, "vending-machine-category-snacks");
    assert_eq!(
        categories[0].icon,
        Some(crate::sprite_specifier::SpriteSpecifier::EntityPrototype(
            "Chips".into()
        ))
    );
    assert_eq!(categories[1].contraband, vec![("Shotgun".to_owned(), 1)]);
}

#[test]
fn emag_opens_hidden_stock_and_skips_access() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "Human", grid, 1, 1);
    let bar = spawn_at(&mut world, "BarVend", grid, 2, 2);
    assert!(!all_inventory(&world, bar).iter().any(|e| e.id == "Knife"));
    // Без взлома и доступа — отказ.
    authorized_vend(&mut world, bar, user, InventoryType::Emagged, "Knife");
    assert_eq!(visual(&world, bar).as_deref(), Some("Deny"));
    run(&mut world, 2.5);
    let mut event = crate::emag::GotEmagged::new(user, crate::emag::EmagType::INTERACTION);
    world.raise(bar, &mut event);
    assert!(event.handled);
    world.add_comp(
        bar,
        crate::emag::Emagged {
            emag_type: crate::emag::EmagType::INTERACTION,
        },
    );
    assert!(all_inventory(&world, bar).iter().any(|e| e.id == "Knife"));
    authorized_vend(&mut world, bar, user, InventoryType::Emagged, "Knife");
    run(&mut world, 1.3);
    assert_eq!(count(&mut world, "Knife"), 1);
    // Автомат без взломанного запаса взлом не принимает.
    let plain = spawn_at(&mut world, "Plain", grid, 4, 4);
    let mut event = crate::emag::GotEmagged::new(user, crate::emag::EmagType::INTERACTION);
    world.raise(plain, &mut event);
    assert!(!event.handled);
}
