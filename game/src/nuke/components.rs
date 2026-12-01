//! Данные бомбы: сама бомба, диск, подпись с номером, бумага с кодами; состояние и
//! сообщения окна, события. Образец — `NukeComponent`, `NukeDiskComponent`,
//! `NukeLabelComponent`, `NukeCodePaperComponent`, `SharedNukeComponent`, `NukeUiMessages`,
//! `SharedNuke` SS14 @ 2f4a2aad.
//!
//! Времена — секунды.

use astrocore_audio::SoundSpecifier;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use serde::{Deserialize, Deserializer, Serialize};

use crate::item_slots::ItemSlot;

/// Слот диска (`SharedNukeComponent.NukeDiskSlotId`), он же имя контейнера.
pub const NUKE_DISK_SLOT: &str = "Nuke";
/// Окно бомбы (`NukeUiKey.Key`).
pub const NUKE_UI_KEY: &str = "enum.NukeUiKey.Key";
/// Вид окна на клиенте.
pub const NUKE_UI_KIND: &str = "NukeBoundUserInterface";
/// Не чаще раза в секунду можно проверять код (`EnterCodeCooldown`).
pub const ENTER_CODE_COOLDOWN: f64 = 1.0;
/// Ключи внешнего вида (`NukeVisuals`).
pub const VISUALS_DEPLOYED: &str = "enum.NukeVisuals.Deployed";
pub const VISUALS_STATE: &str = "enum.NukeVisuals.State";

/// Состояние бомбы (`NukeStatus`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum NukeStatus {
    #[default]
    AwaitDisk,
    AwaitCode,
    AwaitArm,
    Armed,
    Cooldown,
}

/// Вид огней бомбы (`NukeVisualState`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NukeVisualState {
    Idle,
    Armed,
    YoureFucked,
}

impl NukeVisualState {
    pub fn name(self) -> &'static str {
        match self {
            Self::Idle => "Idle",
            Self::Armed => "Armed",
            Self::YoureFucked => "YoureFucked",
        }
    }
}

fn timer() -> i32 {
    300
}
fn minimum_time() -> i32 {
    180
}
fn cooldown() -> i32 {
    30
}
fn alert_time() -> f32 {
    10.0
}
fn disarm_length() -> f32 {
    30.0
}
fn sound(path: &str) -> SoundSpecifier {
    SoundSpecifier::path(path)
}
fn keypad_press_sound() -> SoundSpecifier {
    sound("/Audio/Machines/Nuke/general_beep.ogg")
}
fn access_granted_sound() -> SoundSpecifier {
    sound("/Audio/Machines/Nuke/confirm_beep.ogg")
}
fn access_denied_sound() -> SoundSpecifier {
    sound("/Audio/Machines/Nuke/angry_beep.ogg")
}
fn alert_sound() -> SoundSpecifier {
    sound("/Audio/Machines/Nuke/nuke_alarm.ogg")
}
fn arm_sound() -> SoundSpecifier {
    sound("/Audio/Misc/notice1.ogg")
}
fn disarm_sound() -> SoundSpecifier {
    sound("/Audio/Misc/notice2.ogg")
}
fn arm_music() -> SoundSpecifier {
    SoundSpecifier::collection("NukeMusic")
}
fn max_intensity() -> f32 {
    100.0
}
fn intensity_slope() -> f32 {
    5.0
}
fn total_intensity() -> f32 {
    100_000.0
}
fn code_length() -> usize {
    6
}
fn floor_radius() -> f32 {
    5.0
}

/// Ядерная бомба (`NukeComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Nuke {
    /// Время до взрыва после ввода кода.
    #[serde(default = "timer")]
    pub timer: i32,
    /// Меньше этого таймер не бывает после ввода кода и разминирования.
    #[serde(default = "minimum_time")]
    pub minimum_time: i32,
    /// Пауза после разминирования.
    #[serde(default = "cooldown")]
    pub cooldown: i32,
    #[serde(default)]
    pub disk_slot: ItemSlot,
    /// За сколько до взрыва звучит сирена.
    #[serde(rename = "alertTime", default = "alert_time")]
    pub alert_sound_time: f32,
    #[serde(rename = "disarmDoafterLength", default = "disarm_length")]
    pub disarm_do_after_length: f32,
    #[serde(default)]
    pub alert_level_on_activate: String,
    #[serde(default)]
    pub alert_level_on_deactivate: String,
    /// Сдвиг последней нажатой клавиши в полутонах.
    #[serde(skip)]
    pub last_played_keypad_semitones: i32,
    #[serde(default = "keypad_press_sound")]
    pub keypad_press_sound: SoundSpecifier,
    #[serde(default = "access_granted_sound")]
    pub access_granted_sound: SoundSpecifier,
    #[serde(default = "access_denied_sound")]
    pub access_denied_sound: SoundSpecifier,
    #[serde(default = "alert_sound")]
    pub alert_sound: SoundSpecifier,
    #[serde(default = "arm_sound")]
    pub arm_sound: SoundSpecifier,
    #[serde(default = "disarm_sound")]
    pub disarm_sound: SoundSpecifier,
    #[serde(default = "arm_music")]
    pub arm_music: SoundSpecifier,
    pub explosion_type: String,
    #[serde(default = "max_intensity")]
    pub max_intensity: f32,
    #[serde(default = "intensity_slope")]
    pub intensity_slope: f32,
    #[serde(default = "total_intensity")]
    pub total_intensity: f32,
    #[serde(skip)]
    pub exploded: bool,
    /// Станция, где бомба появилась.
    #[serde(skip)]
    pub origin_station: Option<Entity>,
    /// Карта и грид появления, если не на станции.
    #[serde(skip)]
    pub origin_map_grid: Option<(Entity, Option<Entity>)>,
    #[serde(default = "code_length")]
    pub code_length: usize,
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub remaining_time: f32,
    #[serde(default)]
    pub cooldown_time: f32,
    #[serde(default)]
    pub entered_code: String,
    /// Когда последний раз проверяли код, с по часам сервера.
    #[serde(default)]
    pub last_code_entered_at: f64,
    #[serde(default)]
    pub status: NukeStatus,
    #[serde(skip)]
    pub played_nuke_song: bool,
    #[serde(skip)]
    pub played_alert_sound: bool,
    /// Свободной от космоса должна быть клетка пола в этом радиусе, чтобы закрепить бомбу.
    #[serde(default = "floor_radius")]
    pub required_floor_radius: f32,
}

fn microwave_std() -> f64 {
    27.35
}

/// Время из данных: число секунд, пусто — нет.
fn optional_seconds<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<f64>, D::Error> {
    Option::<f64>::deserialize(deserializer)
}

/// Диск ядерной аутентификации (`NukeDiskComponent`): после микроволновки сдвигает таймер.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NukeDisk {
    #[serde(default, deserialize_with = "optional_seconds")]
    pub time_modifier: Option<f64>,
    #[serde(default)]
    pub microwave_mean: f64,
    /// 27.35 с: в 90% случаев сдвиг в пределах ±45 с, в ~99% — ±70 с.
    #[serde(default = "microwave_std")]
    pub microwave_std: f64,
}

fn label_prefix() -> String {
    "nuke-label-nanotrasen".into()
}
fn serial_length() -> usize {
    6
}

/// Номер в имени бомбы (`NukeLabelComponent`): «… (NT-123456)».
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NukeLabel {
    #[serde(default = "label_prefix")]
    pub prefix: String,
    #[serde(default = "serial_length")]
    pub serial_length: usize,
}

/// Бумага с кодом бомбы (`NukeCodePaperComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NukeCodePaper {
    /// В SS14 передаётся как `onlyCurrentStation` — снимает проверку станции.
    #[serde(default)]
    pub all_nukes_available: bool,
}

/// Состояние окна (`NukeUiState`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NukeUiState {
    pub disk_inserted: bool,
    pub status: NukeStatus,
    pub remaining_time: i32,
    pub cooldown_time: i32,
    pub is_anchored: bool,
    pub entered_code_length: usize,
    pub max_code_length: usize,
    pub allow_arm: bool,
}

/// Кнопки окна (`NukeAnchorMessage`, `NukeKeypadMessage`, `NukeKeypadClearMessage`,
/// `NukeKeypadEnterMessage`, `NukeArmedMessage`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum NukeMessage {
    Anchor,
    Keypad(i32),
    KeypadClear,
    KeypadEnter,
    Arm,
}

/// Разминирование руками (`NukeDisarmDoAfterEvent`).
#[derive(Debug, Clone, Copy)]
pub struct NukeDisarmDoAfter;

/// Бомба взорвалась (`NukeExplodedEvent`). Широковещательно; «станция» — грид бомбы.
#[derive(Debug, Clone, Copy)]
pub struct NukeExploded {
    pub owning_station: Option<Entity>,
}

/// Бомбу разминировали руками (`NukeDisarmSuccessEvent`). Широковещательно.
#[derive(Debug, Clone, Copy)]
pub struct NukeDisarmSuccess;
