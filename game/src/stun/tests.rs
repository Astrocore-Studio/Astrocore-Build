use super::*;
use crate::testing::{spawn_at, station, world_with};

pub(crate) const PROTOTYPES: &str = r#"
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
  - type: StunnedStatusEffect
- type: entity
  parent: MobStatusEffectDebuff
  id: StatusEffectKnockdown
  components:
  - type: KnockdownStatusEffect
    crawl: true
    drop: false
- type: entity
  parent: MobStatusEffectDebuff
  id: StatusEffectStaminaLow
  components:
  - type: StatusEffect
    whitelist:
      components:
      - MobState
      - MovementSpeedModifier
      requireAll: true
  - type: MovementModStatusEffect
- type: entity
  id: Mob
  components:
  - type: MobState
  - type: StandingState
  - type: InputMover
  - type: MovementSpeedModifier
  - type: DoAfter
  - type: Hands
    startingHands:
      hand_right:
        location: Right
  - type: Stamina
  - type: StunVisuals
  - type: Appearance
- type: entity
  parent: Mob
  id: CrawlingMob
  components:
  - type: Crawler
"#;

fn secs(value: f64) -> Duration {
    Duration::from_secs_f64(value)
}

pub(crate) fn run_seconds(world: &mut World, seconds: f32) {
    let rate = f32::from(world.resource::<GameTime>().tick_rate);
    for _ in 0..(seconds * rate).ceil() as u32 {
        world.run_tick();
    }
}

fn can_move(world: &World, uid: Entity) -> bool {
    world
        .get::<astrocore_movement::InputMover>(uid)
        .unwrap()
        .can_move
}

fn walk_modifier(world: &World, uid: Entity) -> f32 {
    world
        .get::<astrocore_movement::MovementSpeedModifier>(uid)
        .unwrap()
        .walk_speed_modifier
}

#[test]
fn stun_blocks_actions_until_it_ends() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let mob = spawn_at(&mut world, "Mob", grid, 1, 1);
    assert!(try_add_stun_duration(&mut world, mob, secs(2.0), true));
    assert!(world.get::<Stunned>(mob).is_some());
    assert!(!can_move(&world, mob));
    assert!(!world.can_interact(mob, None));
    assert_eq!(
        world.appearance(mob, SEEING_STARS),
        Some(&astrocore_net::AppearanceValue::Bool(true))
    );
    run_seconds(&mut world, 2.2);
    assert!(world.get::<Stunned>(mob).is_none());
    assert!(can_move(&world, mob));
    assert!(world.can_interact(mob, None));
    assert_eq!(world.appearance(mob, SEEING_STARS), None);
}

#[test]
fn non_crawler_knockdown_is_paralysis_and_stands_when_it_can_move() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let mob = spawn_at(&mut world, "Mob", grid, 1, 1);
    assert!(try_knockdown(
        &mut world,
        mob,
        Some(secs(2.0)),
        true,
        true,
        true,
        false
    ));
    assert!(world.get::<Stunned>(mob).is_some());
    assert!(world.get::<KnockedDown>(mob).is_some());
    assert!(world.is_down(mob));
    // Лёжа не встать.
    assert!(!world.stand(mob, false));
    run_seconds(&mut world, 2.3);
    assert!(world.get::<Stunned>(mob).is_none());
    assert!(world.get::<KnockedDown>(mob).is_none());
    assert!(!world.is_down(mob));
}

#[test]
fn crawler_crawls_slowly_then_stands_up_after_delay() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let mob = spawn_at(&mut world, "CrawlingMob", grid, 1, 1);
    assert!(try_knockdown(
        &mut world,
        mob,
        Some(secs(1.0)),
        true,
        true,
        true,
        false
    ));
    assert!(world.get::<Stunned>(mob).is_none());
    assert!(world.is_down(mob));
    assert!(can_move(&world, mob));
    assert!((walk_modifier(&world, mob) - 0.4).abs() < 1e-6);
    // Через секунду начинает вставать, ещё через две — стоит.
    run_seconds(&mut world, 1.1);
    assert!(world.get::<KnockedDown>(mob).unwrap().do_after.is_some());
    assert!(world.is_down(mob));
    run_seconds(&mut world, 2.2);
    assert!(world.get::<KnockedDown>(mob).is_none());
    assert!(!world.is_down(mob));
    assert_eq!(walk_modifier(&world, mob), 1.0);
}

#[test]
fn forced_stand_costs_stamina_and_status_effects_knock_down() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let mob = spawn_at(&mut world, "CrawlingMob", grid, 1, 1);
    try_knockdown(&mut world, mob, Some(secs(10.0)), true, true, true, false);
    // Срок не вышел — рывок не помогает.
    force_stand_up(&mut world, mob, true);
    assert!(world.get::<KnockedDown>(mob).is_some());
    set_knockdown_time(&mut world, mob, Duration::ZERO);
    set_auto_stand(&mut world, mob, false);
    force_stand_up(&mut world, mob, true);
    assert!(world.get::<KnockedDown>(mob).is_none());
    assert_eq!(
        world
            .get::<crate::stamina::Stamina>(mob)
            .unwrap()
            .stamina_damage,
        10.0
    );
    // Эффект-сущность сбивания: лежит, пока эффект есть.
    crate::status_effect::try_add_status_effect_duration(
        &mut world,
        mob,
        "StatusEffectKnockdown",
        secs(1.0),
        None,
    );
    assert!(world.get::<KnockedDown>(mob).is_some());
    assert!(!try_stand(&mut world, mob));
    run_seconds(&mut world, 1.2);
    assert!(!crate::status_effect::has_status_effect(
        &world,
        mob,
        "StatusEffectKnockdown"
    ));
}
