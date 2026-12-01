use astrocore_ecs::EventWorldExt;
use astrocore_map::ContainerWorldExt;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::implanter::{ImplanterToggleMode, draw, implant};
use super::*;
use crate::actions::{Action, ActionsWorldExt};
use crate::fixed_point::FixedPoint2;
use crate::item_slots::slot_item;
use crate::roles::TraitorRole;
use crate::store::components::{CurrencyInsertAttempt, GetStore};
use crate::store::{RemoteStore, Store};
use crate::testing::{spawn_at, station, world_with};
use crate::uplink::{AddUplinkResult, add_uplink};

const PROTOTYPES: &str = r#"
- type: damageType
  id: Piercing
  name: damage-type-piercing
- type: entity
  id: ActionActivateTest
  components:
  - type: Action
  - type: InstantAction
    event: !type:ActivateImplantEvent
- type: entity
  id: TestImplant
  components:
  - type: SubdermalImplant
    implantAction: ActionActivateTest
    implantComponents:
    - type: TraitorRole
- type: entity
  id: PermanentImplant
  components:
  - type: SubdermalImplant
    permanent: true
- type: entity
  id: Human
  components:
  - type: MindContainer
  - type: Damageable
  - type: Injurable
  - type: Hands
    startingHands:
      hand_right:
        location: Right
- type: entity
  id: AutoHuman
  components:
  - type: AutoImplant
    implants: [ TestImplant ]
- type: entity
  id: TestImplanter
  components:
  - type: Item
  - type: Implanter
    implant: TestImplant
    deimplantWhitelist: [ TestImplant ]
    deimplantFailureDamage:
      types:
        Piercing: 10
- type: currency
  id: Telecrystal
- type: listing
  id: UplinkUplinkImplanter
  cost:
    Telecrystal: 2
- type: entity
  id: UplinkImplant
  components:
  - type: SubdermalImplant
    permanent: true
  - type: RemoteStore
- type: entity
  id: StorePresetRemoteUplink
  components:
  - type: Store
    currencyWhitelist: [ Telecrystal ]
  - type: RingerAccessUplink
"#;

fn setup() -> (World, Entity, Entity) {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let body = spawn_at(&mut world, "Human", grid, 1, 1);
    (world, grid, body)
}

#[test]
fn implant_gives_components_and_action_until_removed() {
    let (mut world, _, body) = setup();
    let implant_entity = add_implant(&mut world, body, "TestImplant").unwrap();
    assert_eq!(implants_of(&world, body), vec![implant_entity]);
    assert!(world.get::<TraitorRole>(body).is_some());
    let action = world
        .get::<SubdermalImplant>(implant_entity)
        .unwrap()
        .action
        .unwrap();
    assert!(world.actions_of(body).contains(&action));
    assert_eq!(
        world.get::<Action>(action).unwrap().container,
        Some(implant_entity)
    );
    force_remove(&mut world, body, implant_entity);
    assert!(world.get::<TraitorRole>(body).is_none());
    assert!(!world.actions_of(body).contains(&action));
}

#[test]
fn permanent_implant_cannot_be_removed() {
    let (mut world, _, body) = setup();
    let implant_entity = add_implant(&mut world, body, "PermanentImplant").unwrap();
    assert!(!subdermal::can_remove(&mut world, implant_entity));
    assert!(world.remove_from_container(implant_entity, None).is_err());
    assert_eq!(implants_of(&world, body), vec![implant_entity]);
}

#[test]
fn auto_implant_on_spawn() {
    let (mut world, grid, _) = setup();
    let body = spawn_at(&mut world, "AutoHuman", grid, 2, 2);
    assert_eq!(implants_of(&world, body).len(), 1);
}

#[test]
fn implanter_implants_then_draws_back() {
    let (mut world, grid, body) = setup();
    let implanter = spawn_at(&mut world, "TestImplanter", grid, 1, 1);
    let inside = slot_item(&world, implanter, implanter::IMPLANTER_SLOT).unwrap();
    implant(&mut world, body, body, implanter);
    assert_eq!(implants_of(&world, body), vec![inside]);
    assert!(slot_item(&world, implanter, implanter::IMPLANTER_SLOT).is_none());
    let mode = world.get::<Implanter>(implanter).unwrap().current_mode;
    assert_eq!(mode, ImplanterToggleMode::Draw);
    draw(&mut world, implanter, body, body);
    assert!(implants_of(&world, body).is_empty());
    assert_eq!(
        slot_item(&world, implanter, implanter::IMPLANTER_SLOT),
        Some(inside)
    );
    let mode = world.get::<Implanter>(implanter).unwrap().current_mode;
    assert_eq!(mode, ImplanterToggleMode::Inject);
}

#[test]
fn implanter_refuses_duplicate_and_hurts_on_failed_draw() {
    let (mut world, grid, body) = setup();
    add_implant(&mut world, body, "TestImplant");
    let implanter = spawn_at(&mut world, "TestImplanter", grid, 1, 1);
    implant(&mut world, body, body, implanter);
    assert_eq!(implants_of(&world, body).len(), 1);
    assert!(slot_item(&world, implanter, implanter::IMPLANTER_SLOT).is_some());
    // Извлечь у того, у кого нет имплантов, — ранит.
    let other = spawn_at(&mut world, "Human", grid, 3, 3);
    world.get_mut::<Implanter>(implanter).unwrap().current_mode = ImplanterToggleMode::Draw;
    draw(&mut world, implanter, other, other);
    let total = world
        .get::<crate::damage::Damageable>(other)
        .unwrap()
        .damage
        .total();
    assert!(total > FixedPoint2::ZERO, "{total}");
}

#[test]
fn uplink_falls_back_to_implant_and_relays_store() {
    let (mut world, grid, body) = setup();
    let mind = crate::mind::create_mind(&mut world, None, Some("Agent"));
    crate::mind::transfer_to(&mut world, mind, Some(body), false, false);
    let (result, code) = add_uplink(&mut world, body, FixedPoint2::new(20), None, false, false);
    assert_eq!(result, AddUplinkResult::Implant);
    assert!(code.is_none());
    let implant_entity = implants_of(&world, body)[0];
    let store = world
        .get::<RemoteStore>(implant_entity)
        .unwrap()
        .store
        .unwrap();
    let comp = world.get::<Store>(store).unwrap();
    assert_eq!(comp.account_owner, Some(mind));
    assert_eq!(comp.balance["Telecrystal"], FixedPoint2::new(18));
    // Магазин носителя находится через имплант.
    assert_eq!(crate::store::get_store(&mut world, body), Some(store));
    let mut get = GetStore::default();
    world.raise(body, &mut get);
    assert_eq!(get.store, Some(store));
    // Вложить в имплант может только сам носитель.
    let other = spawn_at(&mut world, "Human", grid, 2, 1);
    let mut attempt = CurrencyInsertAttempt {
        user: other,
        target: body,
        used: other,
        store,
        target_override: None,
        cancelled: false,
    };
    world.raise(body, &mut attempt);
    assert!(attempt.cancelled);
    attempt.user = body;
    attempt.cancelled = false;
    world.raise(body, &mut attempt);
    assert!(!attempt.cancelled);
    assert_eq!(attempt.target_override, Some(implant_entity));
}
