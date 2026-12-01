use astrocore_data::DataNode;
use astrocore_ecs::{EventWorldExt, LifecycleWorldExt, MetaData};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::rule::carp_rifts_progress;
use super::*;
use crate::actions::ActionEvent;
use crate::mobs::{MobState, MobStateChanged};
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: entity
  id: ActionSpawnRift
  components:
  - type: Action
  - type: InstantAction
    event: !type:DragonSpawnRiftActionEvent
- type: entity
  id: TestDragon
  components:
  - type: MobState
  - type: Dragon
    riftMaxAccumulator: 10
    weakenedDuration: 5
    smokePrototype: TestSmoke
    riftPrototype: TestRift
- type: entity
  id: TestSmoke
- type: entity
  id: TestCarp
- type: entity
  id: TestRift
  components:
  - type: Damageable
  - type: NavMapBeacon
    enabled: false
  - type: DragonRift
    maxAccumualator: 10
    spawnCooldown: 3
    spawn: !type:AllSelector
      children:
      - id: TestCarp
"#;

fn setup() -> (World, Entity, Entity) {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let dragon = spawn_at(&mut world, "TestDragon", grid, 8, 8);
    (world, grid, dragon)
}

fn summon(world: &mut World, dragon: Entity) {
    let mut event = ActionEvent {
        kind: SPAWN_RIFT_EVENT.into(),
        data: DataNode::null(),
        performer: dragon,
        action: dragon,
        target: None,
        coordinates: None,
        handled: false,
        toggle: false,
    };
    world.raise(dragon, &mut event);
}

fn rifts(world: &World, dragon: Entity) -> Vec<Entity> {
    world.get::<Dragon>(dragon).unwrap().rifts.clone()
}

fn count(world: &mut World, prototype: &str) -> usize {
    world
        .query::<&MetaData>()
        .iter(world)
        .filter(|m| m.prototype.as_deref() == Some(prototype))
        .count()
}

#[test]
fn dragon_gets_action_and_summons_one_rift_at_a_time() {
    let (mut world, grid, dragon) = setup();
    let action = world
        .get::<Dragon>(dragon)
        .unwrap()
        .spawn_rift_action_entity;
    assert!(action.is_some());
    summon(&mut world, dragon);
    let list = rifts(&world, dragon);
    assert_eq!(list.len(), 1);
    assert_eq!(
        world.get::<DragonRift>(list[0]).unwrap().dragon,
        Some(dragon)
    );
    // Пока разлом заряжается — второго нет.
    summon(&mut world, dragon);
    assert_eq!(rifts(&world, dragon).len(), 1);
    // У края грида рядом космос — нельзя.
    let edge = spawn_at(&mut world, "TestDragon", grid, 0, 0);
    summon(&mut world, edge);
    assert!(rifts(&world, edge).is_empty());
}

#[test]
fn rift_charges_announces_spawns_carps_and_counts_objective() {
    let (mut world, _, dragon) = setup();
    let mind = crate::mind::create_mind(&mut world, None, Some("Dragon"));
    crate::mind::transfer_to(&mut world, mind, Some(dragon), false, false);
    let objective = world.spawn(CarpRiftsCondition::default()).id();
    world
        .get_mut::<crate::mind::Mind>(mind)
        .unwrap()
        .objectives
        .push(objective);
    summon(&mut world, dragon);
    let rift = rifts(&world, dragon)[0];
    // Первый тик: карпы сразу (накопитель выпуска стартует с 30 > 3).
    rift::update(&mut world);
    assert_eq!(count(&mut world, "TestCarp"), 1);
    world.get_mut::<DragonRift>(rift).unwrap().accumulator = 6.0;
    rift::update(&mut world);
    assert_eq!(
        world.get::<DragonRift>(rift).unwrap().state,
        DragonRiftState::AlmostFinished
    );
    assert!(
        world
            .get::<crate::nav_map::NavMapBeacon>(rift)
            .unwrap()
            .enabled
    );
    world.get_mut::<DragonRift>(rift).unwrap().accumulator = 10.0;
    rift::update(&mut world);
    assert_eq!(
        world.get::<DragonRift>(rift).unwrap().state,
        DragonRiftState::Finished
    );
    assert!(world.get::<crate::damage::Damageable>(rift).is_none());
    assert_eq!(
        world
            .get::<CarpRiftsCondition>(objective)
            .unwrap()
            .rifts_charged,
        1
    );
    // Сброс цели при удалении разломов с ролью.
    delete_rifts(&mut world, dragon, true);
    assert_eq!(
        world
            .get::<CarpRiftsCondition>(objective)
            .unwrap()
            .rifts_charged,
        0
    );
}

#[test]
fn losing_a_rift_weakens_the_dragon() {
    let (mut world, _, dragon) = setup();
    summon(&mut world, dragon);
    let rift = rifts(&world, dragon)[0];
    world.delete_entity(rift);
    assert!(world.get::<Dragon>(dragon).unwrap().weakened());
    let mut speed = crate::movement_speed::RefreshMovementSpeedModifiers {
        walk: 1.0,
        sprint: 1.0,
    };
    world.raise(dragon, &mut speed);
    assert_eq!((speed.walk, speed.sprint), (0.5, 0.5));
    // Ослабленный разлом не призывает.
    world.get_mut::<Dragon>(dragon).unwrap().rifts.clear();
    summon(&mut world, dragon);
    assert!(rifts(&world, dragon).is_empty());
}

#[test]
fn death_removes_rifts_and_idleness_gibs_the_dragon() {
    let (mut world, grid, dragon) = setup();
    summon(&mut world, dragon);
    let rift = rifts(&world, dragon)[0];
    let mut event = MobStateChanged {
        target: dragon,
        old_state: MobState::Alive,
        new_state: MobState::Dead,
        origin: None,
    };
    world.raise(dragon, &mut event);
    world.flush_deletions();
    assert!(world.get_entity(rift).is_err());
    assert!(rifts(&world, dragon).is_empty());
    // Живой дракон без разломов взрывается по таймеру.
    let idle = spawn_at(&mut world, "TestDragon", grid, 4, 8);
    world.get_mut::<Dragon>(idle).unwrap().rift_accumulator = 10.0;
    system::update(&mut world);
    world.flush_deletions();
    assert!(world.get_entity(idle).is_err());
    assert_eq!(count(&mut world, "TestSmoke"), 1);
}

#[test]
fn carp_rifts_progress_is_share_of_target() {
    assert_eq!(carp_rifts_progress(0, 0), 1.0);
    assert_eq!(carp_rifts_progress(1, 3), 1.0 / 3.0);
    assert_eq!(carp_rifts_progress(4, 3), 1.0);
}
