//! Сами говорят: раз в 2–6 минут — фразу из набора (реклама автоматов), если есть питание и
//! речь не отключена; после закрытия окна — прощание из набора, если был повод (выдача
//! товара). Образец — `VocalizationSystem`, `VocalizerComponent`,
//! `VocalizerRequiresPowerComponent`, `TryVocalizeEvent`, `VocalizeEvent`,
//! `DatasetVocalizationSystem`, `DatasetVocalizerComponent`, `SpeakOnUIClosedSystem`
//! (сервера и общий), `SpeakOnUIClosedComponent` SS14 @ 2f4a2aad.
//!
//! Как в SS14: первое время речи при появлении — случайный промежуток от нуля игрового
//! времени, а не от текущего; появившееся позже первым же тактом говорит сразу.

use astrocore_ecs::{EventWorldExt, GameTime, GameWorldExt, MapInit, RegistryWorldExt, Update};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_ui::BoundUiClosed;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::chat::{ChatTransmitRange, InGameIcChatType};
use crate::examine::loc;

fn two_minutes() -> f64 {
    120.0
}

fn six_minutes() -> f64 {
    360.0
}

/// Говорит сам время от времени (`VocalizerComponent`). Времена — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Vocalizer {
    #[serde(
        default = "two_minutes",
        deserialize_with = "crate::signal_timer::seconds"
    )]
    pub min_vocalize_interval: f64,
    #[serde(
        default = "six_minutes",
        deserialize_with = "crate::signal_timer::seconds"
    )]
    pub max_vocalize_interval: f64,
    #[serde(default)]
    pub next_vocalize_interval: f64,
    #[serde(default)]
    pub hide_chat: bool,
}

/// Говорит только с питанием (`VocalizerRequiresPowerComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct VocalizerRequiresPower {}

/// Фразы из набора (`DatasetVocalizerComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DatasetVocalizer {
    pub dataset: String,
}

/// Прощание после закрытия окна (`SpeakOnUIClosedComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeakOnUiClosed {
    pub pack: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default = "yes")]
    pub require_flag: bool,
    #[serde(default)]
    pub flag: bool,
}

fn yes() -> bool {
    true
}

/// Что сказать (`TryVocalizeEvent`). На говорящем.
#[derive(Debug, Clone, Default)]
pub struct TryVocalize {
    pub message: Option<String>,
    pub handled: bool,
    pub cancelled: bool,
}

/// Сказать иначе, чем в чат (`VocalizeEvent`). На говорящем.
#[derive(Debug, Clone)]
pub struct Vocalize {
    pub message: String,
    pub handled: bool,
}

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

fn random_interval(world: &mut World, min: f64, max: f64) -> f64 {
    min + (max - min) * crate::random::random(world).next_f64()
}

/// Сказать в чат как речь (`Speak`).
fn speak(world: &mut World, entity: Entity, message: &str, hide_chat: bool) {
    let mut event = Vocalize {
        message: message.to_owned(),
        handled: false,
    };
    world.raise(entity, &mut event);
    if event.handled || !crate::chat::can_speak(world, entity) {
        return;
    }
    let range = if hide_chat {
        ChatTransmitRange::HideChat
    } else {
        ChatTransmitRange::Normal
    };
    crate::chat::try_send_in_game_ic_message(
        world,
        entity,
        message,
        InGameIcChatType::Speak,
        range,
        false,
        None,
        None,
        true,
        false,
    );
}

/// Попробовать сказать (`TrySpeak`).
pub fn try_vocalize(world: &mut World, entity: Entity) {
    let mut event = TryVocalize::default();
    world.raise(entity, &mut event);
    if event.cancelled || !event.handled {
        return;
    }
    let Some(message) = event.message else {
        return;
    };
    let hide = world.get::<Vocalizer>(entity).is_some_and(|v| v.hide_chat);
    speak(world, entity, &message, hide);
}

/// Пора ли говорить (`Update`).
fn update(world: &mut World) {
    let time = now(world);
    let speakers: Vec<(Entity, Vocalizer)> = world
        .query::<(Entity, &Vocalizer)>()
        .iter(world)
        .filter(|(_, v)| time >= v.next_vocalize_interval)
        .map(|(e, v)| (e, v.clone()))
        .collect();
    for (entity, vocalizer) in speakers {
        let interval = random_interval(
            world,
            vocalizer.min_vocalize_interval,
            vocalizer.max_vocalize_interval,
        );
        let mut next = vocalizer.next_vocalize_interval + interval;
        // Не говорить без остановки, если время сильно отстало.
        if next < time {
            next = time + interval;
        }
        if let Some(mut stored) = world.get_mut::<Vocalizer>(entity) {
            stored.next_vocalize_interval = next;
        }
        try_vocalize(world, entity);
    }
}

/// Поставить повод для прощания (`TrySetFlag`).
pub fn set_flag(world: &mut World, entity: Entity, value: bool) -> bool {
    let Some(mut component) = world.get_mut::<SpeakOnUiClosed>(entity) else {
        return false;
    };
    component.flag = value;
    true
}

/// Попрощаться (`TrySpeak`): фраза набора с именем говорящего, без окна чата.
pub fn try_speak_on_closed(world: &mut World, entity: Entity) -> bool {
    let Some(component) = world.get::<SpeakOnUiClosed>(entity).cloned() else {
        return false;
    };
    if !component.enabled {
        return false;
    }
    let Some(key) = crate::paper::random_dataset_key(world, &component.pack) else {
        return false;
    };
    let name = LocArg::from(world.entity_name(entity));
    let message = loc(world, &key, &[("name", name)]);
    crate::chat::try_send_in_game_ic_message(
        world,
        entity,
        &message,
        InGameIcChatType::Speak,
        ChatTransmitRange::HideChat,
        false,
        None,
        None,
        true,
        false,
    );
    if let Some(mut stored) = world.get_mut::<SpeakOnUiClosed>(entity) {
        stored.flag = false;
    }
    true
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Vocalizer>();
    world.register_data_component::<VocalizerRequiresPower>();
    world.register_data_component::<DatasetVocalizer>();
    world.register_data_component_as::<SpeakOnUiClosed>("SpeakOnUIClosed");
    if !side.is_server() {
        return;
    }
    world.subscribe::<Vocalizer, MapInit>(|world, entity, _| {
        let Some(vocalizer) = world.get::<Vocalizer>(entity).cloned() else {
            return;
        };
        let next = random_interval(
            world,
            vocalizer.min_vocalize_interval,
            vocalizer.max_vocalize_interval,
        );
        if let Some(mut stored) = world.get_mut::<Vocalizer>(entity) {
            stored.next_vocalize_interval = next;
        }
    });
    world.subscribe::<VocalizerRequiresPower, TryVocalize>(|world, entity, event| {
        if world
            .get::<crate::power::ApcPowerReceiver>(entity)
            .is_some()
        {
            event.cancelled |= !crate::power::is_powered(world, entity);
        }
    });
    world.subscribe::<DatasetVocalizer, TryVocalize>(|world, entity, event| {
        if event.handled {
            return;
        }
        let Some(dataset) = world
            .get::<DatasetVocalizer>(entity)
            .map(|d| d.dataset.clone())
        else {
            return;
        };
        if let Some(key) = crate::paper::random_dataset_key(world, &dataset) {
            event.message = Some(loc(world, &key, &[]));
            event.handled = true;
        }
    });
    world.subscribe::<SpeakOnUiClosed, BoundUiClosed>(|world, entity, event| {
        let key = world
            .get::<crate::activatable_ui::ActivatableUi>(entity)
            .map(|a| a.key.clone());
        if key.as_deref() != Some(event.key.as_str()) {
            return;
        }
        let Some(component) = world.get::<SpeakOnUiClosed>(entity) else {
            return;
        };
        if component.require_flag && !component.flag {
            return;
        }
        try_speak_on_closed(world, entity);
    });
    world.add_game_systems(Update, update);
}

#[cfg(test)]
mod tests;
