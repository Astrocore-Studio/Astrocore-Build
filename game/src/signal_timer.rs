//! Таймер сигналов (бриг): окно с надписью и временем «мм:сс», запуск кнопкой или сигналом
//! на порт `Trigger`, по запуску — сигнал `Start`, по окончании — `Timer` и звук; повторное
//! нажатие во время отсчёта завершает его сразу. Изменения из окна — только с доступом
//! считывателя таймера. Экран таймера показывает надпись и отсчёт (`text_screen_view.rs`).
//! Образец — `SignalTimerSystem`, `SignalTimerComponent`, `ActiveSignalTimerComponent`,
//! `SharedSignalTimerComponent` SS14 @ 2f4a2aad.
//!
//! Время во внешнем виде (`TextScreenVisuals.ScreenTextTime`, `.TargetTime`) — миллисекунды
//! часов сервера: у значений внешнего вида нет типа времени.

use std::time::Duration;

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{
    ComponentInit, EventWorldExt, GameTime, GameWorldExt, RegistryWorldExt, Update,
};
use astrocore_net::AppearanceWorldExt;
use astrocore_ui::{BoundUiMessage, BoundUiOpened, UiWorldExt, UserInterface};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::device_linking::{self, SignalReceived};

/// Окно таймера (`SignalTimerUiKey.Key`).
pub const SIGNAL_TIMER_UI_KEY: &str = "enum.SignalTimerUiKey.Key";
/// Ключи внешнего вида экрана (`TextScreenVisuals`).
pub const SCREEN_DEFAULT_TEXT: &str = "enum.TextScreenVisuals.DefaultText";
pub const SCREEN_TEXT: &str = "enum.TextScreenVisuals.ScreenText";
pub const SCREEN_TEXT_TIME: &str = "enum.TextScreenVisuals.ScreenTextTime";
pub const SCREEN_TARGET_TIME: &str = "enum.TextScreenVisuals.TargetTime";
pub const SCREEN_COLOR: &str = "enum.TextScreenVisuals.Color";

fn five() -> f64 {
    5.0
}
fn yes() -> bool {
    true
}
fn sixteen() -> usize {
    16
}
fn max_duration() -> f64 {
    3599.0
}
fn timer_port() -> String {
    "Timer".into()
}
fn start_port() -> String {
    "Start".into()
}
fn trigger_port() -> String {
    "Trigger".into()
}

/// Время из данных (`TimeSpan`): секунды числом или `чч:мм:сс`.
pub(crate) fn seconds<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
    let text = String::deserialize(deserializer)?;
    crate::alert_level::parse_time_span(&text)
        .map(|d| d.as_secs_f64())
        .ok_or_else(|| serde::de::Error::custom(format!("не время: {text}")))
}

/// Таймер сигналов (`SignalTimerComponent`). Время — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignalTimer {
    #[serde(default = "five", deserialize_with = "seconds")]
    pub delay: f64,
    #[serde(default = "yes")]
    pub can_edit_label: bool,
    #[serde(default)]
    pub label: String,
    #[serde(default = "sixteen")]
    pub max_length: usize,
    #[serde(default = "timer_port")]
    pub trigger_port: String,
    #[serde(default = "start_port")]
    pub start_port: String,
    #[serde(default = "trigger_port")]
    pub trigger: String,
    #[serde(default)]
    pub done_sound: Option<SoundSpecifier>,
    #[serde(default = "max_duration", deserialize_with = "seconds")]
    pub max_duration: f64,
}

/// Идущий отсчёт (`ActiveSignalTimerComponent`): когда сработает, с.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ActiveSignalTimer {
    pub trigger_time: f64,
}

/// Состояние окна: в SS14 окно читает компоненты таймера.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SignalTimerState {
    pub label: String,
    pub delay: f64,
    pub can_edit_label: bool,
    /// Когда сработает идущий отсчёт, с по часам сервера.
    pub trigger_time: Option<f64>,
}

/// Действия в окне (`SignalTimerTextChangedMessage`, `SignalTimerDelayChangedMessage`,
/// `SignalTimerStartMessage`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SignalTimerMessage {
    TextChanged(String),
    /// Секунды.
    DelayChanged(f64),
    Start,
}

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

/// Миллисекунды для внешнего вида.
pub fn millis(seconds: f64) -> i64 {
    (seconds * 1000.0).round() as i64
}

fn set_label_visuals(world: &mut World, timer: Entity, label: &str) {
    let time = millis(now(world));
    world.set_appearance(timer, SCREEN_DEFAULT_TEXT, label);
    world.set_appearance(timer, SCREEN_TEXT, label);
    world.set_appearance(timer, SCREEN_TEXT_TIME, time);
}

/// Обновить окно (`UpdateUi`).
fn update_ui(world: &mut World, timer: Entity) {
    let open = world
        .get::<UserInterface>(timer)
        .is_some_and(|ui| !ui.actors(SIGNAL_TIMER_UI_KEY).is_empty());
    let Some(component) = world.get::<SignalTimer>(timer).cloned() else {
        return;
    };
    if !open {
        return;
    }
    let state = SignalTimerState {
        label: component.label,
        delay: component.delay,
        can_edit_label: component.can_edit_label,
        trigger_time: world
            .get::<ActiveSignalTimer>(timer)
            .map(|a| a.trigger_time),
    };
    world.set_ui_state(timer, SIGNAL_TIMER_UI_KEY, &state);
}

/// Окончание отсчёта (`Trigger`).
pub fn trigger(world: &mut World, timer: Entity) {
    world.entity_mut(timer).remove::<ActiveSignalTimer>();
    let Some(component) = world.get::<SignalTimer>(timer).cloned() else {
        return;
    };
    if let Some(sound) = &component.done_sound {
        world.play_entity(sound, timer, None);
    }
    device_linking::invoke_port(world, timer, &component.trigger_port);
    update_ui(world, timer);
}

/// Запуск отсчёта (`StartTimer`).
pub fn start_timer(world: &mut World, timer: Entity) {
    let Some(component) = world.get::<SignalTimer>(timer).cloned() else {
        return;
    };
    let trigger_time = now(world) + component.delay;
    world
        .entity_mut(timer)
        .insert(ActiveSignalTimer { trigger_time });
    world.set_appearance(timer, SCREEN_TARGET_TIME, millis(trigger_time));
    world.set_appearance(timer, SCREEN_TEXT, "");
    device_linking::invoke_port(world, timer, &component.start_port);
    // В SS14 окно обновляется по новому состоянию компонента.
    update_ui(world, timer);
}

fn on_message(world: &mut World, timer: Entity, actor: Entity, message: &SignalTimerMessage) {
    // `IsMessageValid`: доступ считывателя таймера.
    if !crate::access::is_allowed(world, actor, timer) {
        return;
    }
    match message {
        SignalTimerMessage::TextChanged(text) => {
            let label = {
                let Some(mut component) = world.get_mut::<SignalTimer>(timer) else {
                    return;
                };
                component.label = text.chars().take(component.max_length).collect();
                component.label.clone()
            };
            set_label_visuals(world, timer, &label);
        }
        SignalTimerMessage::DelayChanged(delay) => {
            let delay = {
                let Some(mut component) = world.get_mut::<SignalTimer>(timer) else {
                    return;
                };
                component.delay = delay.min(component.max_duration);
                component.delay
            };
            // Как в SS14: время цели — сама пауза, не момент по часам.
            world.set_appearance(timer, SCREEN_TARGET_TIME, millis(delay));
        }
        SignalTimerMessage::Start => {
            // Нажатие во время отсчёта завершает его.
            if world.get::<ActiveSignalTimer>(timer).is_some() {
                let time = millis(now(world));
                world.set_appearance(timer, SCREEN_TARGET_TIME, time);
                trigger(world, timer);
            } else {
                start_timer(world, timer);
            }
        }
    }
}

fn update(world: &mut World) {
    let time = now(world);
    let due: Vec<Entity> = world
        .query::<(Entity, &ActiveSignalTimer, &SignalTimer)>()
        .iter(world)
        .filter(|(_, active, _)| active.trigger_time <= time)
        .map(|(e, _, _)| e)
        .collect();
    for timer in due {
        if world.get_entity(timer).is_ok() {
            trigger(world, timer);
        }
    }
}

/// Сколько осталось до срабатывания.
pub fn time_left(world: &World, timer: Entity) -> Option<Duration> {
    let active = world.get::<ActiveSignalTimer>(timer)?;
    Some(Duration::from_secs_f64(
        (active.trigger_time - now(world)).max(0.0),
    ))
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<SignalTimer>();
    world.register_data_component::<ActiveSignalTimer>();
    if !side.is_server() {
        return;
    }
    world.register_ui_message::<SignalTimerMessage>();
    world.subscribe::<SignalTimer, ComponentInit>(|world, timer, _| {
        let Some(component) = world.get::<SignalTimer>(timer).cloned() else {
            return;
        };
        set_label_visuals(world, timer, &component.label);
        device_linking::ensure_sink_ports(world, timer, &[component.trigger.as_str()]);
    });
    world.subscribe::<SignalTimer, BoundUiOpened>(|world, timer, _| update_ui(world, timer));
    world.subscribe::<SignalTimer, BoundUiMessage<SignalTimerMessage>>(|world, timer, event| {
        let actor = event.actor;
        let message = event.message.clone();
        on_message(world, timer, actor, &message);
        update_ui(world, timer);
    });
    world.subscribe::<SignalTimer, SignalReceived>(|world, timer, event| {
        let is_trigger = world
            .get::<SignalTimer>(timer)
            .is_some_and(|t| t.trigger == event.port);
        if is_trigger {
            start_timer(world, timer);
        }
    });
    world.add_game_systems(Update, update);
}

#[cfg(test)]
mod tests;
