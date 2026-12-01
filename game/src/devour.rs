//! Пожирание: действие на цель — лежащее в крите или мёртвое существо глотается в
//! желудок (или исчезает), строение (дверь, стена) разгрызается дольше; съевший
//! предпочитаемую еду лечится реагентом в кровь; желудок вываливается при разрыве тела.
//! Образец — `DevourSystem`, `DevourerComponent` SS14 @ 2f4a2aad.
//!
//! Как в SS14: живую цель съесть нельзя; строение исчезает после разгрызания.

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{ComponentRemove, EventWorldExt, LifecycleWorldExt, MapInit};
use astrocore_map::ContainerWorldExt;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::actions::{ActionEvent, ActionsWorldExt};
use crate::do_after::{DoAfterArgs, DoAfterDone, DoAfterWorldExt};
use crate::examine::loc;
use crate::gibbing::GibbedBeforeDeletion;
use crate::mobs::{MobState, MobStateComponent};
use crate::popups::{PopupType, PopupWorldExt};
use crate::solution::Solution;
use crate::whitelist::EntityWhitelist;

/// Желудок (`DevourerComponent.StomachContainerId`).
pub const STOMACH_CONTAINER: &str = "stomach";
/// Действие пожирания (`DevourActionEvent`).
pub const DEVOUR_EVENT: &str = "DevourActionEvent";

fn quiet(path: &str) -> Option<SoundSpecifier> {
    let mut sound = SoundSpecifier::path(path);
    if let SoundSpecifier::Path { params, .. } = &mut sound {
        params.volume -= 3.0;
    }
    Some(sound)
}

fn mob_state_whitelist() -> Option<EntityWhitelist> {
    Some(EntityWhitelist {
        components: Some(vec!["MobState".into()]),
        ..EntityWhitelist::default()
    })
}

/// Пожиратель (`DevourerComponent`). Времена — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Devourer {
    pub devour_action: String,
    #[serde(skip)]
    pub devour_action_entity: Option<Entity>,
    pub devour_time: f32,
    pub structure_devour_time: f32,
    pub sound_devour: Option<SoundSpecifier>,
    pub sound_structure_devour: Option<SoundSpecifier>,
    pub whitelist: Option<EntityWhitelist>,
    pub stomach_storage_whitelist: Option<EntityWhitelist>,
    pub food_preference_whitelist: Option<EntityWhitelist>,
    pub chemical: String,
    pub heal_rate: f32,
}

impl Default for Devourer {
    fn default() -> Self {
        Self {
            devour_action: "ActionDevour".into(),
            devour_action_entity: None,
            devour_time: 3.0,
            structure_devour_time: 10.0,
            sound_devour: quiet("/Audio/Effects/demon_consume.ogg"),
            sound_structure_devour: quiet("/Audio/Machines/airlock_creaking.ogg"),
            whitelist: mob_state_whitelist(),
            stomach_storage_whitelist: None,
            food_preference_whitelist: None,
            chemical: "Ichor".into(),
            heal_rate: 15.0,
        }
    }
}

/// Пожирание с задержкой (`DevourDoAfterEvent`).
#[derive(Debug, Clone, Copy)]
pub struct DevourDoAfter;

fn passes(world: &World, whitelist: Option<&EntityWhitelist>, target: Entity) -> bool {
    whitelist.is_some_and(|w| w.is_valid(world, target))
}

fn start(world: &mut World, uid: Entity, target: Entity, delay: f32) {
    let mut args = DoAfterArgs::new(uid, f64::from(delay), Some(target), Some(uid), Some(uid));
    args.break_on_move = true;
    world.try_start_do_after(args, DevourDoAfter);
}

/// Действие пожирания (`OnDevourAction`).
fn on_devour_action(world: &mut World, uid: Entity, event: &mut ActionEvent) {
    if event.kind != DEVOUR_EVENT || event.handled {
        return;
    }
    let Some(comp) = world.get::<Devourer>(uid).cloned() else {
        return;
    };
    let Some(target) = event.target else {
        return;
    };
    // Как в SS14: без белого списка — отказ (`IsWhitelistFailOrNull`).
    if !passes(world, comp.whitelist.as_ref(), target) {
        return;
    }
    event.handled = true;
    if let Some(state) = world
        .get::<MobStateComponent>(target)
        .map(|m| m.current_state)
    {
        match state {
            MobState::Critical | MobState::Dead => start(world, uid, target, comp.devour_time),
            _ => {
                let text = loc(world, "devour-action-popup-message-fail-target-alive", &[]);
                world.popup_entity_for(&text, uid, uid, PopupType::Small);
            }
        }
        return;
    }
    let text = loc(world, "devour-action-popup-message-structure", &[]);
    world.popup_entity_for(&text, uid, uid, PopupType::Small);
    if let Some(sound) = &comp.sound_structure_devour {
        world.play_entity(sound, uid, None);
    }
    start(world, uid, target, comp.structure_devour_time);
}

/// Пожирание завершено (`OnDoAfter`).
fn on_do_after(world: &mut World, uid: Entity, event: &mut DoAfterDone<DevourDoAfter>) {
    if event.handled || event.cancelled {
        return;
    }
    let Some(comp) = world.get::<Devourer>(uid).cloned() else {
        return;
    };
    if let Some(target) = event.target {
        // Как в SS14: без списка предпочтений лечит любая еда (`IsWhitelistPassOrNull`).
        let preferred = comp
            .food_preference_whitelist
            .as_ref()
            .is_none_or(|w| w.is_valid(world, target));
        if preferred {
            let ichor = Solution::of(
                &comp.chemical,
                crate::fixed_point::FixedPoint2::from_f32(comp.heal_rate),
            );
            crate::bloodstream::try_add_to_bloodstream(world, uid, &ichor);
        }
        if passes(world, comp.stomach_storage_whitelist.as_ref(), target) {
            let _ = world.insert_into_container(target, uid, STOMACH_CONTAINER);
        } else {
            world.queue_delete(target);
        }
    }
    if let Some(sound) = &comp.sound_devour {
        world.play_entity(sound, uid, None);
    }
}

pub fn install(world: &mut World, side: Side) {
    astrocore_ecs::RegistryWorldExt::register_data_component::<Devourer>(world);
    if !side.is_server() {
        return;
    }
    world.subscribe::<Devourer, MapInit>(|world, uid, _| {
        world.ensure_container(uid, STOMACH_CONTAINER, astrocore_map::ContainerKind::List);
        let Some(proto) = world.get::<Devourer>(uid).map(|d| d.devour_action.clone()) else {
            return;
        };
        let action = world.add_action(uid, &proto, None);
        if let Some(mut d) = world.get_mut::<Devourer>(uid) {
            d.devour_action_entity = action;
        }
    });
    world.subscribe::<Devourer, ComponentRemove>(|world, uid, _| {
        if let Some(action) = world
            .get::<Devourer>(uid)
            .and_then(|d| d.devour_action_entity)
        {
            world.remove_action(uid, action);
        }
    });
    world.subscribe::<Devourer, ActionEvent>(on_devour_action);
    world.subscribe::<Devourer, DoAfterDone<DevourDoAfter>>(on_do_after);
    // Желудок вываливается при разрыве (`OnGibContents`).
    world.subscribe::<Devourer, GibbedBeforeDeletion>(|world, uid, _| {
        if world
            .get::<Devourer>(uid)
            .is_none_or(|d| d.stomach_storage_whitelist.is_none())
        {
            return;
        }
        let contents: Vec<Entity> = world
            .container(uid, STOMACH_CONTAINER)
            .map(|c| c.entities().to_vec())
            .unwrap_or_default();
        for entity in contents {
            let _ = world.remove_from_container(entity, None);
        }
    });
}

#[cfg(test)]
mod tests;
