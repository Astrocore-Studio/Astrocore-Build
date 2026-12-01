//! Заражение: укус зомби лечит его и с шансом (меньше под бронёй и защитной одеждой)
//! заражает живую цель, мёртвую — сразу превращает; заражённый после отсрочки получает
//! урон ядом (в крите — сильнее) и порой видит предупреждение; зомби медленно
//! лечится; реагенты заражают и лечат заражение. Образец — `ZombieSystem` сервера
//! (`Update`, `OnMeleeHit`, `GetZombieInfectionChance`, `OnPendingMapInit`),
//! `SharedZombieSystem`, `ZombieEntityEffectsSystem` SS14 @ 2f4a2aad.
//!
//! Как в SS14: шанс заражения не ниже минимального; неизлечимый получает действие
//! превращения и отсрочку 12,5–15 минут; заражённый уже мёртвым превращается сразу.
//! Нет пока: фракций NPC, эмоций зомби (стоны, крик при уроне), запрета сна.

use std::sync::Arc;

use astrocore_ecs::{EventWorldExt, GameTime, GameWorldExt, LifecycleWorldExt, MapInit, Update};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{
    IncurableZombie, NonSpreaderZombie, PendingZombie, Zombie, ZombieImmune,
    ZombificationResistance, ZombifyOnDeath, resistance_effectiveness,
};
use super::transform::zombify_entity;
use crate::combat::MeleeHit;
use crate::damage::DamageableWorldExt;
use crate::entity_effects::{EffectKind, EffectsWorldExt, flag};
use crate::examine::loc;
use crate::inventory::{Inventory, InventoryWorldExt, SlotFlags};
use crate::melee::Armor;
use crate::mobs::{MobStateComponent, MobStateWorldExt};
use crate::movement_speed::RefreshMovementSpeedModifiers;
use crate::name_modifier::RefreshNameModifiers;
use crate::popups::{PopupType, PopupWorldExt};

/// Слоты, которые защищают от укуса (`ProtectiveSlots`).
pub const PROTECTIVE_SLOTS: SlotFlags = SlotFlags(
    SlotFlags::HEAD.0
        | SlotFlags::EYES.0
        | SlotFlags::GLOVES.0
        | SlotFlags::MASK.0
        | (1 << 7)
        | (1 << 6)
        | (1 << 5)
        | (1 << 14),
);

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

/// Надетые в защитных слотах вещи.
fn protective_items(world: &World, entity: Entity) -> Vec<Entity> {
    let Some(inventory) = world.get::<Inventory>(entity) else {
        return Vec::new();
    };
    inventory
        .slots
        .iter()
        .filter(|s| s.slot_flags.intersects(PROTECTIVE_SLOTS))
        .filter_map(|s| world.slot_entity(entity, &s.name))
        .collect()
}

/// Шанс заражения укусом (`GetZombieInfectionChance`).
pub fn infection_chance(world: &World, target: Entity, zombie: &Zombie) -> f32 {
    let mut chance = zombie.base_zombie_infection_chance;
    // `CoefficientQueryEvent`: множители брони перемножаются по типам.
    let mut coefficients: std::collections::BTreeMap<String, f32> = Default::default();
    let items = protective_items(world, target);
    for item in &items {
        let Some(armor) = world.get::<Armor>(*item) else {
            continue;
        };
        for (kind, value) in &armor.modifiers.coefficients {
            let entry = coefficients.entry(kind.clone()).or_insert(1.0);
            *entry *= *value;
        }
    }
    for (kind, effectiveness) in resistance_effectiveness() {
        if let Some(coefficient) = coefficients.get(&kind) {
            chance *= 1.0 - (1.0 - coefficient) * effectiveness;
        }
    }
    // `ZombificationResistanceQueryEvent`.
    let total: f32 = items
        .iter()
        .filter_map(|i| world.get::<ZombificationResistance>(*i))
        .map(|r| r.zombification_resistance_coefficient)
        .product();
    chance *= total;
    chance.max(zombie.min_zombie_infection_chance)
}

/// Заразить (`EnsureComp<PendingZombie>` и `ZombifyOnDeath`).
pub fn infect(world: &mut World, target: Entity) {
    world.ensure_comp::<PendingZombie>(target);
    world.ensure_comp::<ZombifyOnDeath>(target);
}

/// Укус (`OnMeleeHit`).
fn on_melee_hit(world: &mut World, zombie_entity: Entity, event: &mut MeleeHit) {
    if event.hit_entities.is_empty() {
        return;
    }
    let Some(zombie) = world.get::<Zombie>(zombie_entity).cloned() else {
        return;
    };
    let cannot_spread = world.get::<NonSpreaderZombie>(event.user).is_some();
    for uid in event.hit_entities.clone() {
        if uid == event.user || world.get::<MobStateComponent>(uid).is_none() {
            continue;
        }
        if world.get::<Zombie>(uid).is_some() || world.get::<IncurableZombie>(uid).is_some() {
            event.handled = true;
            continue;
        }
        if world.is_mob_alive(uid) {
            world.change_damage(event.user, &zombie.healing_on_bite, true, false, None);
            if world.get::<ZombieImmune>(uid).is_some() || cannot_spread {
                continue;
            }
            let chance = infection_chance(world, uid, &zombie);
            if !crate::random::random(world).prob(chance) {
                continue;
            }
            infect(world, uid);
        } else {
            if world.get::<ZombieImmune>(uid).is_some() || cannot_spread {
                continue;
            }
            zombify_entity(world, uid);
            event.handled = true;
        }
    }
}

/// Урон заражённым и лечение зомби (`Update`).
pub fn update(world: &mut World) {
    let time = now(world);
    let mut pending: Vec<Entity> = world
        .query_filtered::<Entity, (
            bevy_ecs::query::With<PendingZombie>,
            bevy_ecs::query::With<crate::damage::Damageable>,
            bevy_ecs::query::With<MobStateComponent>,
        )>()
        .iter(world)
        .collect();
    pending.sort();
    for uid in pending {
        let Some(comp) = world.get::<PendingZombie>(uid).cloned() else {
            continue;
        };
        if comp.next_tick > time {
            continue;
        }
        let grace = comp.grace_period - 1.0;
        if let Some(mut c) = world.get_mut::<PendingZombie>(uid) {
            c.next_tick = time + 1.0;
            c.grace_period = grace;
        }
        if grace > 0.0 {
            continue;
        }
        if crate::random::random(world).prob(comp.infection_warning_chance)
            && !comp.infection_warnings.is_empty()
        {
            let index = crate::random::random(world).range(0, comp.infection_warnings.len() as i32);
            let text = loc(world, &comp.infection_warnings[index as usize], &[]);
            world.popup_entity_for(&text, uid, uid, PopupType::Small);
        }
        let multiplier = if world.is_mob_critical(uid) {
            comp.crit_damage_multiplier
        } else {
            1.0
        };
        let damage = comp.damage.scale(multiplier);
        world.change_damage(uid, &damage, true, false, None);
    }
    let mut zombies: Vec<Entity> = world
        .query_filtered::<Entity, (
            bevy_ecs::query::With<Zombie>,
            bevy_ecs::query::With<crate::damage::Damageable>,
            bevy_ecs::query::With<MobStateComponent>,
        )>()
        .iter(world)
        .collect();
    zombies.sort();
    for uid in zombies {
        let Some(comp) = world.get::<Zombie>(uid).cloned() else {
            continue;
        };
        if comp.next_tick + 1.0 > time {
            continue;
        }
        if let Some(mut c) = world.get_mut::<Zombie>(uid) {
            c.next_tick = time;
        }
        if world.is_mob_dead(uid) {
            continue;
        }
        let multiplier = if world.is_mob_critical(uid) {
            comp.passive_healing_crit_multiplier
        } else {
            1.0
        };
        let healing = comp.passive_healing.scale(multiplier);
        world.change_damage(uid, &healing, true, false, None);
    }
}

/// Заразить (`CauseZombieInfection`).
#[derive(Debug)]
pub struct CauseZombieInfection;

impl EffectKind for CauseZombieInfection {
    fn apply(&self, world: &mut World, target: Entity, _: f32, _: Option<Entity>) {
        if world.get::<MobStateComponent>(target).is_none()
            || world.get::<ZombieImmune>(target).is_some()
            || world.get::<IncurableZombie>(target).is_some()
        {
            return;
        }
        infect(world, target);
    }
}

/// Вылечить заражение, с прививкой — навсегда (`CureZombieInfection`).
#[derive(Debug)]
pub struct CureZombieInfection {
    pub innoculate: bool,
}

impl EffectKind for CureZombieInfection {
    fn apply(&self, world: &mut World, target: Entity, _: f32, _: Option<Entity>) {
        if world.get::<MobStateComponent>(target).is_none()
            || world.get::<IncurableZombie>(target).is_some()
        {
            return;
        }
        world.remove_comp::<ZombifyOnDeath>(target);
        world.remove_comp::<PendingZombie>(target);
        if self.innoculate {
            world.ensure_comp::<ZombieImmune>(target);
        }
    }
}

pub(super) fn register(world: &mut World) {
    world.register_effect("CauseZombieInfection", |_| {
        Some(Arc::new(CauseZombieInfection))
    });
    world.register_effect("CureZombieInfection", |node| {
        Some(Arc::new(CureZombieInfection {
            innoculate: flag(node, "innoculate").unwrap_or(false),
        }))
    });
}

pub(super) fn install(world: &mut World) {
    world.add_game_systems(Update, update);
    world.subscribe::<Zombie, MeleeHit>(on_melee_hit);
    world.subscribe::<Zombie, RefreshMovementSpeedModifiers>(|world, entity, event| {
        if let Some(debuff) = world
            .get::<Zombie>(entity)
            .map(|z| z.zombie_movement_speed_debuff)
        {
            event.modify_speed(debuff, debuff);
        }
    });
    world.subscribe::<Zombie, RefreshNameModifiers>(|_, _, event| {
        event.add_modifier("zombie-name-prefix", 0, Vec::new());
    });
    // Неизлечимый: действие превращения и долгая отсрочка (`OnPendingMapInit`).
    world.subscribe::<IncurableZombie, MapInit>(|world, entity, _| {
        let Some(proto) = world
            .get::<IncurableZombie>(entity)
            .map(|c| c.zombify_self_action_prototype.clone())
        else {
            return;
        };
        let action = crate::actions::ActionsWorldExt::add_action(world, entity, &proto, None);
        if let Some(mut c) = world.get_mut::<IncurableZombie>(entity) {
            c.action = action;
        }
        if world.get::<Zombie>(entity).is_some() || world.get::<ZombieImmune>(entity).is_some() {
            return;
        }
        world.ensure_comp::<PendingZombie>(entity);
        let (min, max) = world
            .get::<PendingZombie>(entity)
            .map(|p| (p.min_initial_infected_grace, p.max_initial_infected_grace))
            .unwrap_or_default();
        let grace = min + crate::random::random(world).next_f64() * (max - min);
        if let Some(mut p) = world.get_mut::<PendingZombie>(entity) {
            p.grace_period = grace;
        }
    });
    world.subscribe::<PendingZombie, MapInit>(|world, entity, _| {
        if world.is_mob_dead(entity) {
            zombify_entity(world, entity);
            return;
        }
        let time = now(world);
        if let Some(mut c) = world.get_mut::<PendingZombie>(entity) {
            c.next_tick = time + 1.0;
        }
    });
}
