//! Встряхивание: глаголом с задержкой (держа в руке, если так задано) — сообщение, звук, по
//! концу событие `ShakeEvent` (газировка шипит сильнее). Открытое и пустое не встряхнуть.
//! Образец — `ShakeableSystem`, `ShakeableComponent`, `ShakeEvent`, `AttemptShakeEvent`,
//! `ShakeDoAfterEvent` SS14 @ 2f4a2aad.

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{EventWorldExt, RegistryWorldExt};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::do_after::{DoAfterArgs, DoAfterDone, DoAfterStart, DoAfterWorldExt};
use crate::examine::loc;
use crate::hands::HandsWorldExt;
use crate::popups::{PopupType, PopupWorldExt};
use crate::verbs::{GetVerbs, Verb, VerbKind};

fn one() -> f64 {
    1.0
}
fn verb_text() -> String {
    "shakeable-verb".into()
}
fn self_message() -> String {
    "shakeable-popup-message-self".into()
}
fn others_message() -> String {
    "shakeable-popup-message-others".into()
}
fn shake_sound() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Items/soda_shake.ogg")
}

/// Можно встряхнуть (`ShakeableComponent`). Время — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shakeable {
    #[serde(default = "one")]
    pub shake_duration: f64,
    #[serde(default)]
    pub require_in_hand: bool,
    #[serde(default = "verb_text")]
    pub shake_verb_text: String,
    #[serde(default = "self_message")]
    pub shake_popup_message_self: String,
    #[serde(default = "others_message")]
    pub shake_popup_message_others: String,
    #[serde(default = "shake_sound")]
    pub shake_sound: SoundSpecifier,
}

/// Встряхнули (`ShakeEvent`). На предмете.
#[derive(Debug, Clone, Copy)]
pub struct ShakeEvent {
    pub shaker: Option<Entity>,
}

/// Можно ли встряхнуть (`AttemptShakeEvent`). На предмете.
#[derive(Debug, Clone, Copy, Default)]
pub struct AttemptShake {
    pub cancelled: bool,
}

/// Конец встряхивания (`ShakeDoAfterEvent`).
#[derive(Debug, Clone, Copy)]
pub struct ShakeDoAfter;

/// Можно ли (`CanShake`).
pub fn can_shake(world: &mut World, entity: Entity, user: Option<Entity>) -> bool {
    let Some(component) = world.get::<Shakeable>(entity).cloned() else {
        return false;
    };
    if let Some(user) = user
        && component.require_in_hand
        && !world.held_items(user).contains(&entity)
    {
        return false;
    }
    let mut attempt = AttemptShake::default();
    world.raise(entity, &mut attempt);
    !attempt.cancelled
}

/// Начать встряхивание (`TryStartShake`).
pub fn try_start_shake(world: &mut World, entity: Entity, user: Entity) -> bool {
    let Some(component) = world.get::<Shakeable>(entity).cloned() else {
        return false;
    };
    if !can_shake(world, entity, Some(user)) {
        return false;
    }
    let mut args = DoAfterArgs::new(
        user,
        component.shake_duration,
        Some(user),
        Some(entity),
        Some(entity),
    );
    args.need_hand = true;
    args.break_on_damage = true;
    args.distance_threshold = Some(1.0);
    args.movement_threshold = 0.01;
    args.break_on_hand_change = component.require_in_hand;
    if matches!(
        world.try_start_do_after(args, ShakeDoAfter),
        DoAfterStart::Refused
    ) {
        return false;
    }
    let user_name = world.entity_arg(user);
    let shakeable_name = world.entity_arg(entity);
    let args = [
        ("user", LocArg::from(user_name)),
        ("shakeable", LocArg::from(shakeable_name)),
    ];
    let own = loc(world, &component.shake_popup_message_self, &args);
    let others = loc(world, &component.shake_popup_message_others, &args);
    world.popup_entity_split(&own, &others, user, user, PopupType::Small);
    world.play_entity(&component.shake_sound, entity, None);
    true
}

/// Встряхнуть (`TryShake`).
pub fn try_shake(world: &mut World, entity: Entity, user: Option<Entity>) -> bool {
    if !can_shake(world, entity, user) {
        return false;
    }
    world.raise(entity, &mut ShakeEvent { shaker: user });
    true
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Shakeable>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<Shakeable, GetVerbs>(|world, entity, event| {
        if event.kind != VerbKind::Other
            || world.get::<crate::hands::Hands>(event.user).is_none()
            || !event.can_access
            || !event.can_interact
        {
            return;
        }
        let user = event.user;
        if !can_shake(world, entity, Some(user)) {
            return;
        }
        let Some(key) = world
            .get::<Shakeable>(entity)
            .map(|s| s.shake_verb_text.clone())
        else {
            return;
        };
        let text = loc(world, &key, &[]);
        event
            .verbs
            .push(Verb::new(VerbKind::Other, text, move |world| {
                try_start_shake(world, entity, user);
            }));
    });
    world.subscribe::<Shakeable, DoAfterDone<ShakeDoAfter>>(|world, entity, event| {
        if event.handled || event.cancelled {
            return;
        }
        let user = event.user;
        try_shake(world, entity, Some(user));
    });
}
