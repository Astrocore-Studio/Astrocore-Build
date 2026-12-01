use astrocore_ecs::{EventWorldExt, GameTime};
use astrocore_map::TransformWorldExt;
use astrocore_math::Vec2;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::*;
use crate::examine::{ExamineAttempt, can_examine};
use crate::mobs::{MobState, MobStateChanged};
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: entity
  id: Ninja
  components:
  - type: Examiner
  - type: Stealth
    minVisibility: -1
    lastVisibility: 1
    enabledOnDeath: false
  - type: StealthOnMove
- type: entity
  id: Watcher
  components:
  - type: Examiner
"#;

fn advance(world: &mut World, seconds: f32) {
    let rate = f32::from(world.resource::<GameTime>().tick_rate);
    world.resource_mut::<GameTime>().tick.0 += (rate * seconds).round() as u32;
}

fn setup() -> (World, Entity, Entity) {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let ninja = spawn_at(&mut world, "Ninja", grid, 4, 4);
    let watcher = spawn_at(&mut world, "Watcher", grid, 5, 4);
    (world, ninja, watcher)
}

#[test]
fn standing_still_fades_and_moving_reveals() {
    let (mut world, ninja, _) = setup();
    assert!((get_visibility(&mut world, ninja) - 1.0).abs() < 1e-4);
    advance(&mut world, 2.0);
    assert!((get_visibility(&mut world, ninja) - 0.7).abs() < 1e-3);
    // Шаг на 1 — плюс 0,2.
    let position = world.coordinates(ninja).unwrap().position;
    world
        .set_local_position(ninja, position + Vec2::new(1.0, 0.0))
        .unwrap();
    assert!((get_visibility(&mut world, ninja) - 0.9).abs() < 1e-3);
    // Нижняя граница.
    advance(&mut world, 100.0);
    assert_eq!(get_visibility(&mut world, ninja), -1.0);
}

#[test]
fn hidden_cannot_be_examined_except_by_itself() {
    let (mut world, ninja, watcher) = setup();
    assert!(can_examine(&mut world, watcher, ninja));
    set_visibility(&mut world, ninja, 0.2);
    assert!(!can_examine(&mut world, watcher, ninja));
    let mut attempt = ExamineAttempt {
        examiner: ninja,
        cancelled: false,
    };
    world.raise(ninja, &mut attempt);
    assert!(!attempt.cancelled);
    // Выключенная невидимость — видно.
    set_enabled(&mut world, ninja, false);
    assert_eq!(get_visibility(&mut world, ninja), 1.0);
    assert!(can_examine(&mut world, watcher, ninja));
}

#[test]
fn death_follows_enabled_on_death() {
    let (mut world, ninja, _) = setup();
    let mut event = MobStateChanged {
        target: ninja,
        old_state: MobState::Alive,
        new_state: MobState::Dead,
        origin: None,
    };
    world.raise(ninja, &mut event);
    assert!(!world.get::<Stealth>(ninja).unwrap().enabled);
    event.new_state = MobState::Alive;
    world.raise(ninja, &mut event);
    assert!(world.get::<Stealth>(ninja).unwrap().enabled);
}
