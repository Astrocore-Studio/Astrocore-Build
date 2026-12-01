//! Компоненты революции. Образец — `RevolutionaryComponent`,
//! `HeadRevolutionaryComponent`, `RevolutionaryImmuneComponent`,
//! `AlwaysRevolutionaryConvertibleComponent`, `RevolutionaryConverterComponent`,
//! `RevolutionaryRuleComponent`,
//! `AttemptConvertRevolutionaryEvent` SS14 @ 2f4a2aad.

use astrocore_audio::SoundSpecifier;
use bevy_ecs::component::Component;
use serde::{Deserialize, Serialize};

/// Фракция NPC революционеров (`RevolutionaryNpcFaction`).
pub const REVOLUTIONARY_NPC_FACTION: &str = "Revolutionary";

fn rev_icon() -> String {
    "RevolutionaryFaction".into()
}
fn head_icon() -> String {
    "HeadRevolutionaryFaction".into()
}
fn rev_sound() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Ambience/Antag/headrev_start.ogg")
}
fn four() -> f64 {
    4.0
}
fn three() -> f64 {
    3.0
}

/// Революционер (`RevolutionaryComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Revolutionary {
    #[serde(default = "rev_icon")]
    pub status_icon: String,
    #[serde(default = "rev_sound")]
    pub rev_start_sound: SoundSpecifier,
    /// Оглушение при освобождении, секунды.
    #[serde(default = "four")]
    pub stun_time: f64,
}

impl Default for Revolutionary {
    fn default() -> Self {
        Self {
            status_icon: rev_icon(),
            rev_start_sound: rev_sound(),
            stun_time: four(),
        }
    }
}

/// Глава революции (`HeadRevolutionaryComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeadRevolutionary {
    #[serde(default = "head_icon")]
    pub status_icon: String,
    #[serde(default = "three")]
    pub stun_time: f64,
}

impl Default for HeadRevolutionary {
    fn default() -> Self {
        Self {
            status_icon: head_icon(),
            stun_time: three(),
        }
    }
}

/// Не обращается в революцию (`RevolutionaryImmuneComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct RevolutionaryImmune {}

/// Обращается всегда, даже без разума и не гуманоид
/// (`AlwaysRevolutionaryConvertibleComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct AlwaysRevolutionaryConvertible {}

/// Вспышка, которой глава обращает (`RevolutionaryConverterComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct RevolutionaryConverter {}

/// Командование станции (`CommandStaffComponent`): объявлено в `job_specials.rs`.
pub use crate::job_specials::CommandStaff;

fn twenty() -> f64 {
    20.0
}
fn five_minutes() -> f64 {
    300.0
}

/// Правило революции (`RevolutionaryRuleComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RevolutionaryRule {
    /// Когда проверить командование, секунды.
    #[serde(skip)]
    pub command_check: f64,
    #[serde(default = "twenty")]
    pub timer_wait: f64,
    #[serde(default = "five_minutes")]
    pub shuttle_call_time: f64,
}

impl Default for RevolutionaryRule {
    fn default() -> Self {
        Self {
            command_check: 0.0,
            timer_wait: twenty(),
            shuttle_call_time: five_minutes(),
        }
    }
}

/// Можно ли обратить (`AttemptConvertRevolutionaryEvent`). На цели.
#[derive(Debug, Clone, Copy, Default)]
pub struct AttemptConvertRevolutionary {
    pub cancelled: bool,
}
