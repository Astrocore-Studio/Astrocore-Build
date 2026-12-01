use astrocore_data::DataNode;
use astrocore_ecs::EventWorldExt;
use astrocore_map::{EntityCoordinates, MapCoordinates, SpawnWorldExt, TransformWorldExt};
use astrocore_math::Vec2;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::*;
use crate::actions::{ActionEvent, GetItemActions};
use crate::guns::ShotAttempted;
use crate::hands::HandsWorldExt;
use crate::interaction::BeforeInteractHand;
use crate::inventory::{Equipped, SlotFlags, Unequipped};
use crate::item_toggle::{is_activated, toggle};
use crate::testing::{spawn_at, station, world_with};
use crate::toggle_clothing::ToggleClothingCheck;

const PROTOTYPES: &str = r#"
- type: entity
  id: MobStatusEffectDebuff
  abstract: true
  components:
  - type: StatusEffect
    whitelist:
      components:
      - MobState
- type: entity
  parent: MobStatusEffectDebuff
  id: StatusEffectStunned
  components:
  - type: StunnedStatusEffect
- type: entity
  parent: MobStatusEffectDebuff
  id: StatusEffectKnockdown
  components:
  - type: KnockdownStatusEffect
    crawl: true
    drop: false
- type: damageType
  id: Shock
  name: damage-type-shock
- type: entity
  id: ActionRecallKatana
  components:
  - type: Action
  - type: InstantAction
    event: !type:RecallKatanaEvent
- type: entity
  id: ActionNinjaEmp
  components:
  - type: Action
  - type: InstantAction
    event: !type:NinjaEmpEvent
- type: entity
  id: ActionCreateThrowingStar
  components:
  - type: Action
  - type: InstantAction
    event: !type:CreateItemEvent
- type: entity
  id: ActionToggleNinjaGloves
  components:
  - type: Action
  - type: InstantAction
    event: !type:ToggleActionEvent
- type: entity
  id: ActionEnergyKatanaDash
  components:
  - type: Action
  - type: WorldTargetAction
    event: !type:TeleportActionEvent
- type: entity
  id: SuitCell
  components:
  - type: Battery
    maxCharge: 1000
    startingCharge: 500
  - type: PowerCell
- type: entity
  id: NinjaSuitTest
  components:
  - type: ItemToggle
  - type: NinjaSuit
  - type: UseDelay
  - type: ItemCreator
    action: ActionCreateThrowingStar
    charge: 14.4
    spawnedPrototype: ThrowingStarTest
    noPowerPopup: ninja-no-power
  - type: PowerCellSlot
    cellSlotId: cell_slot
  - type: ItemSlots
    slots:
      cell_slot:
        startingItem: SuitCell
- type: entity
  id: NinjaGlovesTest
  components:
  - type: ItemToggle
  - type: NinjaGloves
    abilities:
    - components:
      - type: BatteryDrainer
      - type: StunProvider
        cooldown: 10
        noPowerPopup: ninja-no-power
        whitelist:
          components:
          - Stamina
- type: entity
  id: ThrowingStarTest
  components:
  - type: Item
- type: entity
  id: KatanaTest
  components:
  - type: Item
  - type: BindItemOnEquip
  - type: ActionGrant
    actions:
    - ActionEnergyKatanaDash
  - type: ItemActionGrant
- type: entity
  id: Person
  components:
  - type: MobState
  - type: ComplexInteraction
  - type: Damageable
  - type: Injurable
  - type: Stamina
  - type: Hands
    startingHands:
      hand_right:
        location: Right
- type: entity
  id: NinjaPerson
  parent: Person
  components:
  - type: SpaceNinja
- type: entity
  id: Smes
  components:
  - type: Battery
    maxCharge: 1000000
    startingCharge: 1000000
  - type: PowerNetworkBattery
    maxSupply: 150000
"#;

struct Scene {
    world: World,
    grid: Entity,
    ninja: Entity,
    suit: Entity,
}

fn equip(world: &mut World, wearer: Entity, item: Entity, flags: SlotFlags) {
    world.raise(
        item,
        &mut Equipped {
            wearer,
            item,
            slot: "slot".into(),
            slot_flags: flags,
        },
    );
}

/// Ниндзя в костюме (костюм — дочерняя сущность ниндзя).
fn scene() -> Scene {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let ninja = spawn_at(&mut world, "NinjaPerson", grid, 4, 4);
    let mind = crate::mind::create_mind(&mut world, None, Some("Ninja"));
    crate::mind::transfer_to(&mut world, mind, Some(ninja), false, false);
    let suit = world
        .spawn_attached("NinjaSuitTest", EntityCoordinates::new(ninja, Vec2::ZERO))
        .unwrap();
    equip(&mut world, ninja, suit, SlotFlags::HEAD);
    Scene {
        world,
        grid,
        ninja,
        suit,
    }
}

fn action(world: &mut World, source: Entity, performer: Entity, kind: &str) -> ActionEvent {
    let mut event = ActionEvent {
        kind: kind.into(),
        data: DataNode::null(),
        performer,
        action: source,
        target: None,
        coordinates: None,
        handled: false,
        toggle: false,
    };
    world.raise(source, &mut event);
    event
}

#[test]
fn suit_serves_only_the_ninja() {
    let Scene {
        mut world,
        grid,
        ninja,
        suit,
    } = scene();
    assert_eq!(world.get::<SpaceNinja>(ninja).unwrap().suit, Some(suit));
    assert!(ninja_battery(&world, ninja).is_some());
    let mut actions = GetItemActions {
        user: ninja,
        slot_flags: Some(SlotFlags::HEAD),
        actions: Vec::new(),
    };
    world.raise(suit, &mut actions);
    assert_eq!(actions.actions.len(), 3, "отзыв, импульс, звёзды");
    let stranger = spawn_at(&mut world, "Person", grid, 6, 6);
    let mut check = ToggleClothingCheck {
        user: stranger,
        cancelled: false,
    };
    world.raise(suit, &mut check);
    assert!(check.cancelled);
    // Чужой не включает костюм.
    assert!(!toggle(&mut world, suit, Some(stranger), false));
    // Снятие забывает костюм.
    world.raise(
        suit,
        &mut Unequipped {
            wearer: ninja,
            item: suit,
            slot: "slot".into(),
            slot_flags: SlotFlags::HEAD,
        },
    );
    assert!(world.get::<SpaceNinja>(ninja).unwrap().suit.is_none());
}

#[test]
fn stars_cost_charge_and_land_in_hand() {
    let Scene {
        mut world,
        ninja,
        suit,
        ..
    } = scene();
    let battery = ninja_battery(&world, ninja).unwrap();
    let event = action(
        &mut world,
        suit,
        ninja,
        super::components::CREATE_ITEM_EVENT,
    );
    assert!(event.handled);
    let star = world.active_item(ninja).expect("звезда в руке");
    assert_eq!(
        world
            .get::<astrocore_ecs::MetaData>(star)
            .unwrap()
            .prototype
            .as_deref(),
        Some("ThrowingStarTest")
    );
    assert!((crate::battery::charge(&world, battery) - (500.0 - 14.4)).abs() < 1e-3);
}

#[test]
fn gloves_grant_abilities_that_drain_and_stun() {
    let Scene {
        mut world,
        grid,
        ninja,
        ..
    } = scene();
    let gloves = world
        .spawn_attached("NinjaGlovesTest", EntityCoordinates::new(ninja, Vec2::ZERO))
        .unwrap();
    assert!(toggle(&mut world, gloves, Some(ninja), false));
    assert!(is_activated(&world, gloves));
    assert!(world.get::<BatteryDrainer>(ninja).is_some());
    let battery = ninja_battery(&world, ninja).unwrap();
    assert_eq!(
        world.get::<BatteryDrainer>(ninja).unwrap().battery_uid,
        Some(battery)
    );
    // Высасывание: 500 нужно, за раз до 150000·0,001.
    let smes = spawn_at(&mut world, "Smes", grid, 5, 4);
    assert!(abilities::try_drain_power(&mut world, ninja, smes));
    assert!((crate::battery::charge(&world, battery) - 650.0).abs() < 1e-2);
    // Оглушение рядом стоящего.
    let victim = spawn_at(&mut world, "Person", grid, 5, 5);
    let mut click = BeforeInteractHand {
        target: victim,
        handled: false,
    };
    world.raise(ninja, &mut click);
    assert!(click.handled);
    assert!(world.get::<crate::stun::Stunned>(victim).is_some());
    // Выключение убирает способности.
    assert!(toggle(&mut world, gloves, Some(ninja), false));
    assert!(world.get::<BatteryDrainer>(ninja).is_none());
    assert!(world.get::<StunProvider>(ninja).is_none());
}

#[test]
fn katana_binds_recalls_and_dashes() {
    let Scene {
        mut world,
        grid,
        ninja,
        suit,
    } = scene();
    let katana = spawn_at(&mut world, "KatanaTest", grid, 8, 4);
    equip(&mut world, ninja, katana, SlotFlags::GLOVES);
    assert_eq!(world.get::<SpaceNinja>(ninja).unwrap().katana, Some(katana));
    let mut grant = GetItemActions {
        user: ninja,
        slot_flags: None,
        actions: Vec::new(),
    };
    world.raise(katana, &mut grant);
    assert_eq!(grant.actions.len(), 1);
    // Отзыв: 4 м × 3,6.
    let battery = ninja_battery(&world, ninja).unwrap();
    let event = action(
        &mut world,
        suit,
        ninja,
        super::components::RECALL_KATANA_EVENT,
    );
    assert!(event.handled);
    assert_eq!(world.active_item(ninja), Some(katana));
    assert!((crate::battery::charge(&world, battery) - (500.0 - 14.4)).abs() < 1e-2);
    // Рывок в точку.
    let target = world.map_coordinates(ninja).unwrap();
    let to = MapCoordinates {
        position: target.position + Vec2::new(3.0, 0.0),
        ..target
    };
    assert!(crate::teleport_action::try_teleport(
        &mut world, ninja, to, true, true
    ));
    let now = world.map_coordinates(ninja).unwrap();
    assert!((now.position - to.position).length() < 1e-3);
}

#[test]
fn ninja_cannot_shoot() {
    let Scene {
        mut world, ninja, ..
    } = scene();
    let mut shot = ShotAttempted {
        user: ninja,
        used: ninja,
        cancelled: false,
    };
    world.raise(ninja, &mut shot);
    assert!(shot.cancelled);
}
