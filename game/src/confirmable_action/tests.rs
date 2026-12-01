use astrocore_ecs::{DEFAULT_TICK_RATE, GameWorldExt};
use astrocore_net::NetEntity;

use super::*;
use crate::actions::{ActionsWorldExt, RequestPerformAction};
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: entity
  id: Human
  components:
  - type: ComplexInteraction
- type: entity
  id: ActionRegen
  components:
  - type: Action
  - type: InstantAction
    event: !type:RegenActionEvent
  - type: ConfirmableAction
    popup: suicide-regen-action-popup
"#;

fn request(world: &World, action: Entity) -> RequestPerformAction {
    RequestPerformAction {
        action: *world.get::<NetEntity>(action).unwrap(),
        entity_target: None,
        coordinates_target: None,
    }
}

fn ticks(world: &mut World, seconds: f64) {
    let count = (seconds * f64::from(DEFAULT_TICK_RATE)).ceil() as usize + 1;
    for _ in 0..count {
        world.run_tick();
    }
}

#[test]
fn first_press_primes_second_after_delay_confirms() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let human = spawn_at(&mut world, "Human", grid, 2, 2);
    let action = world.add_action(human, "ActionRegen", None).unwrap();
    world.run_tick();
    // Первое нажатие только взводит.
    assert!(!world.try_perform_action(human, &request(&world, action)));
    assert!(
        world
            .get::<ConfirmableAction>(action)
            .unwrap()
            .next_confirm
            .is_some()
    );
    // Слишком рано — снова отказ, взвод сохраняется.
    assert!(!world.try_perform_action(human, &request(&world, action)));
    ticks(&mut world, 1.0);
    assert!(world.try_perform_action(human, &request(&world, action)));
    assert!(
        world
            .get::<ConfirmableAction>(action)
            .unwrap()
            .next_confirm
            .is_none()
    );
    // Взвод сбрасывается сам через 1 + 5 с.
    assert!(!world.try_perform_action(human, &request(&world, action)));
    ticks(&mut world, 6.0);
    assert!(
        world
            .get::<ConfirmableAction>(action)
            .unwrap()
            .next_confirm
            .is_none()
    );
}
