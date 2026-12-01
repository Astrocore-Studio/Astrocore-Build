//! Микрофон и динамик камер: камера с микрофоном слышит речь рядом (кроме чёрного
//! списка) и передаёт её мониторам, которые её показывают; монитор с динамиком произносит
//! фразу от своего имени с пометкой «через»; зрители камеры с микрофоном видят облачка
//! речи рядом с камерой (без строки в чате). Образец — `SurveillanceCameraMicrophoneSystem`,
//! `SurveillanceCameraMicrophoneComponent`, `SurveillanceCameraSpeakerSystem`,
//! `SurveillanceCameraSpeakerComponent` SS14 @ 2f4a2aad.
//!
//! Как в SS14: звук речи динамик играет, только если с прошлого звука прошло меньше
//! полсекунды — то есть почти никогда.

use std::time::Duration;

use astrocore_ecs::{ComponentInit, EventWorldExt, GameTime};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::TransformWorldExt;
use astrocore_net::Actor;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use super::components::SurveillanceCamera;
use crate::chat::{
    ChatTransmitRange, ExpandIcChatRecipients, InGameIcChatType, RecipientData, Speech,
};
use crate::examine::loc;
use crate::radio::{ActiveListener, Listen, ListenAttempt};
use crate::whitelist::EntityWhitelist;

fn yes() -> bool {
    true
}

fn ten() -> i32 {
    10
}

/// Микрофон камеры (`SurveillanceCameraMicrophoneComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SurveillanceCameraMicrophone {
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub blacklist: EntityWhitelist,
    #[serde(default = "ten")]
    pub range: i32,
}

impl Default for SurveillanceCameraMicrophone {
    fn default() -> Self {
        Self {
            enabled: true,
            blacklist: EntityWhitelist::default(),
            range: 10,
        }
    }
}

/// Динамик монитора (`SurveillanceCameraSpeakerComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurveillanceCameraSpeaker {
    #[serde(default = "yes")]
    pub speech_enabled: bool,
    #[serde(skip, default = "half_second")]
    pub speech_sound_cooldown: f32,
    #[serde(skip)]
    pub last_sound_played: Duration,
}

fn half_second() -> f32 {
    0.5
}

impl Default for SurveillanceCameraSpeaker {
    fn default() -> Self {
        Self {
            speech_enabled: true,
            speech_sound_cooldown: 0.5,
            last_sound_played: Duration::ZERO,
        }
    }
}

/// Камера услышала речь (`SurveillanceCameraSpeechSendEvent`). На мониторах.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SurveillanceCameraSpeechSend {
    pub speaker: Entity,
    pub message: String,
}

fn set_listener(world: &mut World, uid: Entity, enabled: bool, range: i32) {
    if enabled {
        world.entity_mut(uid).insert(ActiveListener {
            range: range as f32,
        });
    } else {
        world.entity_mut(uid).remove::<ActiveListener>();
    }
}

/// Включить или выключить микрофон (`SetEnabled`).
pub fn set_microphone_enabled(world: &mut World, uid: Entity, value: bool) {
    let Some(mut microphone) = world.get_mut::<SurveillanceCameraMicrophone>(uid) else {
        return;
    };
    if microphone.enabled == value {
        return;
    }
    microphone.enabled = value;
    let range = microphone.range;
    set_listener(world, uid, value, range);
}

/// Облачка речи у зрителей камер с микрофоном (`OnExpandRecipients`).
fn expand_recipients(world: &mut World, event: &mut ExpandIcChatRecipients) {
    let Some(source) = world.map_coordinates(event.source) else {
        return;
    };
    let cameras: Vec<(Entity, Vec<Entity>)> = world
        .query_filtered::<(Entity, &SurveillanceCamera), (
            bevy_ecs::query::With<SurveillanceCameraMicrophone>,
            bevy_ecs::query::With<ActiveListener>,
        )>()
        .iter(world)
        .filter(|(_, camera)| !camera.active_pvs_viewers.is_empty())
        .map(|(e, camera)| (e, camera.active_pvs_viewers.iter().copied().collect()))
        .collect();
    for (camera, viewers) in cameras {
        let range = match world.map_coordinates(camera) {
            Some(at) if at.map == source.map => source.position.distance(at.position),
            _ => -1.0,
        };
        if range < 0.0 || range > event.voice_range {
            continue;
        }
        for viewer in viewers {
            if let Some(session) = world.get::<Actor>(viewer).map(|a| a.session) {
                event.recipients.entry(session).or_insert(RecipientData {
                    range,
                    observer: false,
                    hide_chat_override: Some(true),
                });
            }
        }
    }
}

/// Произнести услышанное камерой (`OnSpeechSent`).
fn on_speech_sent(world: &mut World, uid: Entity, event: &SurveillanceCameraSpeechSend) {
    let Some(speaker) = world.get::<SurveillanceCameraSpeaker>(uid).cloned() else {
        return;
    };
    if !speaker.speech_enabled {
        return;
    }
    let time = world
        .get_resource::<GameTime>()
        .map(GameTime::cur_time)
        .unwrap_or_default();
    let cooldown = Duration::from_secs_f32(speaker.speech_sound_cooldown);
    if time.saturating_sub(speaker.last_sound_played) < cooldown
        && let Some(sounds) = world
            .get::<Speech>(event.speaker)
            .and_then(|s| s.speech_sounds.clone())
    {
        if let Some(sound) = crate::chat::speech_sound(world, &sounds, &event.message) {
            astrocore_audio::AudioWorldExt::play_entity(world, &sound, uid, None);
        }
        if let Some(mut speaker) = world.get_mut::<SurveillanceCameraSpeaker>(uid) {
            speaker.last_sound_played = time;
        }
    }
    let original = crate::chat::speaker_name(world, event.speaker).voice_name;
    let name = loc(
        world,
        "speech-name-relay",
        &[
            ("speaker", LocArg::from(world.entity_name(uid))),
            ("originalName", LocArg::from(original)),
        ],
    );
    crate::chat::try_send_in_game_ic_message(
        world,
        uid,
        &event.message,
        InGameIcChatType::Speak,
        ChatTransmitRange::GhostRangeLimit,
        false,
        None,
        Some(&name),
        false,
        false,
    );
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<SurveillanceCameraMicrophone, ComponentInit>(|world, uid, _| {
        let Some(microphone) = world.get::<SurveillanceCameraMicrophone>(uid).cloned() else {
            return;
        };
        set_listener(world, uid, microphone.enabled, microphone.range);
    });
    world.subscribe::<SurveillanceCameraMicrophone, ListenAttempt>(|world, uid, event| {
        let blacklisted = world
            .get::<SurveillanceCameraMicrophone>(uid)
            .is_some_and(|m| m.blacklist.is_valid(world, event.source));
        if blacklisted {
            event.cancelled = true;
        }
    });
    world.subscribe::<SurveillanceCameraMicrophone, Listen>(|world, uid, event| {
        let Some(monitors) = world
            .get::<SurveillanceCamera>(uid)
            .map(|c| c.active_monitors.clone())
        else {
            return;
        };
        let mut relay = SurveillanceCameraSpeechSend {
            speaker: event.source,
            message: event.message.clone(),
        };
        for monitor in monitors {
            world.raise(monitor, &mut relay);
        }
    });
    world.subscribe_broadcast::<ExpandIcChatRecipients>(expand_recipients);
    world.subscribe::<SurveillanceCameraSpeaker, SurveillanceCameraSpeechSend>(
        |world, uid, event| {
            let event = event.clone();
            on_speech_sent(world, uid, &event);
        },
    );
}
