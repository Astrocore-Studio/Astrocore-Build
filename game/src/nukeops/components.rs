//! Данные режима ядерных оперативников: правило с условиями победы и войной, оперативник,
//! точка появления оперативника, шаттл оперативников. Образец — `NukeopsRuleComponent`
//! (`WinType`, `WinCondition`), `NukeOperativeComponent`, `NukeOperativeSpawnerComponent`,
//! `NukeOpsShuttleComponent` SS14 @ 2f4a2aad.
//!
//! Времена — секунды.

use astrocore_audio::SoundSpecifier;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use serde::{Deserialize, Deserializer, Serialize};

use crate::round_end::RoundEndBehavior;

/// Исход (`WinType`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum WinType {
    OpsMajor,
    OpsMinor,
    #[default]
    Neutral,
    CrewMinor,
    CrewMajor,
}

impl WinType {
    /// Ключ строки итогов (`nukeops-{тип}`).
    pub fn loc_key(self) -> String {
        format!("nukeops-{}", format!("{self:?}").to_lowercase())
    }
}

/// Условие исхода (`WinCondition`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WinCondition {
    NukeExplodedOnCorrectStation,
    NukeExplodedOnNukieOutpost,
    NukeExplodedOnIncorrectLocation,
    NukeActiveInStation,
    NukeActiveAtCentCom,
    NukeDiskOnCentCom,
    NukeDiskNotOnCentCom,
    NukiesAbandoned,
    AllNukiesDead,
    SomeNukiesAlive,
    AllNukiesAlive,
}

impl WinCondition {
    /// Ключ строки итогов (`nukeops-cond-{условие}`).
    pub fn loc_key(self) -> String {
        format!("nukeops-cond-{}", format!("{self:?}").to_lowercase())
    }
}

/// Время из данных: секунды числом или `чч:мм:сс`.
fn seconds<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
    crate::signal_timer::seconds(deserializer)
}

fn optional_seconds<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<f64>, D::Error> {
    seconds(deserializer).map(Some)
}

fn shuttle_call() -> RoundEndBehavior {
    RoundEndBehavior::ShuttleCall
}
fn sender() -> String {
    "comms-console-announcement-title-centcom".into()
}
fn text_shuttle_call() -> String {
    "nuke-ops-no-more-threat-announcement-shuttle-call".into()
}
fn text_announcement() -> String {
    "nuke-ops-no-more-threat-announcement".into()
}
fn evac_time() -> f64 {
    180.0
}
fn yes() -> bool {
    true
}
fn war_tc() -> i32 {
    40
}
fn war_arrive_delay() -> f64 {
    900.0
}
fn war_evac_disabled() -> f64 {
    1500.0
}
fn war_min_ops() -> usize {
    4
}
fn syndicate() -> String {
    "Syndicate".into()
}
fn greet_sound() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Ambience/Antag/nukeops_start.ogg")
}

/// Правило ядерных оперативников (`NukeopsRuleComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NukeopsRule {
    /// Что сделать, когда угрозы больше нет.
    #[serde(default = "shuttle_call")]
    pub round_end_behavior: RoundEndBehavior,
    #[serde(default = "sender")]
    pub round_end_text_sender: String,
    #[serde(default = "text_shuttle_call")]
    pub round_end_text_shuttle_call: String,
    #[serde(default = "text_announcement")]
    pub round_end_text_announcement: String,
    #[serde(default = "evac_time", deserialize_with = "seconds")]
    pub evac_shuttle_time: f64,
    /// Шаттл оперативников ушёл с аванпоста.
    #[serde(default)]
    pub left_outpost: bool,
    #[serde(default = "yes")]
    pub can_enable_war_ops: bool,
    /// Когда объявлена война, с по часам сервера.
    #[serde(default, deserialize_with = "optional_seconds")]
    pub war_declared_time: Option<f64>,
    #[serde(default = "war_tc")]
    pub war_tc_amount_per_nukie: i32,
    #[serde(default = "war_arrive_delay", deserialize_with = "seconds")]
    pub war_nukie_arrive_delay: f64,
    #[serde(default = "war_evac_disabled", deserialize_with = "seconds")]
    pub war_evac_shuttle_disabled: f64,
    #[serde(default = "war_min_ops")]
    pub war_declaration_min_ops: usize,
    #[serde(default)]
    pub win_type: WinType,
    #[serde(default)]
    pub win_conditions: Vec<WinCondition>,
    #[serde(skip)]
    pub target_station: Option<Entity>,
    #[serde(default = "syndicate")]
    pub faction: String,
    #[serde(default = "greet_sound")]
    pub greet_sound_notification: SoundSpecifier,
}

fn synd_status_icon() -> String {
    "SyndicateFaction".into()
}

/// Ядерный оперативник (`NukeOperativeComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NukeOperative {
    #[serde(default = "synd_status_icon")]
    pub synd_status_icon: String,
}

/// Точка появления оперативника для призраков (`NukeOperativeSpawnerComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NukeOperativeSpawner {}

/// Шаттл оперативников (`NukeOpsShuttleComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NukeOpsShuttle {
    #[serde(skip)]
    pub associated_rule: Option<Entity>,
}

/// Выбрана станция-цель (`NukeopsTargetStationSelectedEvent`). Широковещательно.
#[derive(Debug, Clone, Copy)]
pub struct NukeopsTargetStationSelected {
    pub rule: Entity,
    pub target_station: Option<Entity>,
}
