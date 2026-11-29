use astrocore_ecs::GameWorldExt;

use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: localizedDataset
  id: TestAds
  values:
    prefix: test-ad-
    count: 3
- type: localizedDataset
  id: TestGoodbyes
  values:
    prefix: test-goodbye-
    count: 2
- type: entity
  id: Chips
  components:
  - type: Item
- type: vendingMachineInventory
  id: TestInventory
  categories:
  - name: snacks
    icon: { entity: Chips }
    startingInventory:
      Chips: 3
- type: entity
  id: AdVend
  components:
  - type: ApcPowerReceiver
    needsPower: false
  - type: Speech
  - type: Vocalizer
    minVocalizeInterval: 10
    maxVocalizeInterval: 20
  - type: VocalizerRequiresPower
  - type: DatasetVocalizer
    dataset: TestAds
  - type: SpeakOnUIClosed
    pack: TestGoodbyes
  - type: ActivatableUI
    key: enum.VendingMachineUiKey.Key
  - type: VendingMachine
    pack: TestInventory
  - type: VendingMachineEject
- type: entity
  id: UnpoweredVend
  parent: AdVend
  components:
  - type: ApcPowerReceiver
    needsPower: true
"#;

fn try_message(world: &mut World, entity: Entity) -> TryVocalize {
    let mut event = TryVocalize::default();
    world.raise(entity, &mut event);
    event
}

#[test]
fn ads_come_from_the_dataset_unless_unpowered_or_broken() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let vend = spawn_at(&mut world, "AdVend", grid, 1, 1);
    let next = world.get::<Vocalizer>(vend).unwrap().next_vocalize_interval;
    assert!((10.0..=20.0).contains(&next));
    let event = try_message(&mut world, vend);
    assert!(event.handled && !event.cancelled);
    assert!(event.message.unwrap().starts_with("test-ad-"));

    let dark = spawn_at(&mut world, "UnpoweredVend", grid, 2, 2);
    assert!(try_message(&mut world, dark).cancelled);

    world.raise(vend, &mut crate::destructible::Broken);
    assert!(try_message(&mut world, vend).cancelled);
}

#[test]
fn vocalizer_schedules_the_next_line_after_speaking() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let vend = spawn_at(&mut world, "AdVend", grid, 1, 1);
    world
        .get_mut::<Vocalizer>(vend)
        .unwrap()
        .next_vocalize_interval = 0.0;
    world.run_tick();
    let now = world.resource::<GameTime>().cur_time().as_secs_f64();
    let next = world.get::<Vocalizer>(vend).unwrap().next_vocalize_interval;
    // Отстало от текущего времени — отсчёт от него.
    assert!(next >= now + 10.0 && next <= now + 20.0);
}

#[test]
fn goodbye_needs_a_vend_and_clears_the_flag() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "AdVend", grid, 3, 3);
    let vend = spawn_at(&mut world, "AdVend", grid, 1, 1);
    let close = |world: &mut World| {
        let mut event = BoundUiClosed {
            entity: vend,
            key: crate::vending::UI_KEY.into(),
            actor: user,
        };
        world.raise(vend, &mut event);
    };
    close(&mut world);
    assert!(!world.get::<SpeakOnUiClosed>(vend).unwrap().flag);
    crate::vending::authorized_vend(
        &mut world,
        vend,
        user,
        crate::vending::InventoryType::Regular,
        "Chips",
    );
    assert!(world.get::<SpeakOnUiClosed>(vend).unwrap().flag);
    close(&mut world);
    assert!(!world.get::<SpeakOnUiClosed>(vend).unwrap().flag);
}

#[test]
fn speech_wire_mutes_the_machine() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let vend = spawn_at(&mut world, "AdVend", grid, 1, 1);
    assert!(crate::chat::can_speak(&mut world, vend));
    world.get_mut::<crate::chat::Speech>(vend).unwrap().enabled = false;
    assert!(!crate::chat::can_speak(&mut world, vend));
}
