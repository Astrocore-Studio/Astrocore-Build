use astrocore_ecs::GameWorldExt;

use super::*;
use crate::inventory::EquipOptions;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: inventoryTemplate
  id: human
  slots:
  - name: eyes
    slotFlags: EYES
    uiWindowPos: 1,1
    strippingWindowPos: 1,1
    displayName: Eyes
- type: entity
  id: StatusEffectFlashed
  components:
  - type: StatusEffect
  - type: FlashedStatusEffect
- type: entity
  id: FlashSlowdownStatusEffect
  components:
  - type: StatusEffect
  - type: MovementModStatusEffect
- type: entity
  id: Sunglasses
  components:
  - type: Item
  - type: Clothing
    slots: [eyes]
  - type: FlashImmunity
- type: entity
  id: Viewer
  components:
  - type: MobState
  - type: StandingState
  - type: InputMover
  - type: MovementSpeedModifier
  - type: Inventory
    templateId: human
  - type: Physics
    bodyType: KinematicController
  - type: Fixtures
    fixtures:
      fix1:
        shape: !type:PhysShapeCircle
          radius: 0.35
        layer: [ MobLayer ]
        mask: [ MobMask ]
- type: entity
  id: TestFlash
  components:
  - type: Item
  - type: Flash
- type: entity
  id: TestChargedFlash
  components:
  - type: Item
  - type: Appearance
  - type: Flash
  - type: LimitedCharges
    maxCharges: 2
- type: entity
  id: TestFlashbang
  components:
  - type: FlashOnTrigger
    range: 7
"#;

fn flashed(world: &World, uid: Entity) -> bool {
    crate::status_effect::has_status_effect(world, uid, FLASHED_KEY)
}

#[test]
fn flash_blinds_viewers_but_not_through_sunglasses() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "Viewer", grid, 1, 1);
    let bare = spawn_at(&mut world, "Viewer", grid, 3, 1);
    let shaded = spawn_at(&mut world, "Viewer", grid, 3, 2);
    let glasses = spawn_at(&mut world, "Sunglasses", grid, 3, 2);
    let options = EquipOptions {
        silent: true,
        force: true,
        delay: false,
    };
    world.try_equip(shaded, shaded, glasses, "eyes", options);
    let flash_item = spawn_at(&mut world, "TestFlash", grid, 1, 1);
    world.run_tick();
    world.raise(
        flash_item,
        &mut UseInHand {
            user,
            used: flash_item,
            handled: false,
            apply_delay: false,
        },
    );
    assert!(flashed(&world, bare));
    assert!(!flashed(&world, shaded));
    assert!(world.get::<ActiveFlash>(flash_item).is_some());
    // Ослеплённый замедлен.
    let speed = world
        .get::<astrocore_movement::MovementSpeedModifier>(bare)
        .unwrap();
    assert!((speed.walk_speed_modifier - 0.5).abs() < 1e-6);
}

#[test]
fn flashbang_trigger_flashes_the_area() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let viewer = spawn_at(&mut world, "Viewer", grid, 4, 4);
    let bang = spawn_at(&mut world, "TestFlashbang", grid, 2, 4);
    world.run_tick();
    assert!(crate::trigger::trigger(&mut world, bang, None, None));
    assert!(flashed(&world, viewer));
}

#[test]
fn charged_flash_burns_out_on_the_last_charge() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "Viewer", grid, 1, 1);
    let flash_item = spawn_at(&mut world, "TestChargedFlash", grid, 1, 1);
    assert!(try_use_flash_item(&mut world, flash_item, Some(user)));
    assert!(!world.has_tag(flash_item, TRASH_TAG));
    assert!(try_use_flash_item(&mut world, flash_item, Some(user)));
    assert!(world.has_tag(flash_item, TRASH_TAG));
    assert_eq!(
        astrocore_net::AppearanceWorldExt::appearance(&world, flash_item, FLASH_VISUALS_BURNT),
        Some(&astrocore_net::AppearanceValue::Bool(true))
    );
    // Пустая не срабатывает.
    assert!(!try_use_flash_item(&mut world, flash_item, Some(user)));
}
