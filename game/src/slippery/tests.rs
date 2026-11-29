use astrocore_ecs::GameWorldExt;
use astrocore_movement::{InputMover, MoveButtons, MovementSpeedModifier};

use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: entity
  id: StatusEffectFriction
  components:
  - type: StatusEffect
    whitelist:
      components:
      - MobState
  - type: FrictionStatusEffect
- type: entity
  id: Walker
  parent: Mob
  components:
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
  id: SureFooted
  parent: Walker
  components:
  - type: NoSlip
- type: entity
  id: Peel
  components:
  - type: Transform
    anchored: true
  - type: Physics
    bodyType: Static
  - type: Fixtures
    fixtures:
      slips:
        shape: !type:PhysShapeAabb
          bounds: "-0.4,-0.3,0.4,0.3"
        hard: false
        layer: [ SlipLayer ]
  - type: StepTrigger
    intersectRatio: 0.2
  - type: Slippery
    affectsSliding: true
    slipData:
      slipFriction: 0.3
"#;

fn scene(walker: &str) -> (World, Entity, Entity) {
    let mut world = world_with(&format!("{}{PROTOTYPES}", crate::stun::tests::PROTOTYPES));
    let grid = station(&mut world);
    let mob = spawn_at(&mut world, walker, grid, 2, 5);
    let peel = spawn_at(&mut world, "Peel", grid, 5, 5);
    (world, mob, peel)
}

fn walk(world: &mut World, mob: Entity, buttons: MoveButtons, ticks: u32) {
    for _ in 0..ticks {
        world.get_mut::<InputMover>(mob).unwrap().held = buttons;
        world.run_tick();
    }
}

#[test]
fn running_over_a_peel_knocks_down() {
    let (mut world, mob, _) = scene("Walker");
    walk(&mut world, mob, MoveButtons::RIGHT, 30);
    assert!(world.get::<KnockedDown>(mob).is_some());
    // Скольжение снизило трение на время.
    assert!(crate::status_effect::has_status_effect(
        &world,
        mob,
        crate::movement_mod::STATUS_EFFECT_FRICTION
    ));
    assert!(
        world
            .get::<MovementSpeedModifier>(mob)
            .unwrap()
            .friction_modifier
            < 1.0
    );
}

#[test]
fn walking_slowly_or_no_slip_shoes_do_not_slip() {
    let (mut world, mob, _) = scene("Walker");
    walk(
        &mut world,
        mob,
        MoveButtons::RIGHT.union(MoveButtons::WALK),
        60,
    );
    assert!(world.get::<KnockedDown>(mob).is_none());
    let (mut world, mob, _) = scene("SureFooted");
    walk(&mut world, mob, MoveButtons::RIGHT, 30);
    assert!(world.get::<KnockedDown>(mob).is_none());
}

#[test]
fn sliding_takes_the_average_friction_of_touched_slippery() {
    let mut event = RefreshFrictionModifiers::default();
    let (mut world, mob, _) = scene("Walker");
    world.add_comp(
        mob,
        Sliding {
            friction_modifier: 0.3,
        },
    );
    world.raise(mob, &mut event);
    assert!((event.friction - 0.3).abs() < 1e-6 && (event.acceleration - 0.3).abs() < 1e-6);
    // Не касается скользкого — при сходе скольжение снимается.
    assert!(!calculate_sliding_modifier(&mut world, mob, None));
}
