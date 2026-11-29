//! Замедление от касания: тело на клее, в вязкой луже или в кустах замедляется на среднее
//! множителей всего, чего касается (летящее и невесомое — только если замедлитель их ловит);
//! над скользким замедляет «замедляющая» обувь, если ничто иное не замедляет. Пересчёт — после
//! шага физики для тех, кто вошёл, вышел или у чьих замедлителей сменились множители. Образец —
//! `SpeedModifierContactsSystem`, `SpeedModifierContactsComponent`,
//! `SpeedModifiedByContactComponent` SS14 @ 2f4a2aad.
//!
//! Нет пока: предела замедления (`GetSpeedModifierContactCapEvent`: его ставят ноги и ходули).

use std::collections::BTreeSet;

use astrocore_ecs::{EventWorldExt, GameWorldExt, LifecycleWorldExt, RegistryWorldExt, Update};
use astrocore_movement::MovementSpeedModifier;
use astrocore_physics::{BodyStatus, Broadphase, EndCollide, Physics, StartCollide};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::movement_speed::{RefreshMovementSpeedModifiers, refresh_movement_speed_modifiers};
use crate::whitelist::EntityWhitelist;

fn one() -> f32 {
    1.0
}

/// Замедляет касающихся (`SpeedModifierContactsComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeedModifierContacts {
    #[serde(default = "one")]
    pub walk_speed_modifier: f32,
    #[serde(default = "one")]
    pub sprint_speed_modifier: f32,
    #[serde(default)]
    pub affect_airborne: bool,
    #[serde(default)]
    pub ignore_whitelist: Option<EntityWhitelist>,
}

impl Default for SpeedModifierContacts {
    fn default() -> Self {
        Self {
            walk_speed_modifier: 1.0,
            sprint_speed_modifier: 1.0,
            affect_airborne: false,
            ignore_whitelist: None,
        }
    }
}

/// Замедлено касанием (`SpeedModifiedByContactComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq)]
pub struct SpeedModifiedByContact;

/// Кого пересчитать после шага физики.
#[derive(Resource, Debug, Default)]
struct ToUpdate {
    update: BTreeSet<Entity>,
    remove: BTreeSet<Entity>,
}

fn queue(world: &mut World) -> bevy_ecs::world::Mut<'_, ToUpdate> {
    world.get_resource_or_insert_with(ToUpdate::default)
}

fn contacting(world: &World, uid: Entity) -> Vec<Entity> {
    world
        .get_resource::<Broadphase>()
        .map(|b| b.contacting_entities(uid))
        .unwrap_or_default()
}

/// Отметить замедляемого (`AddModifiedEntity`).
pub fn add_modified_entity(world: &mut World, uid: Entity) {
    if world.get::<MovementSpeedModifier>(uid).is_none() {
        return;
    }
    world.ensure_comp::<SpeedModifiedByContact>(uid);
    queue(world).update.insert(uid);
}

/// Задать множители замедлителя (`ChangeSpeedModifiers`).
pub fn change_speed_modifiers(world: &mut World, uid: Entity, walk: f32, sprint: f32) {
    let Some(mut component) = world.get_mut::<SpeedModifierContacts>(uid) else {
        return;
    };
    component.walk_speed_modifier = walk;
    component.sprint_speed_modifier = sprint;
    let touching = contacting(world, uid);
    queue(world).update.extend(touching);
}

/// Снять замедлитель (`OnShutdown`): касающиеся пересчитываются.
pub fn remove_speed_modifier_contacts(world: &mut World, uid: Entity) {
    if world.get::<SpeedModifierContacts>(uid).is_none() {
        return;
    }
    world.remove_comp::<SpeedModifierContacts>(uid);
    let touching = contacting(world, uid);
    queue(world).update.extend(touching);
}

fn on_refresh(world: &mut World, uid: Entity, event: &mut RefreshMovementSpeedModifiers) {
    let Some(physics) = world.get::<Physics>(uid) else {
        return;
    };
    let airborne =
        physics.body_status == BodyStatus::InAir || crate::gravity::is_weightless(world, uid);
    let (mut walk, mut sprint, mut entries) = (0.0f32, 0.0f32, 0u32);
    let mut remove = true;
    for other in contacting(world, uid) {
        let mut modified = false;
        if let Some(slow) = world.get::<SpeedModifierContacts>(other).cloned() {
            if slow
                .ignore_whitelist
                .as_ref()
                .is_some_and(|w| w.is_valid(world, uid))
            {
                continue;
            }
            if airborne && !slow.affect_airborne {
                continue;
            }
            walk += slow.walk_speed_modifier;
            sprint += slow.sprint_speed_modifier;
            modified = true;
        }
        // Замедлитель важнее обуви над скользким.
        if world.get::<crate::slippery::Slippery>(other).is_some() && !modified {
            let modifier = crate::slippery::slowed_over_slippery_modifier(world, uid);
            if (modifier - 1.0).abs() > f32::EPSILON {
                walk += modifier;
                sprint += modifier;
                modified = true;
            }
        }
        if modified {
            remove = false;
            entries += 1;
        }
    }
    let count = entries as f32;
    if entries > 0 && ((walk - count).abs() > f32::EPSILON || (sprint - count).abs() > f32::EPSILON)
    {
        event.modify_speed(walk / count, sprint / count);
    }
    if remove {
        queue(world).remove.insert(uid);
    }
}

fn update(world: &mut World) {
    let mut pending = std::mem::take(&mut *queue(world));
    pending.remove.clear();
    for uid in std::mem::take(&mut pending.update) {
        if world.get_entity(uid).is_ok() {
            refresh_movement_speed_modifiers(world, uid);
        }
    }
    let removed = std::mem::take(&mut queue(world).remove);
    for uid in removed {
        if world.get_entity(uid).is_ok() {
            world.remove_comp::<SpeedModifiedByContact>(uid);
        }
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<SpeedModifierContacts>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<SpeedModifierContacts, StartCollide>(|world, _, event| {
        add_modified_entity(world, event.other_entity);
    });
    world.subscribe::<SpeedModifierContacts, EndCollide>(|world, _, event| {
        queue(world).update.insert(event.other_entity);
    });
    world.subscribe::<SpeedModifiedByContact, RefreshMovementSpeedModifiers>(on_refresh);
    world.add_game_systems(Update, update);
}

#[cfg(test)]
mod tests;
