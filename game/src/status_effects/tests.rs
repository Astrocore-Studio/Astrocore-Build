use super::*;
use crate::jittering::{Jittering, do_jitter};
use crate::stun::tests::run_seconds;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: statusEffect
  id: Jitter
  alwaysAllowed: true
- type: statusEffect
  id: Electrocution
- type: statusEffect
  id: Drunk
- type: entity
  id: MobStatusEffectDebuff
  abstract: true
  components:
  - type: StatusEffect
    whitelist:
      components:
      - MobState
- type: entity
  parent: MobStatusEffectDebuff
  id: StatusEffectStunned
  components:
  - type: StunnedStatusEffect
- type: entity
  parent: MobStatusEffectDebuff
  id: StatusEffectSlurred
- type: entity
  parent: MobStatusEffectDebuff
  id: ReagentSpeedStatusEffect
  components:
  - type: MovementModStatusEffect
- type: entity
  id: Mob
  components:
  - type: MobState
  - type: StandingState
  - type: InputMover
  - type: MovementSpeedModifier
  - type: StatusEffects
    allowed: [ Electrocution ]
  - type: Stamina
"#;

fn secs(value: f64) -> Duration {
    Duration::from_secs_f64(value)
}

fn effects(world: &mut World, yaml: &str) -> Vec<crate::entity_effects::EntityEffect> {
    let node = astrocore_data::parse_yaml(yaml).unwrap();
    crate::entity_effects::parse_effects(world, Some(&node))
}

#[test]
fn old_effects_add_and_remove_their_component() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let mob = spawn_at(&mut world, "Mob", grid, 1, 1);
    // Не разрешён и не «всегда можно» — нельзя.
    assert!(!try_add_status_effect(
        &mut world,
        mob,
        "Drunk",
        secs(2.0),
        true
    ));
    do_jitter(&mut world, mob, secs(2.0), true, 500.0, 0.5, false);
    let jitter = *world.get::<Jittering>(mob).unwrap();
    assert_eq!(jitter.amplitude, 300.0);
    assert_eq!(jitter.frequency, 1.0);
    // Продление без «обновить» прибавляет.
    let start = get_time(&world, mob, "Jitter").unwrap().0;
    try_add_status_effect(&mut world, mob, "Jitter", secs(1.0), false);
    assert_eq!(
        get_time(&world, mob, "Jitter").unwrap().1,
        start + secs(3.0)
    );
    // «Обновить» не укорачивает.
    try_add_status_effect(&mut world, mob, "Jitter", secs(1.0), true);
    assert_eq!(
        get_time(&world, mob, "Jitter").unwrap().1,
        start + secs(3.0)
    );
    run_seconds(&mut world, 3.2);
    assert!(!has_status_effect(&world, mob, "Jitter"));
    assert!(world.get::<Jittering>(mob).is_none());
    assert!(world.get::<ActiveStatusEffects>(mob).is_none());
}

#[test]
fn reagent_effects_apply_status_effects_knockdown_and_stamina() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let mob = spawn_at(&mut world, "Mob", grid, 1, 1);
    let list = effects(
        &mut world,
        r#"
- !type:ModifyStatusEffect
  effectProto: StatusEffectStunned
  time: 3
  type: Add
- !type:Jitter
  time: 4
- !type:StaminaDamage
  damage: 20
- !type:MovementSpeedModifier
  walkSpeedModifier: 0.5
  sprintSpeedModifier: 0.8
  time: 5
- !type:GenericStatusEffect
  key: Electrocution
  component: Electrocuted
  time: 3
"#,
    );
    assert_eq!(list.len(), 5);
    crate::entity_effects::apply_effects(&mut world, mob, &list, 1.0, None);
    assert!(crate::status_effect::has_status_effect(
        &world,
        mob,
        "StatusEffectStunned"
    ));
    assert!(world.get::<crate::stun::Stunned>(mob).is_some());
    assert!(world.get::<Jittering>(mob).is_some());
    assert_eq!(
        world
            .get::<crate::stamina::Stamina>(mob)
            .unwrap()
            .stamina_damage,
        20.0
    );
    // Как в SS14: множители бега и ходьбы переставлены.
    let speed = world
        .get::<astrocore_movement::MovementSpeedModifier>(mob)
        .unwrap();
    assert!((speed.walk_speed_modifier - 0.8).abs() < 1e-6);
    assert!((speed.sprint_speed_modifier - 0.5).abs() < 1e-6);
    assert!(has_status_effect(&world, mob, "Electrocution"));
    assert!(
        world
            .get::<crate::electrocution::ElectrocutedStatus>(mob)
            .is_some()
    );
    // Сбить с ног реагентом: не ползающего — паралич.
    let knock = effects(
        &mut world,
        r#"
- !type:ModifyKnockdown
  time: 2
"#,
    );
    crate::entity_effects::apply_effects(&mut world, mob, &knock, 1.0, None);
    assert!(world.get::<crate::stun::KnockedDown>(mob).is_some());
}

#[test]
fn electrocution_paralyzes_stutters_and_jitters() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let mob = spawn_at(&mut world, "Mob", grid, 1, 1);
    assert!(crate::electrocution::try_do_electrocution(
        &mut world,
        mob,
        None,
        5,
        secs(2.0),
        true,
        1.0,
        true,
    ));
    assert!(has_status_effect(&world, mob, "Electrocution"));
    assert!(world.get::<crate::stun::Stunned>(mob).is_some());
    assert!(world.get::<crate::stun::KnockedDown>(mob).is_some());
    assert!(crate::status_effect::has_status_effect(
        &world,
        mob,
        "StatusEffectSlurred"
    ));
    let jitter = *world.get::<Jittering>(mob).unwrap();
    assert_eq!((jitter.amplitude, jitter.frequency), (80.0, 8.0));
    // Слабый ток (проводимость не больше половины) не парализует.
    let other = spawn_at(&mut world, "Mob", grid, 2, 1);
    crate::electrocution::try_do_electrocution(
        &mut world,
        other,
        None,
        5,
        secs(2.0),
        true,
        0.5,
        true,
    );
    assert!(world.get::<crate::stun::Stunned>(other).is_none());
    assert!(has_status_effect(&world, other, "Electrocution"));
}

#[test]
fn muted_cannot_speak_and_rushed_metabolism_speeds_breathing() {
    let mut world = world_with(&format!(
        "{PROTOTYPES}
- type: entity
  parent: MobStatusEffectDebuff
  id: StatusEffectMuted
  components:
  - type: MutedStatusEffect
- type: entity
  parent: MobStatusEffectDebuff
  id: StatusEffectRushed
  components:
  - type: RushedMetabolismStatusEffect
    multiplier: 0.5
- type: entity
  parent: Mob
  id: Breather
  components:
  - type: Respirator
    damage:
      types:
        Asphyxiation: 1
    damageRecovery:
      types:
        Asphyxiation: -1
"
    ));
    let grid = station(&mut world);
    let mob = spawn_at(&mut world, "Breather", grid, 1, 1);
    assert!(crate::chat::can_speak(&mut world, mob));
    crate::status_effect::try_add_status_effect_duration(
        &mut world,
        mob,
        "StatusEffectMuted",
        secs(5.0),
        None,
    );
    assert!(!crate::chat::can_speak(&mut world, mob));
    assert!(crate::status_effect_kinds::is_muted(&world, mob));
    crate::status_effect::try_add_status_effect_duration(
        &mut world,
        mob,
        "StatusEffectRushed",
        secs(1.0),
        None,
    );
    let multiplier = |world: &World| {
        world
            .get::<crate::respiration::Respirator>(mob)
            .unwrap()
            .update_interval_multiplier
    };
    assert_eq!(multiplier(&world), 0.5);
    run_seconds(&mut world, 1.2);
    assert_eq!(multiplier(&world), 1.0);
}
