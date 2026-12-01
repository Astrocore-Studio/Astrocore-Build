//! Липкость: предмет кликом прилепляется к цели (с задержкой или сразу), глаголом —
//! отлепляется обратно в руку. Образец — `StickySystem`, `StickyComponent` SS14 @ 2f4a2aad.
//!
//! Как в SS14: проверка «можно ли прилепить» спрашивается дважды — при начале и при самом
//! прилеплении.
//! Отличие: опустевший контейнер наклеек остаётся (в движке нет снятия контейнера);
//! глагол «отлепить» не проверяет досягаемость до того, к чему прилеплено.

use astrocore_ecs::{EventWorldExt, RegistryWorldExt};
use astrocore_map::{ContainerKind, ContainerWorldExt};
use astrocore_net::AppearanceWorldExt;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::do_after::{DoAfterArgs, DoAfterDone, DoAfterWorldExt};
use crate::examine::loc;
use crate::hands::HandsWorldExt;
use crate::interaction::AfterInteract;
use crate::popups::{PopupType, PopupWorldExt};
use crate::verbs::{GetVerbs, Verb, VerbKind};
use crate::whitelist::EntityWhitelist;

/// Контейнер наклеек на цели (`StickerSlotId`).
pub const STICKER_SLOT: &str = "stickers_container";
/// Вид: прилеплен (`StickyVisuals.IsStuck`).
pub const IS_STUCK_VISUALS: &str = "enum.StickyVisuals.IsStuck";

fn unstick_verb() -> String {
    "comp-sticky-unstick-verb-text".into()
}
fn yes() -> bool {
    true
}

/// Липкий предмет (`StickyComponent`). Задержки — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sticky {
    #[serde(default)]
    pub whitelist: Option<EntityWhitelist>,
    #[serde(default)]
    pub blacklist: Option<EntityWhitelist>,
    #[serde(default)]
    pub stick_delay: f64,
    #[serde(default = "yes")]
    pub can_unstick: bool,
    #[serde(default)]
    pub unstick_delay: f64,
    #[serde(default)]
    pub stick_popup_start: Option<String>,
    #[serde(default)]
    pub stick_popup_success: Option<String>,
    #[serde(default)]
    pub unstick_popup_start: Option<String>,
    #[serde(default)]
    pub unstick_popup_success: Option<String>,
    #[serde(skip)]
    pub stuck_to: Option<Entity>,
    #[serde(default = "unstick_verb")]
    pub verb_text: String,
    #[serde(default)]
    /// Картинка глагола (`SpriteSpecifier`), как в записи.
    pub verb_icon: Option<astrocore_data::DataNode>,
}

/// Можно ли прилепить (`AttemptEntityStickEvent`). На липком.
#[derive(Debug, Clone, Copy)]
pub struct AttemptEntityStick {
    pub target: Entity,
    pub user: Entity,
    pub cancelled: bool,
}

/// Можно ли отлепить (`AttemptEntityUnstickEvent`). На липком.
#[derive(Debug, Clone, Copy)]
pub struct AttemptEntityUnstick {
    pub target: Entity,
    pub user: Entity,
    pub cancelled: bool,
}

/// Прилеплен (`EntityStuckEvent`). На липком.
#[derive(Debug, Clone, Copy)]
pub struct EntityStuck {
    pub target: Entity,
    pub user: Entity,
}

/// Отлеплен (`EntityUnstuckEvent`). На липком.
#[derive(Debug, Clone, Copy)]
pub struct EntityUnstuck {
    pub target: Entity,
    pub user: Entity,
}

/// Прилепить или отлепить с задержкой (`StickyDoAfterEvent`).
#[derive(Debug, Clone, Copy)]
pub struct StickyDoAfter;

fn popup(world: &mut World, user: Entity, key: Option<&str>) {
    if let Some(key) = key {
        let text = loc(world, key, &[]);
        world.popup_entity_for(&text, user, user, PopupType::Small);
    }
}

fn attempt_stick(world: &mut World, uid: Entity, target: Entity, user: Entity) -> bool {
    let mut event = AttemptEntityStick {
        target,
        user,
        cancelled: false,
    };
    world.raise(uid, &mut event);
    !event.cancelled
}

/// Начать прилеплять (`StartSticking`).
pub fn start_sticking(world: &mut World, uid: Entity, target: Entity, user: Entity) -> bool {
    let Some(comp) = world.get::<Sticky>(uid).cloned() else {
        return false;
    };
    if comp
        .whitelist
        .as_ref()
        .is_some_and(|w| !w.is_valid(world, target))
        || comp
            .blacklist
            .as_ref()
            .is_some_and(|b| b.is_valid(world, target))
    {
        return false;
    }
    if !attempt_stick(world, uid, target, user) {
        return false;
    }
    if comp.stick_delay <= 0.0 {
        stick_to_entity(world, uid, target, user);
        return true;
    }
    popup(world, user, comp.stick_popup_start.as_deref());
    let mut args = DoAfterArgs::new(user, comp.stick_delay, Some(target), Some(uid), Some(uid));
    args.break_on_move = true;
    args.need_hand = true;
    world.try_start_do_after(args, StickyDoAfter);
    true
}

/// Прилепить (`StickToEntity`).
pub fn stick_to_entity(world: &mut World, uid: Entity, target: Entity, user: Entity) {
    if !attempt_stick(world, uid, target, user) {
        return;
    }
    world.ensure_container(target, STICKER_SLOT, ContainerKind::List);
    if world
        .insert_into_container(uid, target, STICKER_SLOT)
        .is_err()
    {
        return;
    }
    let success = world
        .get::<Sticky>(uid)
        .and_then(|s| s.stick_popup_success.clone());
    popup(world, user, success.as_deref());
    world.set_appearance(uid, IS_STUCK_VISUALS, true);
    if let Some(mut comp) = world.get_mut::<Sticky>(uid) {
        comp.stuck_to = Some(target);
    }
    world.raise(uid, &mut EntityStuck { target, user });
}

/// Начать отлеплять (`StartUnsticking`).
pub fn start_unsticking(world: &mut World, uid: Entity, user: Entity) {
    let Some(comp) = world.get::<Sticky>(uid).cloned() else {
        return;
    };
    let Some(stuck_to) = comp.stuck_to else {
        return;
    };
    let mut attempt = AttemptEntityUnstick {
        target: stuck_to,
        user,
        cancelled: false,
    };
    world.raise(uid, &mut attempt);
    if attempt.cancelled {
        return;
    }
    if comp.unstick_delay <= 0.0 {
        unstick_from_entity(world, uid, user);
        return;
    }
    popup(world, user, comp.unstick_popup_start.as_deref());
    let mut args = DoAfterArgs::new(user, comp.unstick_delay, Some(stuck_to), None, Some(uid));
    args.break_on_move = true;
    args.need_hand = true;
    world.try_start_do_after(args, StickyDoAfter);
}

/// Отлепить в руку (`UnstickFromEntity`).
pub fn unstick_from_entity(world: &mut World, uid: Entity, user: Entity) {
    let Some(stuck_to) = world.get::<Sticky>(uid).and_then(|s| s.stuck_to) else {
        return;
    };
    let mut attempt = AttemptEntityUnstick {
        target: stuck_to,
        user,
        cancelled: false,
    };
    world.raise(uid, &mut attempt);
    if attempt.cancelled {
        return;
    }
    if world.remove_from_container(uid, None).is_err() {
        return;
    }
    world.pickup_or_drop(Some(user), uid);
    world.set_appearance(uid, IS_STUCK_VISUALS, false);
    let success = world
        .get::<Sticky>(uid)
        .and_then(|s| s.unstick_popup_success.clone());
    popup(world, user, success.as_deref());
    if let Some(mut comp) = world.get_mut::<Sticky>(uid) {
        comp.stuck_to = None;
    }
    world.raise(
        uid,
        &mut EntityUnstuck {
            target: stuck_to,
            user,
        },
    );
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Sticky>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<Sticky, AfterInteract>(|world, uid, event| {
        if event.handled || !event.can_reach {
            return;
        }
        let Some(target) = event.target else {
            return;
        };
        event.handled = start_sticking(world, uid, target, event.user);
    });
    world.subscribe::<Sticky, DoAfterDone<StickyDoAfter>>(|world, uid, event| {
        if event.handled || event.cancelled {
            return;
        }
        let Some(target) = event.target else {
            return;
        };
        if world
            .get::<Sticky>(uid)
            .is_some_and(|s| s.stuck_to.is_none())
        {
            stick_to_entity(world, uid, target, event.user);
        } else {
            unstick_from_entity(world, uid, event.user);
        }
        event.handled = true;
    });
    world.subscribe::<Sticky, GetVerbs>(|world, uid, event| {
        if event.kind != VerbKind::Other {
            return;
        }
        let Some(comp) = world.get::<Sticky>(uid).cloned() else {
            return;
        };
        if comp.stuck_to.is_none() || !comp.can_unstick || !event.can_interact {
            return;
        }
        if world.get::<crate::hands::Hands>(event.user).is_none() {
            return;
        }
        let text = loc(world, &comp.verb_text, &[]);
        let user = event.user;
        let mut verb = Verb::new(VerbKind::Other, text, move |world| {
            start_unsticking(world, uid, user);
        });
        verb.do_contact_interaction = Some(true);
        event.verbs.push(verb);
    });
}

#[cfg(test)]
mod tests;
