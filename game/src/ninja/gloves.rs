//! Перчатки ниндзя: включаются только ниндзя в костюме; включённые дают способности
//! (компоненты носящему), привязанные к цели — пока цель не выполнена; выключенные —
//! убирают их. Образец — `SharedNinjaGlovesSystem`, `NinjaGlovesSystem` сервера
//! SS14 @ 2f4a2aad.

use astrocore_ecs::EventWorldExt;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{NinjaBatteryChanged, NinjaGloves, NinjaSuit, SpaceNinja};
use super::space_ninja::{assign_gloves, is_ninja, ninja_battery};
use crate::antag_selection::{add_components, remove_components};
use crate::combat::CombatWorldExt;
use crate::examine::{Examined, loc};
use crate::hands::HandsWorldExt;
use crate::interaction::{INTERACTION_RANGE, InteractionWorldExt};
use crate::item_toggle::{ItemToggleActivateAttempt, ItemToggled, is_activated};
use crate::popups::{PopupType, PopupWorldExt};
use crate::toggle_clothing::ToggleClothingCheck;

/// Можно ли применить способность рукой (`AbilityCheck`): не в бою, рука пуста, цель рядом.
pub fn ability_check(world: &mut World, uid: Entity, target: Entity) -> bool {
    !world.is_in_combat_mode(uid)
        && world.active_item(uid).is_none()
        && world.in_range_unobstructed(uid, target, INTERACTION_RANGE)
}

/// Выключить (`DisableGloves`).
fn disable_gloves(world: &mut World, gloves: Entity) {
    let Some(comp) = world.get::<NinjaGloves>(gloves).cloned() else {
        return;
    };
    let Some(user) = comp.user else {
        return;
    };
    if let Some(mut c) = world.get_mut::<NinjaGloves>(gloves) {
        c.user = None;
    }
    for ability in &comp.abilities {
        remove_components(world, user, &ability.components);
    }
}

/// Включить (`EnableGloves`): способности без цели — сразу, с целью — пока она не выполнена.
fn enable_gloves(world: &mut World, gloves: Entity, user: Entity) {
    let Some(comp) = world.get::<NinjaGloves>(gloves).cloned() else {
        return;
    };
    if let Some(mut c) = world.get_mut::<NinjaGloves>(gloves) {
        c.user = Some(user);
    }
    assign_gloves(world, user, Some(gloves));
    for ability in comp.abilities.iter().filter(|a| a.objective.is_none()) {
        add_components(world, user, &ability.components);
    }
    let Some(suit) = world.get::<SpaceNinja>(user).and_then(|n| n.suit) else {
        return;
    };
    let Some(mind) = crate::mind::mind_of(world, user) else {
        return;
    };
    for ability in &comp.abilities {
        let Some(objective_id) = &ability.objective else {
            continue;
        };
        let Some(objective) = crate::objectives::find_objective(world, mind, objective_id) else {
            eprintln!("перчатки ниндзя: у разума нет цели {objective_id}");
            continue;
        };
        if !crate::objectives::is_completed(world, objective, mind) {
            add_components(world, user, &ability.components);
        }
    }
    if let Some(battery) = ninja_battery(world, user) {
        let mut event = NinjaBatteryChanged {
            battery,
            battery_holder: suit,
        };
        world.raise(user, &mut event);
        world.raise(suit, &mut event);
    }
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<NinjaGloves, ToggleClothingCheck>(|world, _, event| {
        if !is_ninja(world, event.user) {
            event.cancelled = true;
        }
    });
    world.subscribe::<NinjaGloves, Examined>(|world, gloves, event| {
        if !event.is_in_details_range {
            return;
        }
        let on = if is_activated(world, gloves) {
            "on"
        } else {
            "off"
        };
        let text = loc(world, &format!("ninja-gloves-examine-{on}"), &[]);
        event.push_markup(text, 0);
    });
    world.subscribe::<NinjaGloves, ItemToggleActivateAttempt>(|world, _, event| {
        let suited = event.user.is_some_and(|u| {
            world
                .get::<SpaceNinja>(u)
                .and_then(|n| n.suit)
                .is_some_and(|s| world.get::<NinjaSuit>(s).is_some())
        });
        if !suited {
            event.cancelled = true;
            event.popup = Some(loc(world, "ninja-gloves-not-wearing-suit", &[]));
        }
    });
    world.subscribe::<NinjaGloves, ItemToggled>(|world, gloves, event| {
        let Some(user) = event
            .user
            .or_else(|| world.get::<NinjaGloves>(gloves).and_then(|g| g.user))
        else {
            return;
        };
        let key = if event.activated {
            "ninja-gloves-on"
        } else {
            "ninja-gloves-off"
        };
        let text = loc(world, key, &[]);
        world.popup_entity_for(&text, user, user, PopupType::Small);
        if event.activated && is_ninja(world, user) {
            enable_gloves(world, gloves, user);
        } else {
            disable_gloves(world, gloves);
        }
    });
}
