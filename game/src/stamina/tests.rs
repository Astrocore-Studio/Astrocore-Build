use super::*;
use crate::stun::tests::{PROTOTYPES, run_seconds};
use crate::testing::{spawn_at, station, world_with};

fn walk_modifier(world: &World, uid: Entity) -> f32 {
    world
        .get::<astrocore_movement::MovementSpeedModifier>(uid)
        .unwrap()
        .walk_speed_modifier
}

fn damage(world: &World, uid: Entity) -> f32 {
    world.get::<Stamina>(uid).unwrap().stamina_damage
}

#[test]
fn tiredness_slows_and_crit_paralyzes() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let mob = spawn_at(&mut world, "Mob", grid, 1, 1);
    take_stamina_damage(&mut world, mob, 50.0, None, None, true, None, false);
    assert_eq!(damage(&world, mob), 50.0);
    assert_eq!(walk_modifier(&world, mob), 1.0);
    take_stamina_damage(&mut world, mob, 20.0, None, None, true, None, false);
    assert!((walk_modifier(&world, mob) - 0.7).abs() < 1e-6);
    take_stamina_damage(&mut world, mob, 15.0, None, None, true, None, false);
    assert!((walk_modifier(&world, mob) - 0.5).abs() < 1e-6);
    // До крита не хватает — «взять» нельзя.
    assert!(!try_take_stamina(&mut world, mob, 20.0, None, None, false));
    take_stamina_damage(&mut world, mob, 20.0, None, None, true, None, false);
    let stamina = world.get::<Stamina>(mob).unwrap();
    assert!(stamina.critical);
    assert_eq!(stamina.stamina_damage, 100.0);
    assert!(world.get::<crate::stun::Stunned>(mob).is_some());
    assert!(world.get::<crate::stun::KnockedDown>(mob).is_some());
    // В крите урон не идёт.
    take_stamina_damage(&mut world, mob, 20.0, None, None, true, None, false);
    assert_eq!(damage(&world, mob), 100.0);
    // Паралич 6 с, ещё 3 с запаса — потом крит снят и восстановление ускорено.
    run_seconds(&mut world, 9.1);
    let stamina = world.get::<Stamina>(mob).unwrap();
    assert!(!stamina.critical);
    assert!(stamina.after_critical);
    assert!(stamina.stamina_damage < 100.0);
}

#[test]
fn stamina_recovers_after_cooldown_and_melee_hits_drain_it() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let mob = spawn_at(&mut world, "Mob", grid, 1, 1);
    let user = spawn_at(&mut world, "Mob", grid, 2, 1);
    let baton = spawn_at(&mut world, "Mob", grid, 2, 1);
    world.entity_mut(baton).insert(StaminaDamageOnHit {
        damage: 30.0,
        sound: None,
    });
    let mut hit = MeleeHit {
        hit_entities: vec![mob],
        user,
        weapon: baton,
        base_damage: Default::default(),
        bonus_damage: Default::default(),
        modifiers_list: Vec::new(),
        direction: None,
        hit_sound_override: None,
        handled: false,
    };
    world.raise(baton, &mut hit);
    assert_eq!(damage(&world, mob), 30.0);
    // 3 с задержки — без изменений, потом по 3 в секунду.
    run_seconds(&mut world, 2.9);
    assert_eq!(damage(&world, mob), 30.0);
    run_seconds(&mut world, 2.2);
    assert!(damage(&world, mob) <= 24.0);
    world.raise(mob, &mut Rejuvenate);
    assert_eq!(damage(&world, mob), 0.0);
    assert!(world.get::<ActiveStamina>(mob).is_none());
}

const BATON: &str = r#"
- type: entity
  id: TestBaton
  components:
  - type: ItemToggle
  - type: ItemToggleRequiresCharge
    requiredCharge: 50
  - type: StaminaDamageOnHitRequiresToggle
  - type: StaminaDamageOnHitRequiresCharge
    requiredCharge: 40
  - type: StaminaDamageOnHit
    damage: 23
  - type: MeleeBatteryHitsLeft
  - type: Battery
    maxCharge: 100
    startingCharge: 100
- type: entity
  parent: MobStatusEffectDebuff
  id: TaserSlowdownStatusEffect
  components:
  - type: MovementModStatusEffect
- type: entity
  id: TestTaserBolt
  components:
  - type: StunOnCollide
    stunAmount: 2
    knockdownAmount: 2
    slowdownAmount: 3
    walkSpeedModifier: 0.5
    sprintSpeedModifier: 0.5
"#;

fn swing(world: &mut World, user: Entity, baton: Entity, target: Entity) {
    let mut hit = MeleeHit {
        hit_entities: vec![target],
        user,
        weapon: baton,
        base_damage: Default::default(),
        bonus_damage: Default::default(),
        modifiers_list: Vec::new(),
        direction: None,
        hit_sound_override: None,
        handled: false,
    };
    world.raise(baton, &mut hit);
}

#[test]
fn baton_needs_charge_and_toggle_and_spends_charge() {
    let mut world = world_with(&format!("{PROTOTYPES}{BATON}"));
    let grid = station(&mut world);
    let mob = spawn_at(&mut world, "Mob", grid, 1, 1);
    let user = spawn_at(&mut world, "Mob", grid, 2, 1);
    let baton = spawn_at(&mut world, "TestBaton", grid, 2, 1);
    assert_eq!(
        world
            .get::<crate::melee::MeleeBatteryHitsLeft>(baton)
            .unwrap()
            .hit_power_cost,
        40.0
    );
    // Выключенный не отнимает выносливость.
    swing(&mut world, user, baton, mob);
    assert_eq!(damage(&world, mob), 0.0);
    assert!(crate::item_toggle::toggle(&mut world, baton, None, false));
    swing(&mut world, user, baton, mob);
    assert_eq!(damage(&world, mob), 23.0);
    assert!((crate::battery::charge(&world, baton) - 60.0).abs() < 1e-3);
    // Заряда меньше требования включения — выключается сам.
    swing(&mut world, user, baton, mob);
    assert!(!crate::item_toggle::is_activated(&world, baton));
    assert_eq!(damage(&world, mob), 46.0);
    swing(&mut world, user, baton, mob);
    assert_eq!(damage(&world, mob), 46.0);
    // Включить без заряда нельзя.
    assert!(!crate::item_toggle::toggle(&mut world, baton, None, false));
}

#[test]
fn taser_bolt_stuns_knocks_down_and_slows() {
    let mut world = world_with(&format!("{PROTOTYPES}{BATON}"));
    let grid = station(&mut world);
    let mob = spawn_at(&mut world, "Mob", grid, 1, 1);
    let bolt = spawn_at(&mut world, "TestTaserBolt", grid, 2, 1);
    world.raise(
        bolt,
        &mut crate::throwing::ThrowDoHit {
            thrown: bolt,
            target: mob,
            thrower: None,
        },
    );
    assert!(world.get::<crate::stun::Stunned>(mob).is_some());
    assert!(world.get::<crate::stun::KnockedDown>(mob).is_some());
    assert!((walk_modifier(&world, mob) - 0.5).abs() < 1e-6);
}
