//! Закрытые ёмкости, еда и напитки: открыть рукой (использованием в руке, глаголом или
//! щелчком, если так задано), закрыть, если закрывается; закрытое не переливается, не
//! разливается, им не бьют с брызгами и его не едят; открытое не запереть. Образец —
//! `OpenableComponent`, `OpenableSystem` SS14 @ 2f4a2aad.
//! Открытое не встряхнуть и не сделать шипучее.

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{ComponentInit, EventWorldExt, RegistryWorldExt};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_net::{AppearanceWorldExt, NetRegistryWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::combat::MeleeHit;
use crate::examine::{Examined, loc};
use crate::interaction::{ActivateInWorld, AfterInteract, UseInHand};
use crate::lock::LockToggleAttempt;
use crate::popups::{PopupType, PopupWorldExt};
use crate::solution_transfer::SolutionTransferAttempt;
use crate::verbs::{GetVerbs, Verb, VerbKind};

/// Ключ внешнего вида (`OpenableVisuals.Opened`).
pub const OPENABLE_VISUALS: &str = "enum.OpenableVisuals.Opened";

fn yes() -> bool {
    true
}

fn examine_text() -> String {
    "openable-component-on-examine-is-opened".into()
}

fn closed_popup() -> String {
    "openable-component-try-use-closed".into()
}

fn open_verb_text() -> String {
    "openable-component-verb-open".into()
}

fn close_verb_text() -> String {
    "openable-component-verb-close".into()
}

fn open_sound() -> Option<SoundSpecifier> {
    Some(SoundSpecifier::collection("canOpenSounds"))
}

/// Открываемое (`OpenableComponent`). Сетевой компонент.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Openable {
    #[serde(default)]
    pub opened: bool,
    #[serde(default = "yes")]
    pub openable_by_hand: bool,
    #[serde(default)]
    pub open_on_activate: bool,
    #[serde(default = "examine_text")]
    pub examine_text: String,
    #[serde(default = "closed_popup")]
    pub closed_popup: String,
    #[serde(default = "open_verb_text")]
    pub open_verb_text: String,
    #[serde(default = "close_verb_text")]
    pub close_verb_text: String,
    #[serde(default = "open_sound")]
    pub sound: Option<SoundSpecifier>,
    #[serde(default)]
    pub closeable: bool,
    #[serde(default)]
    pub close_sound: Option<SoundSpecifier>,
}

/// Открыли (`OpenableOpenedEvent`).
#[derive(Debug, Clone, Copy)]
pub struct OpenableOpened {
    pub user: Option<Entity>,
}

/// Закрыли (`OpenableClosedEvent`).
#[derive(Debug, Clone, Copy)]
pub struct OpenableClosed {
    pub user: Option<Entity>,
}

/// Перед открытием (`OpenableOpenAttemptEvent`).
#[derive(Debug, Clone, Copy)]
pub struct OpenableOpenAttempt {
    pub user: Option<Entity>,
    pub cancelled: bool,
}

/// Закрыто ли, без сообщения (`IsClosed` без `user`).
pub fn closed(world: &World, entity: Entity) -> bool {
    world.get::<Openable>(entity).is_some_and(|o| !o.opened)
}

/// Закрыто ли (`IsClosed`): без компонента — открыто. С `user` — сообщение ему.
pub fn is_closed(world: &mut World, entity: Entity, user: Option<Entity>) -> bool {
    let Some(openable) = world.get::<Openable>(entity) else {
        return false;
    };
    if openable.opened {
        return false;
    }
    if let Some(user) = user {
        let key = openable.closed_popup.clone();
        let owner = world.entity_arg(entity);
        let text = loc(world, &key, &[("owner", LocArg::from(owner))]);
        world.popup_entity_for(&text, user, user, PopupType::Small);
    }
    true
}

fn update_appearance(world: &mut World, entity: Entity) {
    let Some(opened) = world.get::<Openable>(entity).map(|o| o.opened) else {
        return;
    };
    world.set_appearance(entity, OPENABLE_VISUALS, opened);
}

/// Открыть или закрыть без проверок (`SetOpen`).
pub fn set_open(world: &mut World, entity: Entity, opened: bool, user: Option<Entity>) {
    {
        let Some(mut openable) = world.get_mut::<Openable>(entity) else {
            return;
        };
        if openable.opened == opened {
            return;
        }
        openable.opened = opened;
    }
    if opened {
        world.raise(entity, &mut OpenableOpened { user });
    } else {
        world.raise(entity, &mut OpenableClosed { user });
    }
    update_appearance(world, entity);
}

/// Открыть со звуком (`TryOpen`).
pub fn try_open(world: &mut World, entity: Entity, user: Option<Entity>) -> bool {
    let Some(openable) = world.get::<Openable>(entity).cloned() else {
        return false;
    };
    if openable.opened || crate::lock::is_locked(world, entity) {
        return false;
    }
    let mut attempt = OpenableOpenAttempt {
        user,
        cancelled: false,
    };
    world.raise(entity, &mut attempt);
    if attempt.cancelled {
        return false;
    }
    set_open(world, entity, true, user);
    if let Some(sound) = &openable.sound {
        world.play_entity(sound, entity, None);
    }
    true
}

/// Закрыть со звуком (`TryClose`).
pub fn try_close(world: &mut World, entity: Entity, user: Option<Entity>) -> bool {
    let Some(openable) = world.get::<Openable>(entity).cloned() else {
        return false;
    };
    if !openable.opened || !openable.closeable {
        return false;
    }
    set_open(world, entity, false, user);
    if let Some(sound) = &openable.close_sound {
        world.play_entity(sound, entity, None);
    }
    true
}

/// Открыть закрытое или закрыть открытое закрываемое (`TryToggle`).
pub fn try_toggle(world: &mut World, entity: Entity, user: Option<Entity>) -> bool {
    let Some(openable) = world.get::<Openable>(entity) else {
        return false;
    };
    if openable.opened && openable.closeable {
        return try_close(world, entity, user);
    }
    try_open(world, entity, user)
}

fn add_verbs(world: &mut World, entity: Entity, event: &mut GetVerbs) {
    if event.kind != VerbKind::Alternative
        || world.get::<crate::hands::Hands>(event.user).is_none()
        || !event.can_access
        || !event.can_interact
        || crate::lock::is_locked(world, entity)
    {
        return;
    }
    let Some(openable) = world.get::<Openable>(entity).cloned() else {
        return;
    };
    let user = event.user;
    let mut verb = if openable.opened {
        if !openable.closeable {
            return;
        }
        let text = loc(world, &openable.close_verb_text, &[]);
        let mut verb = Verb::new(VerbKind::Alternative, text, move |world| {
            try_close(world, entity, Some(user));
        });
        verb.icon = Some("/Textures/Interface/VerbIcons/close.svg.192dpi.png".into());
        verb
    } else {
        let text = loc(world, &openable.open_verb_text, &[]);
        let mut verb = Verb::new(VerbKind::Alternative, text, move |world| {
            try_open(world, entity, Some(user));
        });
        verb.icon = Some("/Textures/Interface/VerbIcons/open.svg.192dpi.png".into());
        verb
    };
    verb.priority = 3;
    event.verbs.push(verb);
}

fn opened(world: &World, entity: Entity) -> bool {
    world.get::<Openable>(entity).is_some_and(|o| o.opened)
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Openable>();
    world.register_net_serde::<Openable>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<Openable, ComponentInit>(|world, entity, _| {
        update_appearance(world, entity);
    });
    world.subscribe::<Openable, UseInHand>(|world, entity, event| {
        if event.handled
            || !world
                .get::<Openable>(entity)
                .is_some_and(|o| o.openable_by_hand)
        {
            return;
        }
        event.handled = try_open(world, entity, Some(event.user));
    });
    world.subscribe::<Openable, ActivateInWorld>(|world, entity, event| {
        if event.handled
            || !world
                .get::<Openable>(entity)
                .is_some_and(|o| o.open_on_activate)
        {
            return;
        }
        event.handled = try_toggle(world, entity, Some(event.user));
    });
    world.subscribe::<Openable, Examined>(|world, entity, event| {
        let Some(openable) = world.get::<Openable>(entity).cloned() else {
            return;
        };
        if !openable.opened || !event.is_in_details_range {
            return;
        }
        let text = loc(world, &openable.examine_text, &[]);
        event.push_markup(text, 0);
    });
    // Закрытым не брызгают и не переливают.
    world.subscribe::<Openable, MeleeHit>(|world, entity, event| {
        event.handled = !opened(world, entity);
    });
    world.subscribe::<Openable, AfterInteract>(|world, entity, event| {
        event.handled = !opened(world, entity);
    });
    world.subscribe::<Openable, GetVerbs>(add_verbs);
    world.subscribe::<Openable, SolutionTransferAttempt>(|world, entity, event| {
        let Some(openable) = world.get::<Openable>(entity).cloned() else {
            return;
        };
        if openable.opened {
            return;
        }
        let owner = world.entity_arg(entity);
        event.cancel_reason = Some(loc(
            world,
            &openable.closed_popup,
            &[("owner", LocArg::from(owner))],
        ));
    });
    world.subscribe::<Openable, crate::shakeable::AttemptShake>(|world, entity, event| {
        if opened(world, entity) {
            event.cancelled = true;
        }
    });
    world.subscribe::<Openable, crate::pressurized_solution::AttemptAddFizziness>(
        |world, entity, event| {
            if opened(world, entity) {
                event.cancelled = true;
            }
        },
    );
    world.subscribe::<Openable, LockToggleAttempt>(|world, entity, event| {
        if opened(world, entity) {
            event.cancelled = true;
        }
    });
}

#[cfg(test)]
mod tests;
