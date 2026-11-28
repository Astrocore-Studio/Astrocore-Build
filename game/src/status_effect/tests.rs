use super::*;
use crate::alerts::Alerts;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: alert
  id: Stun
  icons:
  - sprite: /Textures/Interface/Alerts/stunned.rsi
    state: stunned
- type: entity
  id: MobStatusEffectDebuff
  abstract: true
  components:
  - type: StatusEffect
    whitelist:
      components:
      - MobState
  - type: RejuvenateRemovedStatusEffect
- type: entity
  parent: MobStatusEffectDebuff
  id: StatusEffectStunned
  components:
  - type: StatusEffectAlert
    alert: Stun
  - type: ExaminableStatusEffect
    messageId: status-effect-examine-stunned
- type: entity
  id: Mob
  components:
  - type: MobState
  - type: Alerts
- type: entity
  id: Crate
"#;

const STUN: &str = "StatusEffectStunned";

fn secs(value: f64) -> Duration {
    Duration::from_secs_f64(value)
}

fn run_seconds(world: &mut World, seconds: f32) {
    let rate = f32::from(world.resource::<GameTime>().tick_rate);
    for _ in 0..(seconds * rate).ceil() as u32 {
        world.run_tick();
    }
}

fn has_alert(world: &World, entity: Entity) -> bool {
    world
        .get::<Alerts>(entity)
        .is_some_and(|a| a.alerts.values().any(|s| s.alert_type == "Stun"))
}

fn end_of(world: &World, mob: Entity) -> Option<Duration> {
    get_time(world, mob, STUN).and_then(|(_, end, _)| end)
}

#[test]
fn effect_entity_lives_in_target_container_until_it_expires() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let mob = spawn_at(&mut world, "Mob", grid, 1, 1);
    let crate_ = spawn_at(&mut world, "Crate", grid, 2, 1);
    // Белый список: только существа.
    assert!(try_add_status_effect_duration(&mut world, crate_, STUN, secs(2.0), None).is_none());
    let effect = try_add_status_effect_duration(&mut world, mob, STUN, secs(2.0), None).unwrap();
    assert_eq!(effects_of(&world, mob), vec![effect]);
    let status = world.get::<StatusEffect>(effect).unwrap();
    assert_eq!(status.applied_to, Some(mob));
    assert!(status.applied);
    assert!(has_alert(&world, mob));
    assert!(has_status_effect(&world, mob, STUN));
    run_seconds(&mut world, 2.2);
    assert!(!has_status_effect(&world, mob, STUN));
    assert!(!world.is_alive(effect));
    assert!(!has_alert(&world, mob));
}

#[test]
fn durations_add_set_and_update_like_ss14() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let mob = spawn_at(&mut world, "Mob", grid, 1, 1);
    let start = now(&world);
    try_add_status_effect_duration(&mut world, mob, STUN, secs(2.0), None).unwrap();
    // Добавление прибавляет к концу.
    try_add_status_effect_duration(&mut world, mob, STUN, secs(3.0), None).unwrap();
    assert_eq!(end_of(&world, mob), Some(start + secs(5.0)));
    // Обновление не укорачивает.
    try_update_status_effect_duration(&mut world, mob, STUN, Some(secs(1.0)), None).unwrap();
    assert_eq!(end_of(&world, mob), Some(start + secs(5.0)));
    try_update_status_effect_duration(&mut world, mob, STUN, Some(secs(8.0)), None).unwrap();
    assert_eq!(end_of(&world, mob), Some(start + secs(8.0)));
    // Задание ставит ровно; без длительности — бессрочно.
    try_set_status_effect_duration(&mut world, mob, STUN, Some(secs(1.0)), None).unwrap();
    assert_eq!(end_of(&world, mob), Some(start + secs(1.0)));
    try_set_status_effect_duration(&mut world, mob, STUN, None, None).unwrap();
    assert_eq!(end_of(&world, mob), None);
    run_seconds(&mut world, 3.0);
    assert!(has_status_effect(&world, mob, STUN));
    // Нулевая длительность ничего не делает.
    assert!(try_add_status_effect_duration(&mut world, mob, STUN, Duration::ZERO, None).is_none());
    assert!(try_remove_status_effect(&mut world, mob, STUN));
    world.run_tick();
    assert!(!has_status_effect(&world, mob, STUN));
}

#[test]
fn delayed_effect_applies_later_and_rejuvenate_removes_debuffs() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let mob = spawn_at(&mut world, "Mob", grid, 1, 1);
    let effect =
        try_add_status_effect_duration(&mut world, mob, STUN, secs(5.0), Some(secs(1.0))).unwrap();
    assert!(!world.get::<StatusEffect>(effect).unwrap().applied);
    // Как в SS14: значок ставит уже смена конца эффекта, до начала его действия.
    assert!(has_alert(&world, mob));
    run_seconds(&mut world, 1.2);
    assert!(world.get::<StatusEffect>(effect).unwrap().applied);
    assert!(has_alert(&world, mob));
    // Осмотр видит эффект через пересылку.
    let lines = crate::examine::examine_text(&mut world, mob, mob);
    assert!(
        lines
            .iter()
            .any(|l| l.contains("status-effect-examine-stunned"))
    );
    world.raise(mob, &mut Rejuvenate);
    world.run_tick();
    assert!(!has_status_effect(&world, mob, STUN));
}
