//! Наручники: надеть на цель (с задержкой; оглушённому быстрее, послушному — сразу), снять
//! с другого или вырваться самому (дольше), по паре рук на наручники; закованный не берёт,
//! не роняет, не бьёт, не пользуется, не надевает и не снимает с себя, не сопротивляется,
//! когда его тянут; занятые руки — виртуальные предметы; значок «в наручниках» (нажать —
//! вырываться); снять в бою — толкнуть; одноразовые стяжки рвутся. Образец —
//! `SharedCuffableSystem`, `CuffableSystem` сервера и клиента, `CuffableComponent`,
//! `HandcuffComponent` SS14 @ 2f4a2aad. Вид на спрайте — `cuffs_view.rs`.
//!
//! Нет пока: пристёгивания (`Buckle`), снижения задержки снятия (`ModifyUncuffDurationEvent`
//! поднимается, слушателей нет), событий перед заковыванием одежде.

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{ComponentInit, EventWorldExt, RegistryWorldExt};
use astrocore_map::{
    ContainerKind, ContainerWorldExt, EntInsertedIntoContainer, EntRemovedFromContainer,
    SpawnWorldExt, TransformWorldExt,
};
use astrocore_math::Color;
use astrocore_net::NetRegistryWorldExt;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::action_blocker::ActionBlockerWorldExt;
use crate::action_blocker::{
    AttackAttempt, DropAttempt, InteractionAttempt, PickupAttempt, UpdateCanMove, UseAttempt,
    update_can_move,
};
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::alerts::AlertClicked;
use crate::combat::{CombatWorldExt, MeleeHit};
use crate::damage::Rejuvenate;
use crate::do_after::{DoAfterArgs, DoAfterDone, DoAfterStart, DoAfterWorldExt};
use crate::examine::loc;
use crate::hands::{HandCountChanged, Hands, HandsWorldExt};
use crate::interaction::{AfterInteract, InteractionWorldExt};
use crate::inventory::{EquipAttempt, UnequipAttempt};
use crate::popups::{PopupType, PopupWorldExt};
use crate::pulling::{AttemptStopPulling, BeingPulledAttempt, PullStarted, PullStopped};
use crate::verbs::{GetVerbs, Verb, VerbKind};
use crate::virtual_item::{VirtualItemDeleted, VirtualItemWorldExt};

/// Контейнер наручников (имя компонента, как в SS14).
pub const CUFF_CONTAINER: &str = "Cuffable";

fn handcuffed_alert() -> String {
    "Handcuffed".into()
}
fn yes() -> bool {
    true
}

/// Можно заковать (`CuffableComponent`). Поля вида — для клиента (`CuffableComponentState`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cuffable {
    #[serde(default, rename = "currentRSI")]
    pub current_rsi: Option<String>,
    #[serde(default = "yes")]
    pub can_still_interact: bool,
    #[serde(default = "handcuffed_alert")]
    pub cuffed_alert: String,
    /// Скованных рук (по две на наручники).
    #[serde(default)]
    pub cuffed_hand_count: u32,
    /// Вид последних наручников: состояние и цвет.
    #[serde(default)]
    pub icon_state: Option<String>,
    #[serde(default)]
    pub color: Option<Color>,
}

fn three_half() -> f32 {
    3.5
}
fn fifteen() -> f32 {
    15.0
}
fn two() -> f32 {
    2.0
}
fn cuffed_rsi() -> Option<String> {
    Some("Objects/Misc/handcuffs.rsi".into())
}
fn body_icon() -> Option<String> {
    Some("body-overlay".into())
}
fn white() -> Color {
    Color::WHITE
}
fn sound(path: &'static str) -> impl Fn() -> SoundSpecifier {
    move || SoundSpecifier::path(path)
}
fn start_cuff() -> SoundSpecifier {
    sound("/Audio/Items/Handcuffs/cuff_start.ogg")()
}
fn end_cuff() -> SoundSpecifier {
    sound("/Audio/Items/Handcuffs/cuff_end.ogg")()
}
fn start_breakout() -> SoundSpecifier {
    sound("/Audio/Items/Handcuffs/cuff_breakout_start.ogg")()
}
fn start_uncuff() -> SoundSpecifier {
    sound("/Audio/Items/Handcuffs/cuff_takeoff_start.ogg")()
}
fn end_uncuff() -> SoundSpecifier {
    sound("/Audio/Items/Handcuffs/cuff_takeoff_end.ogg")()
}

/// Наручники (`HandcuffComponent`). Времена — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Handcuff {
    #[serde(default = "three_half")]
    pub cuff_time: f32,
    #[serde(default = "three_half")]
    pub uncuff_time: f32,
    #[serde(default = "fifteen")]
    pub breakout_time: f32,
    #[serde(default = "two")]
    pub stun_bonus: f32,
    #[serde(default)]
    pub break_on_remove: bool,
    #[serde(default)]
    pub broken_prototype: Option<String>,
    #[serde(default)]
    pub removing: bool,
    #[serde(default)]
    pub used: bool,
    #[serde(default = "cuffed_rsi", rename = "cuffedRSI")]
    pub cuffed_rsi: Option<String>,
    #[serde(default = "body_icon")]
    pub body_icon_state: Option<String>,
    #[serde(default = "white")]
    pub color: Color,
    #[serde(default = "start_cuff")]
    pub start_cuff_sound: SoundSpecifier,
    #[serde(default = "end_cuff")]
    pub end_cuff_sound: SoundSpecifier,
    #[serde(default = "start_breakout")]
    pub start_breakout_sound: SoundSpecifier,
    #[serde(default = "start_uncuff")]
    pub start_uncuff_sound: SoundSpecifier,
    #[serde(default = "end_uncuff")]
    pub end_uncuff_sound: SoundSpecifier,
}

/// Можно ли снять (`UncuffAttemptEvent`). На снимающем и широковещательно.
#[derive(Debug, Clone, Copy)]
pub struct UncuffAttempt {
    pub user: Entity,
    pub target: Entity,
    pub cancelled: bool,
}

/// Время снятия (`ModifyUncuffDurationEvent`). На снимающем.
#[derive(Debug, Clone, Copy)]
pub struct ModifyUncuffDuration {
    pub user: Entity,
    pub target: Entity,
    pub duration: f32,
}

/// Обездвижен ли — заковать быстрее (`CheckIncapacitatedCuffEvent`). На цели.
#[derive(Debug, Clone, Copy, Default)]
pub struct CheckIncapacitatedCuff {
    pub incapacitated: bool,
}

/// Закован или раскован (`CuffedStateChangeEvent`). На цели.
#[derive(Debug, Clone, Copy, Default)]
pub struct CuffedStateChange;

/// Перед заковыванием (`BeforeTargetHandcuffedEvent`) и после (`TargetHandcuffedEvent`).
#[derive(Debug, Clone, Copy)]
pub struct TargetHandcuffed {
    pub user: Entity,
    pub before: bool,
}

/// Надеть наручники (`AddCuffDoAfterEvent`).
#[derive(Debug, Clone, Copy, Default)]
pub struct AddCuffDoAfter;

/// Снять наручники (`UnCuffDoAfterEvent`).
#[derive(Debug, Clone, Copy, Default)]
pub struct UnCuffDoAfter;

fn name(world: &World, entity: Entity) -> String {
    astrocore_loc::EntityNameWorldExt::entity_name(world, entity)
}

fn popup_self(world: &mut World, key: &str, args: &[(&str, astrocore_loc::LocArg)], to: Entity) {
    let text = loc(world, key, args);
    world.popup_entity_for(&text, to, to, PopupType::Small);
}

/// Остальным рядом, кроме цели и действующего.
fn popup_observers(world: &mut World, text: &str, target: Entity, user: Entity) {
    let Some(at) = world.map_coordinates(target) else {
        return;
    };
    for session in crate::popups::sessions_seeing(world, at) {
        let attached = world
            .get::<astrocore_net::Session>(session)
            .and_then(|s| s.attached);
        if attached == Some(target) || attached == Some(user) {
            continue;
        }
        crate::popups::popup_entity_to_session(world, text, target, session, PopupType::Small);
    }
}

/// Наручники на сущности (`TryGetAllCuffs`), по порядку надевания.
pub fn cuffs_of(world: &World, uid: Entity) -> Vec<Entity> {
    world
        .container(uid, CUFF_CONTAINER)
        .map(|c| c.entities().to_vec())
        .unwrap_or_default()
}

fn hand_count(world: &World, uid: Entity) -> u32 {
    world.get::<Hands>(uid).map_or(0, |h| h.hands.len() as u32)
}

/// Скованных рук (`CuffedHandCount`).
pub fn cuffed_hand_count(world: &World, uid: Entity) -> u32 {
    cuffs_of(world, uid).len() as u32 * 2
}

/// Закован ли (`IsCuffed`).
pub fn is_cuffed(world: &World, target: Entity, require_fully: bool) -> bool {
    if world.get::<Cuffable>(target).is_none() || world.get::<Hands>(target).is_none() {
        return false;
    }
    let cuffed = cuffed_hand_count(world, target);
    cuffed > 0 && !(require_fully && hand_count(world, target) > cuffed)
}

/// Пересчитать: может ли действовать, значок, вид (`UpdateCuffState`).
pub fn update_cuff_state(world: &mut World, uid: Entity) {
    let cuffed = cuffed_hand_count(world, uid);
    let last = cuffs_of(world, uid).last().copied();
    let (rsi, state, color) =
        last.and_then(|c| world.get::<Handcuff>(c).cloned())
            .map_or((None, None, None), |h| {
                (
                    h.cuffed_rsi,
                    Some(format!(
                        "{}-{cuffed}",
                        h.body_icon_state.unwrap_or_default()
                    )),
                    Some(h.color),
                )
            });
    let can_interact = world.get::<Hands>(uid).is_some() && hand_count(world, uid) > cuffed;
    let Some(mut component) = world.get_mut::<Cuffable>(uid) else {
        return;
    };
    component.cuffed_hand_count = cuffed;
    component.current_rsi = rsi;
    component.icon_state = state;
    component.color = color;
    if component.can_still_interact == can_interact {
        return;
    }
    component.can_still_interact = can_interact;
    let alert = component.cuffed_alert.clone();
    update_can_move(world, uid);
    if can_interact {
        crate::alerts::clear_alert(world, uid, &alert);
    } else {
        crate::alerts::show_alert(world, uid, &alert, None);
    }
    world.raise(uid, &mut CuffedStateChange);
}

/// Освободить руки и занять две виртуальными предметами (`UpdateHeldItems`).
fn update_held_items(world: &mut World, uid: Entity, handcuff: Entity) {
    let mut free = 0;
    for hand in world.hands_in_order(uid) {
        if world.held_item(uid, &hand).is_none() {
            free += 1;
            continue;
        }
        world.try_drop(uid, &hand, None, false);
        free += 1;
        if free == 2 {
            break;
        }
    }
    for _ in 0..2 {
        world.try_spawn_virtual_item_in_hand(handcuff, uid);
    }
}

/// Надеть сразу (`TryAddNewCuffs`).
pub fn try_add_new_cuffs(
    world: &mut World,
    target: Entity,
    user: Entity,
    handcuff: Entity,
) -> bool {
    if world.get::<Cuffable>(target).is_none() || world.get::<Handcuff>(handcuff).is_none() {
        return false;
    }
    if !world.in_range_unobstructed(handcuff, target, crate::interaction::INTERACTION_RANGE) {
        return false;
    }
    if world.get::<Hands>(target).is_some()
        && hand_count(world, target) <= cuffed_hand_count(world, target)
    {
        return false;
    }
    world.raise(target, &mut TargetHandcuffed { user, before: true });
    if let Some(hand) = world.hand_holding(user, handcuff) {
        world.try_drop(user, &hand, None, true);
    }
    if world
        .insert_into_container(handcuff, target, CUFF_CONTAINER)
        .is_err()
    {
        return false;
    }
    world.raise(
        target,
        &mut TargetHandcuffed {
            user,
            before: false,
        },
    );
    update_held_items(world, target, handcuff);
    true
}

/// Начать заковывать (`TryCuffing`).
pub fn try_cuffing(world: &mut World, user: Entity, target: Entity, handcuff: Entity) -> bool {
    let Some(component) = world.get::<Handcuff>(handcuff).cloned() else {
        return false;
    };
    if world.get::<Cuffable>(target).is_none() {
        return false;
    }
    let target_name = name(world, target);
    if world.get::<Hands>(target).is_none() {
        popup_self(
            world,
            "handcuff-component-target-has-no-hands-error",
            &[("targetName", target_name.into())],
            user,
        );
        return true;
    }
    if cuffed_hand_count(world, target) >= hand_count(world, target) {
        popup_self(
            world,
            "handcuff-component-target-has-no-free-hands-error",
            &[("targetName", target_name.into())],
            user,
        );
        return true;
    }
    let can_drop = world
        .hand_holding(user, handcuff)
        .is_none_or(|hand| world.can_drop_held(user, &hand, true));
    if !can_drop {
        popup_self(
            world,
            "handcuff-component-cannot-drop-cuffs",
            &[("target", target_name.into())],
            user,
        );
        return false;
    }
    let mut time = component.cuff_time;
    let mut stun = CheckIncapacitatedCuff::default();
    world.raise(target, &mut stun);
    if stun.incapacitated {
        time = (time - component.stun_bonus).max(0.1);
    }
    if world.get::<crate::melee::DisarmProne>(target).is_some() {
        time = 0.0;
    }
    let mut args = DoAfterArgs::new(
        user,
        f64::from(time),
        Some(target),
        Some(handcuff),
        Some(handcuff),
    );
    args.break_on_move = true;
    args.break_on_damage = true;
    args.need_hand = true;
    args.distance_threshold = Some(1.0);
    if matches!(
        world.try_start_do_after(args, AddCuffDoAfter),
        DoAfterStart::Refused
    ) {
        return true;
    }
    let user_name = name(world, user);
    let target_arg = astrocore_loc::EntityNameWorldExt::entity_arg(world, target);
    let key = if user == target {
        "handcuff-component-start-cuffing-self-observer"
    } else {
        "handcuff-component-start-cuffing-observer"
    };
    let text = loc(
        world,
        key,
        &[
            ("user", user_name.clone().into()),
            ("target", target_arg.into()),
        ],
    );
    popup_observers(world, &text, target, user);
    if target == user {
        popup_self(world, "handcuff-component-target-self", &[], user);
    } else {
        popup_self(
            world,
            "handcuff-component-start-cuffing-target-message",
            &[("targetName", target_name.into())],
            user,
        );
        popup_self(
            world,
            "handcuff-component-start-cuffing-by-other-message",
            &[("otherName", user_name.into())],
            target,
        );
    }
    world.play_entity(&component.start_cuff_sound, handcuff, None);
    true
}

fn on_add_cuff(world: &mut World, handcuff: Entity, event: &mut DoAfterDone<AddCuffDoAfter>) {
    let user = event.user;
    let Some(target) = event.target.filter(|t| world.get::<Cuffable>(*t).is_some()) else {
        return;
    };
    if event.handled {
        return;
    }
    event.handled = true;
    let user_name = name(world, user);
    let target_name = name(world, target);
    if !event.cancelled && try_add_new_cuffs(world, target, user, handcuff) {
        let sound = world.get_mut::<Handcuff>(handcuff).map(|mut h| {
            h.used = true;
            h.end_cuff_sound.clone()
        });
        if let Some(sound) = sound {
            world.play_entity(&sound, handcuff, None);
        }
        let key = if user == target {
            "handcuff-component-cuff-self-observer-success-message"
        } else {
            "handcuff-component-cuff-observer-success-message"
        };
        let target_arg = astrocore_loc::EntityNameWorldExt::entity_arg(world, target);
        let text = loc(
            world,
            key,
            &[
                ("user", user_name.clone().into()),
                ("target", target_arg.into()),
            ],
        );
        popup_observers(world, &text, target, user);
        if target == user {
            popup_self(
                world,
                "handcuff-component-cuff-self-success-message",
                &[],
                user,
            );
            add_admin_log(
                world,
                LogType::Action,
                LogImpact::Medium,
                &format!("{user_name} has cuffed himself"),
                &[],
                &[],
            );
        } else {
            popup_self(
                world,
                "handcuff-component-cuff-other-success-message",
                &[("otherName", target_name.clone().into())],
                user,
            );
            popup_self(
                world,
                "handcuff-component-cuff-by-other-success-message",
                &[("otherName", user_name.clone().into())],
                target,
            );
            add_admin_log(
                world,
                LogType::Action,
                LogImpact::High,
                &format!("{user_name} has cuffed {target_name}"),
                &[],
                &[],
            );
        }
    } else if target == user {
        popup_self(
            world,
            "handcuff-component-cuff-interrupt-self-message",
            &[],
            user,
        );
    } else {
        popup_self(
            world,
            "handcuff-component-cuff-interrupt-message",
            &[("targetName", target_name.into())],
            user,
        );
        popup_self(
            world,
            "handcuff-component-cuff-interrupt-other-message",
            &[
                ("otherName", user_name.clone().into()),
                ("otherEnt", user_name.into()),
            ],
            target,
        );
    }
}

/// Попытка снять (`OnUncuffAttempt`): нужно мочь действовать (себе — как будто руки свободны).
fn on_uncuff_attempt(world: &mut World, event: &mut UncuffAttempt) {
    if event.cancelled {
        return;
    }
    if world.get_entity(event.user).is_err() {
        event.cancelled = true;
        return;
    }
    if event.user == event.target {
        if world.get::<Cuffable>(event.user).is_none() {
            return;
        }
        if let Some(mut cuffable) = world.get_mut::<Cuffable>(event.user) {
            cuffable.can_still_interact = true;
        }
        if !world.can_interact(event.user, Some(event.user)) {
            event.cancelled = true;
        }
        if let Some(mut cuffable) = world.get_mut::<Cuffable>(event.user) {
            cuffable.can_still_interact = false;
        }
    } else if !world.can_interact(event.user, Some(event.target)) {
        event.cancelled = true;
    }
    if event.cancelled {
        let text = loc(world, "cuffable-component-cannot-interact-message", &[]);
        world.popup_entity_for(&text, event.target, event.user, PopupType::Small);
    }
}

/// Начать снимать последние наручники (`TryUncuff`).
pub fn try_uncuff(world: &mut World, target: Entity, user: Entity) {
    let Some(cuff) = cuffs_of(world, target).last().copied() else {
        return;
    };
    let Some(component) = world.get::<Handcuff>(cuff).cloned() else {
        return;
    };
    let is_owner = user == target;
    let mut attempt = UncuffAttempt {
        user,
        target,
        cancelled: false,
    };
    world.raise_and_broadcast(user, &mut attempt);
    if attempt.cancelled {
        return;
    }
    if !is_owner
        && !world.in_range_unobstructed(user, target, crate::interaction::INTERACTION_RANGE)
    {
        popup_self(
            world,
            "cuffable-component-cannot-remove-cuffs-too-far-message",
            &[],
            user,
        );
        return;
    }
    let mut duration = ModifyUncuffDuration {
        user,
        target,
        duration: if is_owner {
            component.breakout_time
        } else {
            component.uncuff_time
        },
    };
    world.raise(user, &mut duration);
    // Как в SS14: вырываться можно только наручниками с паузой использования.
    if is_owner
        && !crate::use_delay::try_reset_delay(world, cuff, true, crate::use_delay::DEFAULT_ID)
    {
        return;
    }
    let mut args = DoAfterArgs::new(
        user,
        f64::from(duration.duration),
        Some(target),
        Some(cuff),
        Some(target),
    );
    args.break_on_move = true;
    args.break_on_damage = true;
    args.need_hand = true;
    args.require_can_interact = false;
    args.distance_threshold = Some(1.0);
    if matches!(
        world.try_start_do_after(args, UnCuffDoAfter),
        DoAfterStart::Refused
    ) {
        return;
    }
    let user_name = name(world, user);
    let target_name = name(world, target);
    add_admin_log(
        world,
        LogType::Action,
        LogImpact::High,
        &format!("{user_name} is trying to uncuff {target_name}"),
        &[],
        &[],
    );
    let key = if is_owner {
        "cuffable-component-start-uncuffing-self-observer"
    } else {
        "cuffable-component-start-uncuffing-observer"
    };
    let target_arg = astrocore_loc::EntityNameWorldExt::entity_arg(world, target);
    let text = loc(
        world,
        key,
        &[
            ("user", user_name.clone().into()),
            ("target", target_arg.into()),
        ],
    );
    popup_observers(world, &text, target, user);
    if is_owner {
        popup_self(world, "cuffable-component-start-uncuffing-self", &[], user);
    } else {
        popup_self(
            world,
            "cuffable-component-start-uncuffing-target-message",
            &[("targetName", target_name.into())],
            user,
        );
        popup_self(
            world,
            "cuffable-component-start-uncuffing-by-other-message",
            &[("otherName", user_name.into())],
            target,
        );
    }
    let sound = if is_owner {
        component.start_breakout_sound
    } else {
        component.start_uncuff_sound
    };
    world.play_entity(&sound, target, None);
}

/// Снять наручники (`Uncuff`).
pub fn uncuff(world: &mut World, target: Entity, user: Option<Entity>, cuffs: Entity) {
    if world.get::<Cuffable>(target).is_none() {
        return;
    }
    let Some(component) = world.get::<Handcuff>(cuffs).cloned() else {
        return;
    };
    if !component.used || component.removing || world.get_entity(target).is_err() {
        return;
    }
    if let Some(user) = user {
        let mut attempt = UncuffAttempt {
            user,
            target,
            cancelled: false,
        };
        world.raise_and_broadcast(user, &mut attempt);
        if attempt.cancelled {
            return;
        }
    }
    if let Some(mut handcuff) = world.get_mut::<Handcuff>(cuffs) {
        handcuff.removing = true;
        handcuff.used = false;
    }
    world.play_entity(&component.end_uncuff_sound, target, None);
    let _ = world.remove_from_container(cuffs, None);
    if component.break_on_remove {
        let at = world.coordinates(cuffs);
        astrocore_ecs::LifecycleWorldExt::queue_delete(world, cuffs);
        if let (Some(proto), Some(at)) = (&component.broken_prototype, at)
            && let Ok(trash) = world.spawn_attached(proto, at)
        {
            world.pickup_or_drop(user, trash);
        }
    } else {
        world.pickup_or_drop(user, cuffs);
    }
    // Снял в бою — толкнул.
    let mut shoved = false;
    if let Some(user) = user
        && user != target
        && world.is_in_combat_mode(user)
    {
        let mut disarmed = crate::melee::Disarmed {
            target,
            source: user,
            push_probability: 1.0,
            popup_prefix: String::new(),
            is_stunned: false,
            handled: false,
        };
        world.raise(target, &mut disarmed);
        shoved = true;
    }
    let remaining = cuffed_hand_count(world, target);
    if let Some(user) = user {
        let user_name = name(world, user);
        if remaining == 0 {
            if shoved {
                popup_self(
                    world,
                    "cuffable-component-remove-cuffs-push-success-message",
                    &[("otherName", user_name.clone().into())],
                    user,
                );
            } else {
                popup_self(
                    world,
                    "cuffable-component-remove-cuffs-success-message",
                    &[],
                    user,
                );
            }
            if target != user {
                popup_self(
                    world,
                    "cuffable-component-remove-cuffs-by-other-success-message",
                    &[("otherName", user_name.clone().into())],
                    target,
                );
                let target_name = name(world, target);
                add_admin_log(
                    world,
                    LogType::Action,
                    LogImpact::High,
                    &format!("{user_name} has successfully uncuffed {target_name}"),
                    &[],
                    &[],
                );
            } else {
                add_admin_log(
                    world,
                    LogType::Action,
                    LogImpact::High,
                    &format!("{user_name} has successfully uncuffed themselves"),
                    &[],
                    &[],
                );
            }
        } else if user != target {
            popup_self(
                world,
                "cuffable-component-remove-cuffs-partial-success-message",
                &[
                    ("cuffedHandCount", remaining.into()),
                    ("otherName", user_name.clone().into()),
                ],
                user,
            );
            popup_self(
                world,
                "cuffable-component-remove-cuffs-by-other-partial-success-message",
                &[
                    ("otherName", user_name.into()),
                    ("cuffedHandCount", remaining.into()),
                ],
                target,
            );
        } else {
            popup_self(
                world,
                "cuffable-component-remove-cuffs-partial-success-message",
                &[("cuffedHandCount", remaining.into())],
                user,
            );
        }
    }
    if let Some(mut handcuff) = world.get_mut::<Handcuff>(cuffs) {
        handcuff.removing = false;
    }
}

fn can_still_interact(world: &World, uid: Entity) -> bool {
    world
        .get::<Cuffable>(uid)
        .is_none_or(|c| c.can_still_interact)
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Cuffable>();
    world.register_net_serde::<Cuffable>();
    world.register_data_component::<Handcuff>();
    world.register_net_serde::<Handcuff>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<Cuffable, ComponentInit>(|world, uid, _| {
        world.ensure_container(uid, CUFF_CONTAINER, ContainerKind::List);
    });
    world.subscribe::<Cuffable, Rejuvenate>(|world, uid, _| {
        world.empty_container(uid, CUFF_CONTAINER);
    });
    world.subscribe::<Cuffable, EntRemovedFromContainer>(|world, uid, event| {
        if &*event.container != CUFF_CONTAINER {
            return;
        }
        let cuffs = event.entity;
        world.delete_in_hands_matching(uid, cuffs);
        update_cuff_state(world, uid);
    });
    world.subscribe::<Cuffable, EntInsertedIntoContainer>(|world, uid, event| {
        if &*event.container == CUFF_CONTAINER {
            update_cuff_state(world, uid);
        }
    });
    world.subscribe::<Cuffable, HandCountChanged>(|world, uid, _| {
        let hands = hand_count(world, uid);
        let mut changed = false;
        while cuffed_hand_count(world, uid) > hands && cuffed_hand_count(world, uid) > 0 {
            let Some(last) = cuffs_of(world, uid).last().copied() else {
                break;
            };
            if world.remove_from_container(last, None).is_err() {
                break;
            }
            changed = true;
        }
        if changed {
            update_cuff_state(world, uid);
        }
    });
    world.subscribe_broadcast::<UncuffAttempt>(on_uncuff_attempt);
    world.subscribe::<Cuffable, BeingPulledAttempt>(|world, uid, event| {
        let pulled = crate::pulling::PullingWorldExt::is_pulled(world, uid);
        if pulled && !can_still_interact(world, uid) {
            event.cancelled = true;
        }
    });
    world.subscribe::<Cuffable, AttemptStopPulling>(|world, uid, event| {
        if event.user == Some(uid) && !can_still_interact(world, uid) {
            event.cancelled = true;
        }
    });
    world.subscribe::<Cuffable, PullStarted>(|world, uid, _| {
        if !can_still_interact(world, uid) {
            update_can_move(world, uid);
        }
    });
    world.subscribe::<Cuffable, PullStopped>(|world, uid, _| {
        if !can_still_interact(world, uid) {
            update_can_move(world, uid);
        }
    });
    // Тянут закованного — сам не идёт.
    world.subscribe::<Cuffable, UpdateCanMove>(|world, uid, event| {
        if !can_still_interact(world, uid) && crate::pulling::PullingWorldExt::is_pulled(world, uid)
        {
            event.cancelled = true;
        }
    });
    world.subscribe::<Cuffable, AlertClicked>(|world, uid, event| {
        if event.handled || event.event != "RemoveCuffsAlertEvent" {
            return;
        }
        try_uncuff(world, uid, uid);
        event.handled = true;
    });
    world.subscribe::<Cuffable, GetVerbs>(|world, uid, event| {
        if event.kind != VerbKind::Other
            || !event.can_access
            || cuffed_hand_count(world, uid) == 0
            || world.get::<Hands>(event.user).is_none()
            || (event.user != event.target && !event.can_interact)
        {
            return;
        }
        let user = event.user;
        let mut verb = Verb::new(
            VerbKind::Other,
            loc(world, "uncuff-verb-get-data-text", &[]),
            move |world| try_uncuff(world, uid, user),
        );
        verb.do_contact_interaction = Some(true);
        event.verbs.push(verb);
    });
    world.subscribe::<Cuffable, DoAfterDone<UnCuffDoAfter>>(|world, _, event| {
        let (Some(target), Some(used)) = (event.target, event.used) else {
            return;
        };
        if event.handled {
            return;
        }
        event.handled = true;
        let user = event.user;
        if !event.cancelled {
            uncuff(world, target, Some(user), used);
        } else {
            popup_self(
                world,
                "cuffable-component-remove-cuffs-fail-message",
                &[],
                user,
            );
        }
    });
    // Закованный не действует.
    world.subscribe::<Cuffable, DropAttempt>(|world, uid, event| {
        if !can_still_interact(world, uid) {
            event.cancelled = true;
        }
    });
    world.subscribe::<Cuffable, PickupAttempt>(|world, uid, event| {
        if !can_still_interact(world, uid) {
            event.cancelled = true;
        }
    });
    world.subscribe::<Cuffable, AttackAttempt>(|world, uid, event| {
        if !can_still_interact(world, uid) {
            event.cancelled = true;
        }
    });
    world.subscribe::<Cuffable, UseAttempt>(|world, uid, event| {
        if !can_still_interact(world, uid) {
            event.cancelled = true;
        }
    });
    world.subscribe::<Cuffable, InteractionAttempt>(|world, uid, event| {
        if !can_still_interact(world, uid) {
            event.cancelled = true;
        }
    });
    world.subscribe::<Cuffable, EquipAttempt>(|world, uid, event| {
        if event.user == uid && !can_still_interact(world, uid) {
            event.cancelled = true;
        }
    });
    world.subscribe::<Cuffable, UnequipAttempt>(|world, uid, event| {
        if event.user == uid && !can_still_interact(world, uid) {
            event.cancelled = true;
        }
    });
    // Наручники.
    world.subscribe::<Handcuff, AfterInteract>(|world, cuffs, event| {
        let Some(target) = event.target else {
            return;
        };
        if !event.can_reach {
            popup_self(
                world,
                "handcuff-component-too-far-away-error",
                &[],
                event.user,
            );
            return;
        }
        event.handled = try_cuffing(world, event.user, target, cuffs);
    });
    world.subscribe::<Handcuff, MeleeHit>(|world, cuffs, event| {
        let Some(&target) = event.hit_entities.first() else {
            return;
        };
        try_cuffing(world, event.user, target, cuffs);
        event.handled = true;
    });
    world.subscribe::<Handcuff, DoAfterDone<AddCuffDoAfter>>(on_add_cuff);
    world.subscribe::<Handcuff, VirtualItemDeleted>(|world, cuffs, event| {
        let user = event.user;
        uncuff(world, user, None, cuffs);
    });
}

#[cfg(test)]
mod tests;
