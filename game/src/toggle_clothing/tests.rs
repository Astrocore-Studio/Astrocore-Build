use astrocore_data::DataNode;
use astrocore_ecs::EventWorldExt;
use astrocore_map::{EntityCoordinates, SpawnWorldExt};
use astrocore_math::Vec2;

use super::*;
use crate::inventory::SlotFlags;
use crate::item_toggle::is_activated;
use crate::stealth::Stealth;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: entity
  id: ActionTogglePhaseCloak
  components:
  - type: Action
  - type: InstantAction
    event: !type:ToggleActionEvent
- type: entity
  id: Wearer
  components:
  - type: ComplexInteraction
- type: entity
  id: CloakSuit
  components:
  - type: ItemToggle
  - type: ToggleClothing
    action: ActionTogglePhaseCloak
    disableOnUnequip: true
  - type: ComponentToggler
    parent: true
    components:
    - type: Stealth
      minVisibility: 0.1
      lastVisibility: 0.1
"#;

#[test]
fn cloak_toggles_stealth_on_the_wearer() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let wearer = spawn_at(&mut world, "Wearer", grid, 3, 3);
    let suit = world
        .spawn_attached("CloakSuit", EntityCoordinates::new(wearer, Vec2::ZERO))
        .unwrap();
    let action = world.get::<ToggleClothing>(suit).unwrap().action_entity;
    assert!(action.is_some());
    // Действие — только надетой вещи.
    let mut in_hands = GetItemActions {
        user: wearer,
        slot_flags: None,
        actions: Vec::new(),
    };
    world.raise(suit, &mut in_hands);
    assert!(in_hands.actions.is_empty());
    let mut worn = GetItemActions {
        user: wearer,
        slot_flags: Some(SlotFlags::HEAD),
        actions: Vec::new(),
    };
    world.raise(suit, &mut worn);
    assert_eq!(worn.actions, vec![action.unwrap()]);
    // Действие включает — носящий невидим.
    let mut event = ActionEvent {
        kind: "ToggleActionEvent".into(),
        data: DataNode::null(),
        performer: wearer,
        action: action.unwrap(),
        target: None,
        coordinates: None,
        handled: false,
        toggle: false,
    };
    world.raise(suit, &mut event);
    assert!(event.handled);
    assert!(is_activated(&world, suit));
    assert_eq!(world.get::<Stealth>(wearer).unwrap().min_visibility, 0.1);
    // Снятие выключает и убирает невидимость.
    world.raise(
        suit,
        &mut Unequipped {
            wearer,
            item: suit,
            slot: "head".into(),
            slot_flags: SlotFlags::HEAD,
        },
    );
    assert!(!is_activated(&world, suit));
    assert!(world.get::<Stealth>(wearer).is_none());
}
