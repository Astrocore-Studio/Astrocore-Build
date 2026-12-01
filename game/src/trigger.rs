//! Спусковые механизмы: «спуск» сущности по ключу (`trigger`, `timer` …) поднимает событие, на
//! которое отзываются эффекты с подходящим ключом. Спуск — использованием в руке, «использовать»
//! (E), касанием, приземлением, при появлении, сигналом на порт, по таймеру (с выбором задержки глаголом, писком,
//! случайной задержкой, повтором) и от разрушения (`TriggerBehavior`, `TimerStartBehavior`).
//! Эффекты: удалить, создать сущность, звук, взрыв, сообщение, урон, сигнал на порт. Образец —
//! `TriggerSystem` (`.Timer`, `.Interaction`, `.Collide`, `.Spawn`, `.Signal`), `XOnTriggerSystem`,
//! `TriggerOnLandSystem`, `EmitSoundOnTriggerSystem`, `ExplodeOnTriggerSystem`,
//! `PopupOnTriggerSystem`, `DamageOnTriggerSystem`, компоненты `Content.Shared/Trigger` SS14 @
//! 2f4a2aad. Вспышка — `flash.rs`.
//!
//! Нет пока: спуска голосом, близостью, по шагу, остальных эффектов (их много — по
//! мере систем, которые они трогают).

use std::time::Duration;

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{
    EventWorldExt, GameTime, GameWorldExt, LifecycleWorldExt, MapInit, RegistryWorldExt, Update,
};
use astrocore_map::{SpawnWorldExt, TransformWorldExt};
use astrocore_net::{AppearanceWorldExt, NetRegistryWorldExt};
use astrocore_physics::StartCollide;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Deserializer, Serialize};

use crate::Side;
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::damage::{DamageSpecifier, DamageableWorldExt};
use crate::examine::{Examined, loc};
use crate::interaction::{ActivateInWorld, UseInHand};
use crate::popups::{PopupType, PopupWorldExt};
use crate::verbs::{GetVerbs, Verb, VerbKind};

/// Ключ по умолчанию (`DefaultTriggerKey`).
pub const DEFAULT_TRIGGER_KEY: &str = "trigger";
/// Вид таймера (`TriggerVisuals.VisualState`): `Primed`, `Unprimed`.
pub const TRIGGER_VISUALS: &str = "enum.TriggerVisuals.VisualState";

/// Спуск (`TriggerEvent`). На сущности.
#[derive(Debug, Clone)]
pub struct Trigger {
    pub user: Option<Entity>,
    pub key: Option<String>,
    pub handled: bool,
}

/// Можно ли спустить (`AttemptTriggerEvent`). На сущности.
#[derive(Debug, Clone)]
pub struct AttemptTrigger {
    pub user: Option<Entity>,
    pub key: Option<String>,
    pub cancelled: bool,
}

/// Таймер пошёл (`ActiveTimerTriggerEvent`). На сущности.
#[derive(Debug, Clone, Copy)]
pub struct ActiveTimerTriggered {
    pub user: Option<Entity>,
}

/// Спустить (`Trigger`); `true` — кто-то отозвался.
pub fn trigger(world: &mut World, uid: Entity, user: Option<Entity>, key: Option<&str>) -> bool {
    let mut attempt = AttemptTrigger {
        user,
        key: key.map(str::to_owned),
        cancelled: false,
    };
    world.raise(uid, &mut attempt);
    if attempt.cancelled {
        return false;
    }
    let mut event = Trigger {
        user,
        key: key.map(str::to_owned),
        handled: false,
    };
    world.raise_and_broadcast(uid, &mut event);
    event.handled
}

fn default_key() -> Option<String> {
    Some(DEFAULT_TRIGGER_KEY.into())
}
fn default_keys() -> Vec<String> {
    vec![DEFAULT_TRIGGER_KEY.into()]
}
fn yes() -> bool {
    true
}

/// Ключи эффекта и на кого он (`BaseXOnTriggerComponent`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EffectKeys {
    #[serde(default = "default_keys")]
    pub keys_in: Vec<String>,
    #[serde(default)]
    pub target_user: bool,
}

impl Default for EffectKeys {
    fn default() -> Self {
        Self {
            keys_in: default_keys(),
            target_user: false,
        }
    }
}

impl EffectKeys {
    /// Цель эффекта, если ключ подходит (`XOnTriggerSystem.OnTrigger`).
    pub(crate) fn target(&self, owner: Entity, event: &Trigger) -> Option<Entity> {
        if event
            .key
            .as_ref()
            .is_some_and(|k| !self.keys_in.contains(k))
        {
            return None;
        }
        if self.target_user {
            event.user
        } else {
            Some(owner)
        }
    }
}

/// Секунды из данных: `5` или `5.5`.
fn seconds<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Duration, D::Error> {
    let value = f64::deserialize(deserializer)?;
    Ok(Duration::from_secs_f64(value.max(0.0)))
}
fn seconds_list<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<Duration>, D::Error> {
    let values = Vec::<f64>::deserialize(deserializer)?;
    Ok(values
        .into_iter()
        .map(|v| Duration::from_secs_f64(v.max(0.0)))
        .collect())
}
fn optional_seconds<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Duration>, D::Error> {
    let value = Option::<f64>::deserialize(deserializer)?;
    Ok(value.map(|v| Duration::from_secs_f64(v.max(0.0))))
}
fn serialize_seconds<S: serde::Serializer>(value: &Duration, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_f64(value.as_secs_f64())
}
fn serialize_seconds_list<S: serde::Serializer>(
    value: &[Duration],
    s: S,
) -> Result<S::Ok, S::Error> {
    value
        .iter()
        .map(Duration::as_secs_f64)
        .collect::<Vec<_>>()
        .serialize(s)
}
fn serialize_optional_seconds<S: serde::Serializer>(
    value: &Option<Duration>,
    s: S,
) -> Result<S::Ok, S::Error> {
    value.map(|v| v.as_secs_f64()).serialize(s)
}
fn one_second() -> Duration {
    Duration::from_secs(1)
}
fn timer_key() -> Option<String> {
    Some("timer".into())
}
fn timer_popup() -> Option<String> {
    Some("timer-trigger-activated".into())
}

/// Таймер (`TimerTriggerComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimerTrigger {
    #[serde(default = "default_keys")]
    pub keys_in: Vec<String>,
    #[serde(default = "timer_key")]
    pub key_out: Option<String>,
    #[serde(
        default = "one_second",
        deserialize_with = "seconds",
        serialize_with = "serialize_seconds"
    )]
    pub delay: Duration,
    #[serde(
        default,
        deserialize_with = "seconds_list",
        serialize_with = "serialize_seconds_list"
    )]
    pub delay_options: Vec<Duration>,
    /// Время спуска, с.
    #[serde(default)]
    pub next_trigger: f64,
    #[serde(default)]
    pub next_beep: f64,
    #[serde(
        default,
        deserialize_with = "optional_seconds",
        serialize_with = "serialize_optional_seconds"
    )]
    pub initial_beep_delay: Option<Duration>,
    #[serde(
        default = "one_second",
        deserialize_with = "seconds",
        serialize_with = "serialize_seconds"
    )]
    pub beep_interval: Duration,
    #[serde(skip)]
    pub user: Option<Entity>,
    #[serde(default)]
    pub beep_sound: Option<SoundSpecifier>,
    #[serde(default = "yes")]
    pub examinable: bool,
    #[serde(default = "timer_popup")]
    pub popup: Option<String>,
}

/// Таймер идёт (`ActiveTimerTriggerComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq)]
pub struct ActiveTimerTrigger;

/// Случайная задержка таймера (`RandomTimerTriggerComponent`).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RandomTimerTrigger {
    #[serde(default)]
    pub min: f32,
    #[serde(default)]
    pub max: f32,
}

/// Спуск каждые `delay` (`RepeatingTriggerComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepeatingTrigger {
    #[serde(default = "default_key")]
    pub key_out: Option<String>,
    #[serde(
        default = "one_second",
        deserialize_with = "seconds",
        serialize_with = "serialize_seconds"
    )]
    pub delay: Duration,
    #[serde(default)]
    pub next_trigger: f64,
}

/// Спуск источника (`BaseTriggerOnXComponent`): чем и с каким ключом.
macro_rules! trigger_on {
    ($(#[$doc:meta])* $name:ident { $($field:ident : $ty:ty = $default:expr),* $(,)? }) => {
        $(#[$doc])*
        #[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase", default)]
        pub struct $name {
            pub key_out: Option<String>,
            $(pub $field: $ty,)*
        }

        impl Default for $name {
            fn default() -> Self {
                Self {
                    key_out: default_key(),
                    $($field: $default,)*
                }
            }
        }
    };
}

trigger_on!(
    /// Спуск использованием в руке (`TriggerOnUseComponent`).
    TriggerOnUse {}
);
trigger_on!(
    /// Спуск «использовать» (`TriggerOnActivateComponent`).
    TriggerOnActivate { require_complex: bool = true }
);
trigger_on!(
    /// Спуск приземлением (`TriggerOnLandComponent`).
    TriggerOnLand {}
);
trigger_on!(
    /// Спуск при появлении (`TriggerOnSpawnComponent`).
    TriggerOnSpawn {}
);
trigger_on!(
    /// Спуск действием импланта (`TriggerOnActivateImplantComponent`).
    TriggerOnActivateImplant {}
);
/// Спуск касанием фикстуры (`TriggerOnCollideComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TriggerOnCollide {
    #[serde(default = "default_key")]
    pub key_out: Option<String>,
    #[serde(rename = "fixtureID")]
    pub fixture_id: String,
    #[serde(default = "yes")]
    pub ignore_other_non_hard: bool,
    #[serde(default)]
    pub max_triggers: Option<i32>,
}

fn trigger_port() -> String {
    "Trigger".into()
}

/// Спуск сигналом на порт (`TriggerOnSignalComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TriggerOnSignal {
    #[serde(default = "default_key")]
    pub key_out: Option<String>,
    #[serde(default = "trigger_port")]
    pub port: String,
}

/// Сигнал на выход по спуску (`SignalOnTriggerComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignalOnTrigger {
    #[serde(flatten)]
    pub keys: EffectKeys,
    #[serde(default = "trigger_port")]
    pub port: String,
}

/// Удалить (`DeleteOnTriggerComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DeleteOnTrigger {
    #[serde(flatten)]
    pub keys: EffectKeys,
}

/// Создать сущность (`SpawnOnTriggerComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpawnOnTrigger {
    #[serde(flatten)]
    pub keys: EffectKeys,
    pub proto: String,
    #[serde(default)]
    pub use_map_coords: bool,
    #[serde(default)]
    pub predicted: bool,
}

/// Звук (`EmitSoundOnTriggerComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmitSoundOnTrigger {
    #[serde(flatten)]
    pub keys: EffectKeys,
    pub sound: Option<SoundSpecifier>,
    /// Звучит на месте, а не следует за сущностью.
    #[serde(default)]
    pub positional: bool,
    #[serde(default)]
    pub predicted: bool,
}

/// Взорвать взрывчатку (`ExplodeOnTriggerComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ExplodeOnTrigger {
    #[serde(flatten)]
    pub keys: EffectKeys,
}

/// Сообщение (`PopupOnTriggerComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PopupOnTrigger {
    #[serde(flatten)]
    pub keys: EffectKeys,
    pub text: String,
    #[serde(default)]
    pub other_text: Option<String>,
    #[serde(default)]
    pub popup_type: PopupType,
    #[serde(default = "yes")]
    pub user_is_recipient: bool,
    #[serde(default)]
    pub quiet: bool,
    #[serde(default = "yes")]
    pub predicted: bool,
}

/// Урон (`DamageOnTriggerComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DamageOnTrigger {
    #[serde(flatten)]
    pub keys: EffectKeys,
    #[serde(default)]
    pub ignore_resistances: bool,
    pub damage: DamageSpecifier,
}

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

fn set_visual(world: &mut World, uid: Entity, primed: bool) {
    if world.get::<astrocore_net::Appearance>(uid).is_some() {
        world.set_appearance(
            uid,
            TRIGGER_VISUALS,
            if primed { "Primed" } else { "Unprimed" },
        );
    }
}

/// Запустить таймер (`ActivateTimerTrigger`).
pub fn activate_timer_trigger(world: &mut World, uid: Entity, user: Option<Entity>) -> bool {
    let Some(timer) = world.get::<TimerTrigger>(uid).cloned() else {
        return false;
    };
    if world.get::<ActiveTimerTrigger>(uid).is_some() {
        return false;
    }
    let delay = timer.delay.as_secs_f64();
    let name = astrocore_loc::EntityNameWorldExt::entity_name(world, uid);
    let text = match user {
        Some(user) => {
            let user_name = astrocore_loc::EntityNameWorldExt::entity_name(world, user);
            format!("{user_name} started a {delay} second timer trigger on entity {name}")
        }
        None => format!("{delay} second timer trigger started on entity {name}"),
    };
    add_admin_log(world, LogType::Trigger, LogImpact::Low, &text, &[], &[]);
    if let Some(popup) = &timer.popup {
        let device = astrocore_loc::EntityNameWorldExt::entity_arg(world, uid);
        let text = loc(world, popup, &[("device", device.into())]);
        match user {
            Some(user) => world.popup_entity_for(&text, uid, user, PopupType::Small),
            None => world.popup_entity(&text, uid, PopupType::Small),
        }
    }
    world.entity_mut(uid).insert(ActiveTimerTrigger);
    let time = now(world);
    if let Some(mut timer) = world.get_mut::<TimerTrigger>(uid) {
        timer.next_trigger = time + delay;
        let beep = timer.initial_beep_delay.unwrap_or(timer.beep_interval);
        timer.next_beep = time + beep.as_secs_f64();
        timer.user = user;
    }
    world.raise(uid, &mut ActiveTimerTriggered { user });
    set_visual(world, uid, true);
    true
}

/// Остановить таймер (`StopTimerTrigger`).
pub fn stop_timer_trigger(world: &mut World, uid: Entity) -> bool {
    if world.get::<ActiveTimerTrigger>(uid).is_none() {
        return false;
    }
    world.entity_mut(uid).remove::<ActiveTimerTrigger>();
    set_visual(world, uid, false);
    let name = astrocore_loc::EntityNameWorldExt::entity_name(world, uid);
    add_admin_log(
        world,
        LogType::Trigger,
        LogImpact::Low,
        &format!("A timer trigger was stopped before triggering on entity {name}"),
        &[],
        &[],
    );
    true
}

/// Сколько осталось (`GetRemainingTime`).
pub fn remaining_time(world: &World, uid: Entity) -> Option<f64> {
    world.get::<ActiveTimerTrigger>(uid)?;
    Some(world.get::<TimerTrigger>(uid)?.next_trigger - now(world))
}

fn update_timers(world: &mut World) {
    let time = now(world);
    let active: Vec<Entity> = world
        .query_filtered::<Entity, (
            bevy_ecs::query::With<ActiveTimerTrigger>,
            bevy_ecs::query::With<TimerTrigger>,
        )>()
        .iter(world)
        .collect();
    for uid in active {
        let Some(timer) = world.get::<TimerTrigger>(uid).cloned() else {
            continue;
        };
        if let Some(sound) = &timer.beep_sound
            && timer.next_beep <= time
        {
            world.play_entity(sound, uid, None);
            if let Some(mut timer) = world.get_mut::<TimerTrigger>(uid) {
                timer.next_beep += timer.beep_interval.as_secs_f64();
            }
        }
        if timer.next_trigger <= time {
            let user = timer.user.filter(|u| world.is_alive(*u));
            trigger(world, uid, user, timer.key_out.as_deref());
            if world.is_alive(uid) {
                world.entity_mut(uid).remove::<ActiveTimerTrigger>();
                set_visual(world, uid, false);
            }
        }
    }
    let repeating: Vec<(Entity, Option<String>)> = world
        .query::<(Entity, &RepeatingTrigger)>()
        .iter(world)
        .filter(|(_, r)| r.next_trigger <= time)
        .map(|(e, r)| (e, r.key_out.clone()))
        .collect();
    for (uid, key) in repeating {
        if let Some(mut repeat) = world.get_mut::<RepeatingTrigger>(uid) {
            repeat.next_trigger += repeat.delay.as_secs_f64();
        }
        trigger(world, uid, None, key.as_deref());
    }
}

/// Следующая задержка (`CycleDelay`).
fn cycle_delay(world: &mut World, uid: Entity, user: Option<Entity>) {
    let Some(mut timer) = world.get::<TimerTrigger>(uid).cloned() else {
        return;
    };
    if timer.delay_options.len() <= 1 {
        return;
    }
    timer.delay_options.sort();
    let next = timer
        .delay_options
        .iter()
        .copied()
        .find(|o| *o > timer.delay)
        .unwrap_or(timer.delay_options[0]);
    timer.delay = next;
    world.entity_mut(uid).insert(timer);
    let text = loc(
        world,
        "timer-trigger-popup-set",
        &[("time", next.as_secs_f64().into())],
    );
    match user {
        Some(user) => world.popup_entity_for(&text, uid, user, PopupType::Small),
        None => world.popup_entity(&text, uid, PopupType::Small),
    }
}

fn on_timer_verbs(world: &mut World, uid: Entity, event: &mut GetVerbs) {
    if event.kind != VerbKind::Alternative
        || !event.can_interact
        || !event.can_access
        || world.get::<crate::hands::Hands>(event.user).is_none()
    {
        return;
    }
    let Some(timer) = world.get::<TimerTrigger>(uid).cloned() else {
        return;
    };
    if timer.delay_options.len() <= 1 {
        return;
    }
    let user = event.user;
    let category = Some("verb-categories-timer".to_owned());
    let mut cycle = Verb::new(
        VerbKind::Alternative,
        loc(world, "timer-trigger-verb-cycle", &[]),
        move |world| cycle_delay(world, uid, Some(user)),
    );
    cycle.category = category.clone();
    cycle.priority = 1;
    event.verbs.push(cycle);
    for option in timer.delay_options {
        let seconds = option.as_secs_f64();
        let current = (seconds - timer.delay.as_secs_f64()).abs() < 1e-6;
        let key = if current {
            "timer-trigger-verb-set-current"
        } else {
            "timer-trigger-verb-set"
        };
        let text = loc(world, key, &[("time", seconds.into())]);
        let mut verb = Verb::new(VerbKind::Alternative, text, move |world| {
            if current {
                return;
            }
            if let Some(mut timer) = world.get_mut::<TimerTrigger>(uid) {
                timer.delay = option;
            }
            let text = loc(
                world,
                "timer-trigger-popup-set",
                &[("time", seconds.into())],
            );
            world.popup_entity_for(&text, user, user, PopupType::Small);
        });
        verb.category = category.clone();
        verb.disabled = current;
        verb.priority = -100 * seconds as i32;
        event.verbs.push(verb);
    }
}

fn key_out<C: Component>(
    world: &World,
    uid: Entity,
    get: fn(&C) -> Option<String>,
) -> Option<String> {
    world.get::<C>(uid).and_then(get)
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<TimerTrigger>();
    world.register_net_serde::<TimerTrigger>();
    world.register_data_component::<RandomTimerTrigger>();
    world.register_data_component::<RepeatingTrigger>();
    world.register_data_component::<TriggerOnUse>();
    world.register_data_component::<TriggerOnActivate>();
    world.register_data_component::<TriggerOnLand>();
    world.register_data_component::<TriggerOnSpawn>();
    world.register_data_component::<TriggerOnActivateImplant>();
    world.register_data_component::<TriggerOnCollide>();
    world.register_data_component::<DeleteOnTrigger>();
    world.register_data_component::<SpawnOnTrigger>();
    world.register_data_component::<EmitSoundOnTrigger>();
    world.register_data_component::<ExplodeOnTrigger>();
    world.register_data_component::<PopupOnTrigger>();
    world.register_data_component::<DamageOnTrigger>();
    world.register_data_component::<TriggerOnSignal>();
    world.register_data_component::<SignalOnTrigger>();
    world.subscribe::<TimerTrigger, Examined>(|world, uid, event| {
        let Some(timer) = world.get::<TimerTrigger>(uid).cloned() else {
            return;
        };
        if event.is_in_details_range && timer.examinable {
            let text = loc(
                world,
                "timer-trigger-examine",
                &[("time", timer.delay.as_secs_f64().into())],
            );
            event.push_markup(text, 0);
        }
    });
    if !side.is_server() {
        return;
    }
    // Таймер.
    world.subscribe::<RepeatingTrigger, MapInit>(|world, uid, _| {
        let time = now(world);
        if let Some(mut repeat) = world.get_mut::<RepeatingTrigger>(uid) {
            repeat.next_trigger = time + repeat.delay.as_secs_f64();
        }
    });
    world.subscribe::<RandomTimerTrigger, MapInit>(|world, uid, _| {
        let Some(range) = world.get::<RandomTimerTrigger>(uid).copied() else {
            return;
        };
        let value = range.min + crate::random::random(world).next_f32() * (range.max - range.min);
        if let Some(mut timer) = world.get_mut::<TimerTrigger>(uid) {
            timer.delay = Duration::from_secs_f32(value.max(0.0));
        }
    });
    world.subscribe::<TimerTrigger, Trigger>(|world, uid, event| {
        let keys = world
            .get::<TimerTrigger>(uid)
            .map(|t| t.keys_in.clone())
            .unwrap_or_default();
        if event.key.as_ref().is_some_and(|k| !keys.contains(k)) {
            return;
        }
        let user = event.user;
        event.handled |= activate_timer_trigger(world, uid, user);
    });
    world.subscribe::<TimerTrigger, GetVerbs>(on_timer_verbs);
    world.add_game_systems(Update, update_timers);
    // Источники.
    world.subscribe::<TriggerOnUse, UseInHand>(|world, uid, event| {
        if event.handled {
            return;
        }
        let key = key_out::<TriggerOnUse>(world, uid, |c| c.key_out.clone());
        trigger(world, uid, Some(event.user), key.as_deref());
        event.handled = true;
    });
    world.subscribe::<TriggerOnActivate, ActivateInWorld>(|world, uid, event| {
        let Some(component) = world.get::<TriggerOnActivate>(uid).cloned() else {
            return;
        };
        if event.handled || (component.require_complex && !event.complex) {
            return;
        }
        trigger(world, uid, Some(event.user), component.key_out.as_deref());
        event.handled = true;
    });
    world.subscribe::<TriggerOnLand, crate::throwing::Land>(|world, uid, event| {
        let key = key_out::<TriggerOnLand>(world, uid, |c| c.key_out.clone());
        trigger(world, uid, event.user, key.as_deref());
    });
    world.subscribe::<TriggerOnSpawn, MapInit>(|world, uid, _| {
        let key = key_out::<TriggerOnSpawn>(world, uid, |c| c.key_out.clone());
        trigger(world, uid, None, key.as_deref());
    });
    world.subscribe::<TriggerOnCollide, StartCollide>(|world, uid, event| {
        let Some(component) = world.get::<TriggerOnCollide>(uid).cloned() else {
            return;
        };
        let other_hard = world
            .get::<astrocore_physics::Fixtures>(event.other_entity)
            .and_then(|f| f.fixtures.get(&event.other_fixture))
            .is_some_and(|f| f.hard);
        if event.our_fixture != component.fixture_id
            || (component.ignore_other_non_hard && !other_hard)
            || component.max_triggers.is_some_and(|m| m <= 0)
        {
            return;
        }
        if let Some(max) = component.max_triggers {
            if max - 1 <= 0 {
                world.entity_mut(uid).remove::<TriggerOnCollide>();
            } else if let Some(mut component) = world.get_mut::<TriggerOnCollide>(uid) {
                component.max_triggers = Some(max - 1);
            }
        }
        let other = event.other_entity;
        trigger(world, uid, Some(other), component.key_out.as_deref());
    });
    // Сигналы (`TriggerSystem.Signal`).
    world.subscribe::<TriggerOnSignal, astrocore_ecs::ComponentInit>(|world, uid, _| {
        if let Some(port) = world.get::<TriggerOnSignal>(uid).map(|c| c.port.clone()) {
            crate::device_linking::ensure_sink_ports(world, uid, &[port.as_str()]);
        }
    });
    world.subscribe::<SignalOnTrigger, astrocore_ecs::ComponentInit>(|world, uid, _| {
        if let Some(port) = world.get::<SignalOnTrigger>(uid).map(|c| c.port.clone()) {
            crate::device_linking::ensure_source_ports(world, uid, &[port.as_str()]);
        }
    });
    world.subscribe::<TriggerOnSignal, crate::device_linking::SignalReceived>(
        |world, uid, event| {
            let Some(component) = world.get::<TriggerOnSignal>(uid).cloned() else {
                return;
            };
            if event.port != component.port {
                return;
            }
            let user = event.trigger;
            trigger(world, uid, user, component.key_out.as_deref());
        },
    );
    world.subscribe::<SignalOnTrigger, Trigger>(|world, uid, event| {
        let Some(component) = world.get::<SignalOnTrigger>(uid).cloned() else {
            return;
        };
        if event
            .key
            .as_ref()
            .is_some_and(|k| !component.keys.keys_in.contains(k))
        {
            return;
        }
        crate::device_linking::invoke_port(world, uid, &component.port);
        event.handled = true;
    });
    // Эффекты.
    world.subscribe::<DeleteOnTrigger, Trigger>(|world, uid, event| {
        let Some(target) = world
            .get::<DeleteOnTrigger>(uid)
            .and_then(|c| c.keys.target(uid, event))
        else {
            return;
        };
        world.queue_delete(target);
        event.handled = true;
    });
    world.subscribe::<SpawnOnTrigger, Trigger>(|world, uid, event| {
        let Some(component) = world.get::<SpawnOnTrigger>(uid).cloned() else {
            return;
        };
        let Some(target) = component.keys.target(uid, event) else {
            return;
        };
        if component.use_map_coords {
            if let Some(at) = world.map_coordinates(target) {
                let _ = world.spawn_on_map(&component.proto, at);
            }
        } else if let Some(at) = world.coordinates(target) {
            let _ = world.spawn_attached(&component.proto, at);
        }
    });
    world.subscribe::<EmitSoundOnTrigger, Trigger>(|world, uid, event| {
        let Some(component) = world.get::<EmitSoundOnTrigger>(uid).cloned() else {
            return;
        };
        let (Some(target), Some(sound)) = (component.keys.target(uid, event), component.sound)
        else {
            return;
        };
        if component.positional {
            if let Some(at) = world.map_coordinates(target) {
                world.play_at(&sound, at, None);
            }
        } else {
            world.play_entity(&sound, target, None);
        }
        event.handled = true;
    });
    world.subscribe::<ExplodeOnTrigger, Trigger>(|world, uid, event| {
        let Some(target) = world
            .get::<ExplodeOnTrigger>(uid)
            .and_then(|c| c.keys.target(uid, event))
        else {
            return;
        };
        let user = event.user;
        crate::explosion::trigger_explosive(world, target, user);
        event.handled = true;
    });
    world.subscribe::<PopupOnTrigger, Trigger>(|world, uid, event| {
        let Some(component) = world.get::<PopupOnTrigger>(uid).cloned() else {
            return;
        };
        let Some(target) = component.keys.target(uid, event) else {
            return;
        };
        let user_name = event.user.map_or_else(
            || loc(world, "generic-unknown", &[]),
            |u| astrocore_loc::EntityNameWorldExt::entity_name(world, u),
        );
        let entity = astrocore_loc::EntityNameWorldExt::entity_arg(world, uid);
        let args = [("entity", entity.into()), ("user", user_name.into())];
        let text = loc(world, &component.text, &args);
        let other = loc(
            world,
            component.other_text.as_deref().unwrap_or(&component.text),
            &args,
        );
        let recipient = if component.user_is_recipient {
            event.user
        } else {
            Some(uid)
        };
        let kind = component.popup_type;
        // Без предсказания на сервере все видят «другой» текст (как в SS14).
        if component.quiet {
            if component.predicted {
                if let Some(recipient) = recipient {
                    world.popup_entity_for(&text, target, recipient, kind);
                }
            } else if let Some(user) = event.user {
                world.popup_entity_for(&other, target, user, kind);
            }
        } else if component.predicted
            && let Some(recipient) = recipient
        {
            world.popup_entity_split(&text, &other, target, recipient, kind);
        } else {
            world.popup_entity(&other, target, kind);
        }
    });
    world.subscribe::<DamageOnTrigger, Trigger>(|world, uid, event| {
        let Some(component) = world.get::<DamageOnTrigger>(uid).cloned() else {
            return;
        };
        let Some(target) = component.keys.target(uid, event) else {
            return;
        };
        let dealt = world.change_damage(
            target,
            &component.damage,
            component.ignore_resistances,
            true,
            event.user,
        );
        event.handled |= !dealt.is_empty();
    });
}

#[cfg(test)]
mod tests;
