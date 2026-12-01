//! Сервер экранов (`ScreenSystem`): текст и таймеры шаттлов в вид экрана.

use std::time::Duration;

use astrocore_ecs::{EventWorldExt, GameTime, RegistryWorldExt};
use astrocore_map::Transform;
use astrocore_net::{AppearanceValue, AppearanceWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::device_network::{DeviceNetwork, DeviceNetworkPacket};
use crate::examine::loc;
use crate::signal_timer::{SCREEN_COLOR, SCREEN_TARGET_TIME, SCREEN_TEXT, SCREEN_TEXT_TIME};

/// Экран (`ScreenComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Screen {}

/// Таймер шаттла для экранов (`ScreenShuttlePayload`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScreenShuttlePayload {
    pub shuttle: Option<Entity>,
    pub source_map: Option<Entity>,
    pub destination_map: Option<Entity>,
    pub shuttle_time: Duration,
    pub source_time: Duration,
    pub destination_time: Duration,
    pub docked: bool,
    pub override_text: Option<String>,
    /// Цвет текста `#rrggbb`.
    pub override_color: Option<String>,
}

/// Текст для экранов (`ScreenTextPayload`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScreenTextPayload {
    pub text: Option<String>,
}

fn now(world: &World) -> Duration {
    world
        .get_resource::<GameTime>()
        .map(GameTime::cur_time)
        .unwrap_or_default()
}

fn millis(time: Duration) -> AppearanceValue {
    AppearanceValue::Int(time.as_millis() as i64)
}

/// Разослать таймер шаттла по его частоте, если у шаттла есть связь.
pub fn send_shuttle_timer(world: &mut World, shuttle: Entity, payload: ScreenShuttlePayload) {
    let Some(frequency) = world
        .get::<DeviceNetwork>(shuttle)
        .map(|net| net.transmit_frequency)
    else {
        return;
    };
    crate::device_network::send_packet(world, shuttle, None, payload, frequency, None);
}

/// Текст на экран (`OnScreenText`): не поверх идущего таймера.
fn on_screen_text(world: &mut World, screen: Entity, text: Option<&str>) {
    let Some(text) = text else {
        return;
    };
    let current = now(world);
    if let Some(AppearanceValue::Int(target)) = world.appearance(screen, SCREEN_TARGET_TIME)
        && Duration::from_millis((*target).max(0) as u64) > current
    {
        return;
    }
    if world
        .get::<Transform>(screen)
        .and_then(Transform::map)
        .is_none()
    {
        return;
    }
    world.set_appearance(screen, SCREEN_TEXT, AppearanceValue::Text(text.to_owned()));
    world.set_appearance(screen, SCREEN_TEXT_TIME, millis(current));
}

/// Таймер шаттла на экран (`OnShuttleTimer`): на шаттле, на карте отправления или прибытия.
fn on_shuttle_timer(world: &mut World, screen: Entity, payload: &ScreenShuttlePayload) {
    let Some(transform) = world.get::<Transform>(screen) else {
        return;
    };
    let (map, grid) = (transform.map(), transform.grid());
    let Some(map) = map else {
        return;
    };
    let shuttle_text = || {
        if payload.docked {
            "shuttle-timer-etd"
        } else {
            "shuttle-timer-eta"
        }
    };
    let (time, key) = if Some(map) == payload.shuttle || grid.is_some() && grid == payload.shuttle {
        (payload.shuttle_time, shuttle_text())
    } else if Some(map) == payload.source_map {
        (payload.source_time, shuttle_text())
    } else if Some(map) == payload.destination_map {
        (payload.destination_time, "shuttle-timer-eta")
    } else {
        return;
    };
    let text = payload
        .override_text
        .clone()
        .unwrap_or_else(|| loc(world, key, &[]));
    let current = now(world);
    world.set_appearance(screen, SCREEN_TARGET_TIME, millis(current + time));
    world.set_appearance(screen, SCREEN_TEXT_TIME, millis(current));
    world.set_appearance(screen, SCREEN_TEXT, AppearanceValue::Text(text));
    if let Some(color) = &payload.override_color {
        world.set_appearance(screen, SCREEN_COLOR, AppearanceValue::Text(color.clone()));
    }
}

pub(super) fn register(world: &mut World) {
    world.register_data_component::<Screen>();
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<Screen, DeviceNetworkPacket<ScreenTextPayload>>(|world, screen, packet| {
        let text = packet.data.text.clone();
        on_screen_text(world, screen, text.as_deref());
    });
    world.subscribe::<Screen, DeviceNetworkPacket<ScreenShuttlePayload>>(
        |world, screen, packet| {
            let payload = packet.data.clone();
            on_shuttle_timer(world, screen, &payload);
        },
    );
}
