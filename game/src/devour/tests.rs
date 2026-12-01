use astrocore_data::DataNode;
use astrocore_ecs::{EventWorldExt, LifecycleWorldExt};
use astrocore_map::ContainerWorldExt;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::*;
use crate::mobs::MobStateWorldExt;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: entity
  id: ActionDevour
  components:
  - type: Action
  - type: EntityTargetAction
    event: !type:DevourActionEvent
- type: entity
  id: TestDevourer
  components:
  - type: Devourer
    stomachStorageWhitelist:
      components:
      - MobState
    whitelist:
      components:
      - MobState
      - Door
- type: entity
  id: TestMob
  components:
  - type: MobState
- type: entity
  id: TestDoor
  components:
  - type: Door
"#;

fn act(world: &mut World, devourer: Entity, target: Entity) -> bool {
    let mut event = ActionEvent {
        kind: DEVOUR_EVENT.into(),
        data: DataNode::null(),
        performer: devourer,
        action: devourer,
        target: Some(target),
        coordinates: None,
        handled: false,
        toggle: false,
    };
    world.raise(devourer, &mut event);
    event.handled
}

fn finish(world: &mut World, devourer: Entity, target: Entity) {
    let mut done = DoAfterDone {
        event: DevourDoAfter,
        user: devourer,
        target: Some(target),
        used: Some(devourer),
        cancelled: false,
        handled: false,
        repeat: false,
        delay: 3.0,
    };
    world.raise(devourer, &mut done);
}

#[test]
fn devourer_swallows_dead_mobs_and_chews_structures() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let devourer = spawn_at(&mut world, "TestDevourer", grid, 2, 2);
    assert!(
        world
            .get::<Devourer>(devourer)
            .unwrap()
            .devour_action_entity
            .is_some()
    );
    let mob = spawn_at(&mut world, "TestMob", grid, 3, 2);
    // Живого — нельзя, но действие обработано.
    assert!(act(&mut world, devourer, mob));
    assert!(
        world
            .get::<crate::do_after::ActiveDoAfter>(devourer)
            .is_none()
    );
    world.change_mob_state(mob, crate::mobs::MobState::Dead, None);
    assert!(act(&mut world, devourer, mob));
    finish(&mut world, devourer, mob);
    assert_eq!(
        world
            .container(devourer, STOMACH_CONTAINER)
            .unwrap()
            .entities(),
        &[mob]
    );
    // Дверь разгрызается и исчезает.
    let door = spawn_at(&mut world, "TestDoor", grid, 2, 3);
    assert!(act(&mut world, devourer, door));
    finish(&mut world, devourer, door);
    world.flush_deletions();
    assert!(world.get_entity(door).is_err());
    // Не из белого списка — не трогает.
    let other = spawn_at(&mut world, "TestDoor", grid, 4, 4);
    world.entity_mut(other).remove::<crate::doors::Door>();
    assert!(!act(&mut world, devourer, other));
    // Разрыв вываливает желудок.
    world.raise(devourer, &mut GibbedBeforeDeletion::default());
    assert!(
        world
            .container(devourer, STOMACH_CONTAINER)
            .unwrap()
            .entities()
            .is_empty()
    );
}
