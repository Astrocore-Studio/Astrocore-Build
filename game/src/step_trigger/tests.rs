use astrocore_ecs::GameWorldExt;
use astrocore_movement::{InputMover, MoveButtons};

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
  id: Booted
  parent: Walker
  components:
  - type: ProtectedFromStepTriggers
- type: entity
  id: Plate
  components:
  - type: Transform
    anchored: true
  - type: Physics
    bodyType: Static
  - type: Fixtures
    fixtures:
      plate:
        shape: !type:PhysShapeAabb
          bounds: "-0.4,-0.4,0.4,0.4"
        hard: false
        layer: [ SlipLayer ]
  - type: StepTrigger
    stepOn: true
    requiredTriggeredSpeed: 1
- type: entity
  id: Mine
  parent: Plate
  components:
  - type: PreventableStepTrigger
"#;

#[derive(bevy_ecs::resource::Resource, Default)]
struct Log(Vec<&'static str>);

fn scene(walker: &str, plate: &str) -> (World, Entity) {
    let mut world = world_with(PROTOTYPES);
    world.init_resource::<Log>();
    world.subscribe::<StepTrigger, StepTriggerAttempt>(|_, _, event| event.continues = true);
    world.subscribe::<StepTrigger, StepTriggeredOn>(|world, _, _| {
        world.resource_mut::<Log>().0.push("on");
    });
    world.subscribe::<StepTrigger, StepTriggeredOff>(|world, _, _| {
        world.resource_mut::<Log>().0.push("off");
    });
    let grid = station(&mut world);
    let mob = spawn_at(&mut world, walker, grid, 2, 5);
    spawn_at(&mut world, plate, grid, 5, 5);
    (world, mob)
}

fn walk(world: &mut World, mob: Entity, ticks: u32) {
    for _ in 0..ticks {
        world.get_mut::<InputMover>(mob).unwrap().held = MoveButtons::RIGHT;
        world.run_tick();
    }
}

#[test]
fn stepping_on_and_off_fires_once_each() {
    let (mut world, mob) = scene("Walker", "Plate");
    walk(&mut world, mob, 40);
    assert_eq!(world.resource::<Log>().0, ["on", "off"]);
}

#[test]
fn protected_feet_ignore_preventable_triggers() {
    let (mut world, mob) = scene("Booted", "Mine");
    walk(&mut world, mob, 40);
    assert!(world.resource::<Log>().0.is_empty());
    // Обычный датчик защищённого всё равно ловит.
    let (mut world, mob) = scene("Booted", "Plate");
    walk(&mut world, mob, 40);
    assert_eq!(world.resource::<Log>().0, ["on", "off"]);
}

#[test]
fn overlap_is_the_larger_share_of_either_box() {
    let small = Box2::centered(astrocore_math::Vec2::ZERO, astrocore_math::Vec2::splat(1.0));
    let big = Box2::centered(astrocore_math::Vec2::ZERO, astrocore_math::Vec2::splat(4.0));
    let shared = intersection_area(&small, &big);
    assert!((shared - 1.0).abs() < 1e-6);
    assert!((shared / area(&small) - 1.0).abs() < 1e-6);
    let apart = Box2::centered(astrocore_math::Vec2::splat(10.0), astrocore_math::Vec2::ONE);
    assert_eq!(intersection_area(&small, &apart), 0.0);
}
