//! Компоненты и события пристёгивания. Образец — `BuckleComponent`, `StrapComponent`,
//! события `BuckleAttemptEvent`, `StrapAttemptEvent`, `UnbuckleAttemptEvent`,
//! `UnstrapAttemptEvent`, `BuckledEvent`, `StrappedEvent`, `UnbuckledEvent`,
//! `UnstrappedEvent`, `BuckleDoAfterEvent` SS14 @ 2f4a2aad.

use std::collections::BTreeSet;

use astrocore_audio::SoundSpecifier;
use astrocore_math::{Angle, Vec2};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use serde::{Deserialize, Serialize};

use crate::whitelist::EntityWhitelist;

/// Категория значков пристёгнутого (`BuckledAlertCategory`).
pub const BUCKLED_ALERT_CATEGORY: &str = "Buckled";
/// Значок нажат — отстегнуться (`UnbuckleAlertEvent`).
pub const UNBUCKLE_ALERT_EVENT: &str = "UnbuckleAlertEvent";
/// Ремень занят (`StrapVisuals.State`).
pub const STRAP_STATE: &str = "enum.StrapVisuals.State";
/// Пристёгнут (`BuckleVisuals.Buckled`).
pub const BUCKLE_BUCKLED: &str = "enum.BuckleVisuals.Buckled";

/// Тот, кого можно пристегнуть (`BuckleComponent`). Время — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Buckle {
    #[serde(default = "range")]
    pub range: f32,
    /// Не сталкиваться с ремнём.
    #[serde(default)]
    pub dont_collide: bool,
    /// Можно тянуть ремень, к которому пристёгнут.
    #[serde(default)]
    pub pull_strap: bool,
    /// Сколько нельзя отстегнуться после пристёгивания.
    #[serde(default = "delay")]
    pub delay: f64,
    #[serde(skip)]
    pub buckle_time: Option<f64>,
    #[serde(skip)]
    pub buckled_to: Option<Entity>,
    #[serde(default = "hundred")]
    pub size: i32,
}

impl Default for Buckle {
    fn default() -> Self {
        Self {
            range: range(),
            dont_collide: false,
            pull_strap: false,
            delay: delay(),
            buckle_time: None,
            buckled_to: None,
            size: 100,
        }
    }
}

impl Buckle {
    /// Пристёгнут (`Buckled`).
    pub fn buckled(&self) -> bool {
        self.buckled_to.is_some()
    }
}

fn range() -> f32 {
    crate::interaction::INTERACTION_RANGE
}
fn delay() -> f64 {
    0.25
}
fn hundred() -> i32 {
    100
}

/// Положение пристёгнутого (`StrapPosition`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum StrapPosition {
    #[default]
    None,
    Stand,
    Down,
}

/// Ремень: стул, кровать (`StrapComponent`). Время — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Strap {
    #[serde(skip)]
    pub buckled_entities: BTreeSet<Entity>,
    #[serde(default)]
    pub whitelist: Option<EntityWhitelist>,
    #[serde(default)]
    pub blacklist: Option<EntityWhitelist>,
    #[serde(default)]
    pub position: StrapPosition,
    #[serde(default)]
    pub buckle_offset: Vec2,
    #[serde(default)]
    pub rotation: Angle,
    #[serde(default = "hundred")]
    pub size: i32,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default = "buckle_sound")]
    pub buckle_sound: SoundSpecifier,
    #[serde(default = "unbuckle_sound")]
    pub unbuckle_sound: SoundSpecifier,
    #[serde(default = "alert")]
    pub buckled_alert_type: String,
    #[serde(default = "two")]
    pub buckle_doafter_time: f64,
    #[serde(default = "yes")]
    pub buckle_on_interact_hand: bool,
    #[serde(default = "yes")]
    pub modify_buckle_draw_depth: bool,
}

fn yes() -> bool {
    true
}
fn two() -> f64 {
    2.0
}
fn alert() -> String {
    "Buckled".into()
}
fn buckle_sound() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Effects/buckle.ogg")
}
fn unbuckle_sound() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Effects/unbuckle.ogg")
}

/// Можно ли пристегнуть (`BuckleAttemptEvent` на пристёгиваемом, `StrapAttemptEvent` на
/// ремне); `unbuckle` — то же для отстёгивания (`UnbuckleAttemptEvent`,
/// `UnstrapAttemptEvent`).
#[derive(Debug, Clone, Copy)]
pub struct BuckleAttempt {
    pub strap: Entity,
    pub buckle: Entity,
    pub user: Option<Entity>,
    pub popup: bool,
    pub unbuckle: bool,
    pub cancelled: bool,
}

/// Пристегнули (`BuckledEvent` на пристёгнутом, `StrappedEvent` на ремне); `buckled: false`
/// — отстегнули (`UnbuckledEvent`, `UnstrappedEvent`).
#[derive(Debug, Clone, Copy)]
pub struct BuckleChanged {
    pub strap: Entity,
    pub buckle: Entity,
    pub buckled: bool,
}

/// Пристёгивание другого с задержкой (`BuckleDoAfterEvent`): ремень — `used` действия.
#[derive(Debug, Clone, Copy)]
pub struct BuckleDoAfter {
    pub strap: Entity,
}
