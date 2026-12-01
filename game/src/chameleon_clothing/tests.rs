use astrocore_ecs::EventWorldExt;
use astrocore_loc::EntityNameWorldExt;
use astrocore_ui::BoundUiMessage;
use bevy_ecs::entity::Entity;

use super::variants::valid_targets;
use super::*;
use crate::inventory::SlotFlags;
use crate::item::Item;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: entity
  abstract: true
  id: ClothingHeadBase
  components:
  - type: Item
  - type: Clothing
    slots: [ HEAD ]
  - type: Tag
    tags: [ WhitelistChameleon ]
- type: entity
  parent: ClothingHeadBase
  id: ClothingHeadHatBeret
  name: beret
  description: A beret.
  components:
  - type: Item
    sprite: Clothing/Head/Hats/beret.rsi
- type: entity
  parent: ClothingHeadBase
  id: ClothingHeadHatFedora
  name: fedora
  components:
  - type: Item
    sprite: Clothing/Head/Hats/fedora.rsi
- type: entity
  parent: ClothingHeadBase
  id: ClothingHeadHatSecret
  categories: [ HideSpawnMenu ]
- type: entity
  id: ClothingHeadHatNoTag
  name: plain hat
  components:
  - type: Item
  - type: Clothing
    slots: [ HEAD ]
- type: entity
  id: ClothingHeadChameleon
  components:
  - type: Item
  - type: Clothing
    slots: [ HEAD ]
  - type: ChameleonClothing
    slot: [ HEAD ]
    default: ClothingHeadHatBeret
"#;

fn select(world: &mut World, uid: Entity, id: &str) {
    let mut message = BoundUiMessage {
        entity: uid,
        key: CHAMELEON_UI_KEY.to_owned(),
        actor: uid,
        message: ChameleonPrototypeSelected {
            selected_id: id.to_owned(),
        },
    };
    world.raise(uid, &mut message);
}

#[test]
fn valid_targets_need_whitelist_tag_and_slot() {
    let world = world_with(PROTOTYPES);
    assert_eq!(
        valid_targets(&world, SlotFlags::HEAD, None),
        vec![
            "ClothingHeadHatBeret".to_owned(),
            "ClothingHeadHatFedora".to_owned()
        ]
    );
    assert!(valid_targets(&world, SlotFlags::GLOVES, None).is_empty());
}

#[test]
fn chameleon_copies_name_and_visuals_of_selected_prototype() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let hat = spawn_at(&mut world, "ClothingHeadChameleon", grid, 1, 1);
    assert_eq!(world.entity_name(hat), "beret");
    assert_eq!(
        world.get::<Item>(hat).unwrap().sprite.as_deref(),
        Some("Clothing/Head/Hats/beret.rsi")
    );
    select(&mut world, hat, "ClothingHeadHatFedora");
    assert_eq!(world.entity_name(hat), "fedora");
    // Не из белого списка — не выбирается; без проверки — можно (одежда из плоти).
    select(&mut world, hat, "ClothingHeadHatNoTag");
    assert_eq!(world.entity_name(hat), "fedora");
    set_selected_prototype(&mut world, hat, Some("ClothingHeadHatNoTag"), false, false);
    assert_eq!(world.entity_name(hat), "plain hat");
}

#[test]
fn emp_switches_to_random_valid_disguise() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let hat = spawn_at(&mut world, "ClothingHeadChameleon", grid, 1, 1);
    let mut pulse = crate::emp::EmpPulse {
        energy_consumption: 0.0,
        affected: false,
        disabled: false,
        duration: std::time::Duration::from_secs(10),
        user: None,
    };
    world.raise(hat, &mut pulse);
    assert!(pulse.affected && pulse.disabled);
    let chosen = world.get::<ChameleonClothing>(hat).unwrap().default.clone();
    assert!(matches!(
        chosen.as_deref(),
        Some("ClothingHeadHatBeret" | "ClothingHeadHatFedora")
    ));
    assert!(world.get::<ChameleonClothing>(hat).unwrap().next_emp_change > 0.0);
}
