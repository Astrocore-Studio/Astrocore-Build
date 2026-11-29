use astrocore_ecs::GameWorldExt;
use astrocore_movement::{InputMover, MoveButtons, MovementSpeedModifier};

use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: entity
  id: Walker
  components:
  - type: InputMover
  - type: MovementSpeedModifier
  - type: Physics
    bodyType: KinematicController
  - type: Fixtures
    fixtures:
      fix1:
        shape: !type:PhysShapeCircle
          radius: 0.35
        density: 185
        mask: [ MobMask ]
        layer: [ MobLayer ]
- type: entity
  id: Glue
  components:
  - type: Transform
    anchored: true
  - type: Physics
    bodyType: Static
  - type: Fixtures
    fixtures:
      slow:
        shape: !type:PhysShapeAabb
          bounds: "-0.5,-0.5,0.5,0.5"
        hard: false
        layer: [ SlipLayer ]
  - type: SpeedModifierContacts
    walkSpeedModifier: 0.5
    sprintSpeedModifier: 0.5
"#;

fn walk_modifier(world: &World, mob: Entity) -> f32 {
    world
        .get::<MovementSpeedModifier>(mob)
        .unwrap()
        .walk_speed_modifier
}

#[test]
fn walking_into_glue_slows_until_leaving() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let mob = spawn_at(&mut world, "Walker", grid, 2, 5);
    let glue = spawn_at(&mut world, "Glue", grid, 4, 5);
    let mut slowest: f32 = 1.0;
    for _ in 0..120 {
        world.get_mut::<InputMover>(mob).unwrap().held = MoveButtons::RIGHT;
        world.run_tick();
        slowest = slowest.min(walk_modifier(&world, mob));
    }
    assert!((slowest - 0.5).abs() < 1e-6);
    // Ушёл с клея — скорость обычная, отметка снята.
    assert_eq!(walk_modifier(&world, mob), 1.0);
    assert!(world.get::<SpeedModifiedByContact>(mob).is_none());
    // Смена множителей пересчитывает касающихся.
    change_speed_modifiers(&mut world, glue, 0.8, 0.8);
    assert_eq!(
        world
            .get::<SpeedModifierContacts>(glue)
            .unwrap()
            .walk_speed_modifier,
        0.8
    );
}
