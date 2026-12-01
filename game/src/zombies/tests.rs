use astrocore_ecs::{EventWorldExt, GameTime};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::infection::{CureZombieInfection, infection_chance};
use super::*;
use crate::combat::{MeleeHit, MeleeWeapon};
use crate::damage::{DamageSpecifier, Damageable};
use crate::entity_effects::EffectKind;
use crate::fixed_point::FixedPoint2;
use crate::game_ticker::RoundEndTextAppend;
use crate::ghost_roles::GhostRole;
use crate::mobs::{MobState, MobStateWorldExt};
use crate::roles::ZombieRole;
use crate::tag::TagWorldExt;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: damageType
  id: Poison
  name: damage-type-poison
- type: damageType
  id: Slash
  name: damage-type-slash
- type: roleType
  id: Neutral
- type: roleType
  id: TeamAntagonist
- type: entity
  id: MindRoleZombie
  components:
  - type: MindRole
    antag: true
    roleType: TeamAntagonist
  - type: ZombieRole
- type: entity
  id: Human
  components:
  - type: MindContainer
  - type: HumanoidProfile
  - type: Damageable
  - type: Injurable
  - type: MobState
  - type: MobThresholds
    thresholds:
      0: Alive
      200: Dead
  - type: StatusEffects
  - type: Tag
"#;

fn human(world: &mut World, x: i32) -> Entity {
    let grid = station(world);
    spawn_at(world, "Human", grid, x, 1)
}

fn advance(world: &mut World, seconds: u32) {
    let rate = u32::from(world.resource::<GameTime>().tick_rate);
    world.resource_mut::<GameTime>().tick.0 += rate * seconds;
}

fn bite(world: &mut World, zombie: Entity, target: Entity) -> MeleeHit {
    let mut event = MeleeHit {
        hit_entities: vec![target],
        user: zombie,
        weapon: zombie,
        base_damage: DamageSpecifier::default(),
        bonus_damage: DamageSpecifier::default(),
        modifiers_list: Vec::new(),
        direction: None,
        hit_sound_override: None,
        handled: false,
    };
    world.raise(zombie, &mut event);
    event
}

#[test]
fn zombify_turns_body_into_biting_zombie() {
    let mut world = world_with(PROTOTYPES);
    let body = human(&mut world, 1);
    zombify_entity(&mut world, body);
    assert!(world.get::<Zombie>(body).is_some());
    let melee = world.get::<MeleeWeapon>(body).unwrap();
    assert!((melee.range - 1.2).abs() < 1e-6);
    assert_eq!(melee.damage.types["Slash"], FixedPoint2::new(13));
    assert_eq!(
        world
            .get::<Damageable>(body)
            .unwrap()
            .damage_modifier_set
            .as_deref(),
        Some("Zombie")
    );
    assert!(world.has_tag(body, "CannotSuicide"));
    // Без игрока — роль для призрака.
    assert!(world.get::<GhostRole>(body).is_some());
    // Иммунный не превращается.
    let immune = human(&mut world, 2);
    world.entity_mut(immune).insert(ZombieImmune::default());
    zombify_entity(&mut world, immune);
    assert!(world.get::<Zombie>(immune).is_none());
}

#[test]
fn zombify_gives_mind_the_zombie_role() {
    let mut world = world_with(PROTOTYPES);
    let body = human(&mut world, 1);
    let mind = crate::mind::create_mind(&mut world, None, Some("Crew"));
    crate::mind::transfer_to(&mut world, mind, Some(body), false, false);
    // Разум без игрока: роль добавляется, когда разум приходит в тело зомби.
    zombify_entity(&mut world, body);
    assert!(world.get::<GhostRole>(body).is_none());
    let other = crate::mind::create_mind(&mut world, None, Some("Ghost"));
    crate::mind::transfer_to(&mut world, other, Some(body), false, false);
    assert!(crate::roles::mind_has_role::<ZombieRole>(&world, other).is_some());
}

#[test]
fn bite_infects_living_and_zombifies_dead() {
    let mut world = world_with(PROTOTYPES);
    let zombie = human(&mut world, 1);
    zombify_entity(&mut world, zombie);
    world
        .get_mut::<Zombie>(zombie)
        .unwrap()
        .base_zombie_infection_chance = 1.0;
    let victim = human(&mut world, 2);
    bite(&mut world, zombie, victim);
    assert!(world.get::<PendingZombie>(victim).is_some());
    assert!(world.get::<ZombifyOnDeath>(victim).is_some());
    // Смерть заражённого — превращение и оживление.
    world.change_mob_state(victim, MobState::Dead, None);
    assert!(world.get::<Zombie>(victim).is_some());
    assert!(world.is_mob_alive(victim));
    assert!(world.get::<PendingZombie>(victim).is_none());
    // Мёртвого укус превращает сразу; зомби кусать бесполезно.
    let corpse = human(&mut world, 3);
    world.change_mob_state(corpse, MobState::Dead, None);
    let event = bite(&mut world, zombie, corpse);
    assert!(event.handled);
    assert!(world.get::<Zombie>(corpse).is_some());
}

#[test]
fn infection_chance_has_a_floor() {
    let mut world = world_with(PROTOTYPES);
    let target = human(&mut world, 1);
    let zombie = Zombie::default();
    assert!((infection_chance(&world, target, &zombie) - 0.75).abs() < 1e-6);
    let weak = Zombie {
        base_zombie_infection_chance: 0.0,
        ..Zombie::default()
    };
    assert!((infection_chance(&world, target, &weak) - 0.05).abs() < 1e-6);
}

#[test]
fn pending_infection_poisons_after_grace_and_can_be_cured() {
    let mut world = world_with(PROTOTYPES);
    let body = human(&mut world, 1);
    super::infection::infect(&mut world, body);
    world.get_mut::<PendingZombie>(body).unwrap().grace_period = 1.0;
    advance(&mut world, 2);
    super::infection::update(&mut world);
    advance(&mut world, 2);
    super::infection::update(&mut world);
    let damage = world.get::<Damageable>(body).unwrap().damage.total();
    assert!(damage > FixedPoint2::ZERO, "{damage}");
    CureZombieInfection { innoculate: true }.apply(&mut world, body, 1.0, None);
    assert!(world.get::<PendingZombie>(body).is_none());
    assert!(world.get::<ZombieImmune>(body).is_some());
}

#[test]
fn round_end_text_without_people_says_all() {
    let mut world = world_with(PROTOTYPES);
    world.spawn((
        crate::game_ticker::GameRule::default(),
        ZombieRule::default(),
    ));
    let mut event = RoundEndTextAppend::default();
    world.raise_broadcast(&mut event);
    // Как в SS14: 0/0 — не число, все сравнения ложны.
    assert!(
        event.text.starts_with("zombie-round-end-amount-all"),
        "{}",
        event.text
    );
}
