//! Превращение в зомби и обратно: зомби не дышит, не ест, кусается (урон укуса,
//! вскрытие дверей), лечится сам, с новой кровью и цветом кожи и глаз, роняет вещи и
//! наручники, снимает перчатки и наушники, оживает со всем уроном снятым; без игрока —
//! роль для призрака. Клон зомби получает прежние кровь и вид. Образец —
//! `ZombieSystem.Transform` (`ZombifyEntity`), `ZombieSystem` (`UnZombify`,
//! `OnMindAdded`, `OnMindRemoved`, `MakeGhostRole`) SS14 @ 2f4a2aad.
//!
//! Как в SS14: игрок с запретом роли зомби становится призраком; зомби не обращается в
//! революцию; уже зомби и иммунные не превращаются. Отличие: цвет меток (хвост, уши)
//! не меняется. Зомби выходит из всех фракций NPC и вступает в `Zombie`. Нет пока: акцента
//! зомби, ИИ мобов (`HTN`), эмоций.

use astrocore_ecs::{ComponentRegistry, EventWorldExt, LifecycleWorldExt};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::ContainerWorldExt;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{
    EntityZombified, PendingZombie, ZOMBIE_NPC_FACTION, Zombie, ZombieImmune, ZombifyOnDeath,
};
use crate::body::{OrganProfileData, apply_organ_profiles, organ_profiles};
use crate::cloning_settings::CloningEvent;
use crate::combat::{CombatMode, MeleeWeapon};
use crate::damage::{Damageable, DamageableWorldExt};
use crate::examine::loc;
use crate::hands::HandsWorldExt;
use crate::inventory::{EquipOptions, InventoryWorldExt};
use crate::mind::{Mind, MindAdded, MindRemoved};
use crate::mobs::{MobState, MobStateChanged, MobStateComponent, MobStateWorldExt};
use crate::popups::{PopupType, PopupWorldExt};
use crate::revolution::AttemptConvertRevolutionary;
use crate::roles::ZombieRole;
use crate::tag::TagWorldExt;

/// Роль разума зомби.
pub const MIND_ROLE_ZOMBIE: &str = "MindRoleZombie";
const CLUMSY_ZOMBIE_STATUS: &str = "StatusEffectClumsyZombie";
const CANNOT_SUICIDE_TAG: &str = "CannotSuicide";
const INVALID_FOR_GLOBAL_SPAWN_SPELL_TAG: &str = "InvalidForGlobalSpawnSpell";

fn remove_named(world: &mut World, entity: Entity, name: &str) {
    let id = world
        .get_resource::<ComponentRegistry>()
        .and_then(|r| r.get(name).map(|i| i.id));
    if let Some(id) = id {
        world.remove_comp_id(entity, id);
    }
}

/// Компонент со значениями по умолчанию из данных (`EnsureComp`).
fn ensure_from_data<T>(world: &mut World, entity: Entity)
where
    T: bevy_ecs::component::Component<Mutability = bevy_ecs::component::Mutable>
        + serde::de::DeserializeOwned,
{
    if world.get::<T>(entity).is_some() {
        return;
    }
    let empty = astrocore_data::DataNode::map(astrocore_data::DataMap::default());
    match astrocore_data::from_node::<T>(&empty) {
        Ok(component) => {
            world.add_comp(entity, component);
        }
        Err(error) => eprintln!("зомби: компонент без данных не создать: {error}"),
    }
}

/// Роль для призрака (`MakeGhostRole`).
fn make_ghost_role(world: &mut World, entity: Entity) {
    let name = loc(world, "zombie-generic", &[]);
    let description = loc(world, "zombie-role-desc", &[]);
    let rules = loc(world, "zombie-role-rules", &[]);
    world.ensure_comp::<crate::ghost_roles::GhostRole>(entity);
    if let Some(mut role) = world.get_mut::<crate::ghost_roles::GhostRole>(entity) {
        role.name = name;
        role.description = description;
        role.rules = rules;
    }
    world.ensure_comp::<crate::ghost_roles::GhostTakeoverAvailable>(entity);
}

/// Превратить в зомби (`ZombifyEntity`).
pub fn zombify_entity(world: &mut World, target: Entity) {
    if world.get::<Zombie>(target).is_some() || world.get::<ZombieImmune>(target).is_some() {
        return;
    }
    let Some(state) = world
        .get::<MobStateComponent>(target)
        .map(|m| m.current_state)
    else {
        return;
    };
    let mut zombie = Zombie::default();
    for name in [
        "Respirator",
        "Barotrauma",
        "Satiation",
        "Reproductive",
        "ReproductivePartner",
        "LegsParalyzed",
        "ComplexInteraction",
        "SentienceTarget",
        "Pacified",
    ] {
        remove_named(world, target, name);
    }
    for organ in crate::body::BodyWorldExt::organs(world, target) {
        remove_named(world, organ, "Metabolizer");
    }
    world.ensure_comp::<CombatMode>(target);
    if let Some(mut combat) = world.get_mut::<CombatMode>(target) {
        combat.can_disarm = Some(false);
    }
    ensure_from_data::<MeleeWeapon>(world, target);
    if let Some(mut melee) = world.get_mut::<MeleeWeapon>(target) {
        melee.animation = zombie.attack_animation.clone();
        melee.wide_animation = zombie.attack_animation.clone();
        melee.alt_disarm = false;
        melee.range = 1.2;
        melee.angle = astrocore_math::Angle(0.0);
        melee.hit_sound = Some(zombie.bite_sound.clone());
    }
    if let Some(stream) = world.get::<crate::bloodstream::Bloodstream>(target) {
        zombie.before_zombified_blood_reagents = Some(stream.blood_reference_solution.clone());
        zombie.before_zombified_blood_refresh = stream.blood_refresh_amount;
    }
    let profiles = organ_profiles(world, target);
    if !profiles.is_empty() {
        let zombified = profiles
            .iter()
            .map(|(k, p)| {
                (
                    k.clone(),
                    OrganProfileData {
                        eye_color: zombie.eye_color,
                        skin_color: zombie.skin_color,
                        ..*p
                    },
                )
            })
            .collect();
        zombie.before_zombified_profiles = profiles;
        apply_organ_profiles(world, target, &zombified);
    }
    if world.get::<crate::body::HumanoidProfile>(target).is_some() {
        let bite = zombie.damage_on_bite.clone();
        if let Some(mut melee) = world.get_mut::<MeleeWeapon>(target) {
            melee.damage = bite;
        }
        ensure_from_data::<crate::doors::Prying>(world, target);
        if let Some(mut pry) = world.get_mut::<crate::doors::Prying>(target) {
            pry.speed_modifier = 0.75;
            pry.pry_powered = true;
            pry.force = true;
        }
    }
    let new_blood = zombie.new_blood_reagents.clone();
    world.add_comp(target, zombie.clone());
    if let Some(mut damageable) = world.get_mut::<Damageable>(target) {
        damageable.damage_modifier_set = Some("Zombie".into());
    }
    if let Some(mut stream) = world.get_mut::<crate::bloodstream::Bloodstream>(target) {
        stream.bloodloss_threshold = 0.0;
        stream.blood_refresh_amount = crate::fixed_point::FixedPoint2::ZERO;
        stream.blood_increase_enabled = false;
    }
    crate::bloodstream::change_blood_reagents(world, target, &new_blood);
    let options = EquipOptions {
        silent: true,
        force: true,
        delay: false,
    };
    for slot in ["gloves", "ears"] {
        world.try_unequip(target, target, slot, options);
    }
    let name = LocArg::from(world.entity_name(target));
    let text = loc(world, "zombie-transform", &[("target", name)]);
    world.popup_entity(&text, target, PopupType::LargeCaution);
    crate::ghost_roles::make_sentient(world, target, true, true);
    if let Some(mut temp) = world.get_mut::<crate::temperature::TemperatureDamage>(target) {
        for value in temp.cold_damage.types.values_mut() {
            *value = (*value).min(crate::fixed_point::FixedPoint2::ZERO);
        }
    }
    world.clear_all_damage(target);
    world.change_mob_state(target, MobState::Alive, None);
    crate::npc_faction::clear_factions(world, target, false);
    crate::npc_faction::add_faction(world, target, ZOMBIE_NPC_FACTION, true);
    crate::name_modifier::refresh_name_modifiers(world, target);
    let mind = crate::mind::mind_of(world, target);
    let session = mind
        .and_then(|m| world.get::<Mind>(m)?.user_id)
        .and_then(|u| crate::mind::session_of_user(world, u));
    if let (Some(mind), Some(session)) = (mind, session) {
        crate::roles::mind_add_role(world, mind, MIND_ROLE_ZOMBIE, true);
        let greeting = loc(world, "zombie-infection-greeting", &[]);
        crate::chat::dispatch_server_message(world, session, &greeting);
        astrocore_audio::AudioWorldExt::play_global(
            world,
            &zombie.greet_sound_notification,
            astrocore_net::NetTarget::Session(session),
        );
    }
    if world
        .get::<crate::ghost_roles::GhostRoleMobSpawner>(target)
        .is_none()
        && mind.is_none()
    {
        make_ghost_role(world, target);
    }
    let cuffs = world
        .container(target, crate::cuffs::CUFF_CONTAINER)
        .map(|c| c.entities().to_vec())
        .unwrap_or_default();
    for cuff in cuffs {
        crate::cuffs::uncuff(world, target, None, cuff);
    }
    for hand in world.hands_in_order(target) {
        world.empty_container(target, &hand);
    }
    crate::status_effect::try_set_status_effect_duration(
        world,
        target,
        CLUMSY_ZOMBIE_STATUS,
        None,
        None,
    );
    remove_named(world, target, "Puller");
    world.remove_comp::<PendingZombie>(target);
    world.raise_and_broadcast(target, &mut EntityZombified { target });
    crate::movement_speed::refresh_movement_speed_modifiers(world, target);
    world.add_tag(target, INVALID_FOR_GLOBAL_SPAWN_SPELL_TAG);
    world.add_tag(target, CANNOT_SUICIDE_TAG);
    let _ = state;
}

/// Вернуть клону прежние кровь и вид (`UnZombify`).
pub fn unzombify(world: &mut World, source: Entity, target: Entity) -> bool {
    let Some(zombie) = world.get::<Zombie>(source).cloned() else {
        return false;
    };
    apply_organ_profiles(world, target, &zombie.before_zombified_profiles);
    if let Some(reagents) = &zombie.before_zombified_blood_reagents {
        crate::bloodstream::change_blood_reagents(world, target, reagents);
    }
    if let Some(mut stream) = world.get_mut::<crate::bloodstream::Bloodstream>(target) {
        stream.blood_refresh_amount = zombie.before_zombified_blood_refresh;
        stream.blood_increase_enabled = true;
    }
    crate::status_effect::try_remove_status_effect(world, target, CLUMSY_ZOMBIE_STATUS);
    world.remove_tag(target, CANNOT_SUICIDE_TAG);
    world.remove_tag(target, INVALID_FOR_GLOBAL_SPAWN_SPELL_TAG);
    true
}

pub(super) fn install(world: &mut World) {
    // Смерть заражённого — превращение (`OnDamageChanged`).
    world.subscribe::<ZombifyOnDeath, MobStateChanged>(|world, entity, event| {
        if event.new_state == MobState::Dead {
            zombify_entity(world, entity);
        }
    });
    world.subscribe::<Zombie, CloningEvent>(|world, entity, event| {
        let clone = event.clone;
        unzombify(world, entity, clone);
    });
    world.subscribe::<Zombie, MindAdded>(|world, _, event| {
        if crate::roles::mind_has_role::<ZombieRole>(world, event.mind).is_none() {
            crate::roles::mind_add_role(world, event.mind, MIND_ROLE_ZOMBIE, false);
        }
    });
    world.subscribe::<Zombie, MindRemoved>(|world, entity, event| {
        crate::roles::mind_remove_role::<ZombieRole>(world, event.mind);
        make_ghost_role(world, entity);
    });
    world.subscribe::<Zombie, AttemptConvertRevolutionary>(|_, _, event| {
        event.cancelled = true;
    });
    world.subscribe::<Zombie, crate::mind::GetCharacterDeadIc>(|_, _, event| {
        event.dead = Some(true);
    });
    world.subscribe::<Zombie, crate::objectives::GetCharacterUnrevivableIc>(|_, _, event| {
        event.unrevivable = Some(true);
    });
}
