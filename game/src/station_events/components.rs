//! Компоненты станционных событий. Образец — `StationEventComponent`,
//! `StationEventEligibleComponent`, `BasicStationEventSchedulerComponent`,
//! `RampingStationEventSchedulerComponent`, `SpaceSpawnRuleComponent` SS14 @ 2f4a2aad.

use std::time::Duration;

use astrocore_audio::SoundSpecifier;
use astrocore_data::DataNode;
use astrocore_ecs::RegistryWorldExt;
use astrocore_map::MapCoordinates;
use astrocore_math::Color;
use bevy_ecs::component::Component;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::game_ticker::MinMax;

/// Золотой цвет объявлений (`Color.Gold`).
pub const GOLD: Color = Color::rgba(1.0, 215.0 / 255.0, 0.0, 1.0);

/// Станционное событие — правило раунда (`StationEventComponent`). Времена — минуты
/// (`earliestStart`, `reoccurrenceDelay`) и секунды (`duration`, `maxDuration`).
/// Как в SS14: поле `startColor` в записях подарков карго не читается — такого поля нет.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StationEvent {
    pub weight: f32,
    pub start_announcement: Option<String>,
    pub end_announcement: Option<String>,
    pub start_announcement_color: Color,
    pub end_announcement_color: Color,
    pub start_audio: Option<SoundSpecifier>,
    pub end_audio: Option<SoundSpecifier>,
    pub earliest_start: i32,
    pub reoccurrence_delay: i32,
    /// Длительность; `null` — событие само не заканчивается.
    pub duration: Option<f64>,
    pub max_duration: Option<f64>,
    pub minimum_players: i32,
    pub max_occurrences: Option<i32>,
    #[serde(skip)]
    pub end_time: Option<Duration>,
    pub occurs_during_round_end: bool,
}

impl StationEvent {
    pub const WEIGHT_VERY_LOW: f32 = 0.0;
    pub const WEIGHT_LOW: f32 = 5.0;
    pub const WEIGHT_NORMAL: f32 = 10.0;
    pub const WEIGHT_HIGH: f32 = 15.0;
    pub const WEIGHT_VERY_HIGH: f32 = 20.0;
}

impl Default for StationEvent {
    fn default() -> Self {
        Self {
            weight: Self::WEIGHT_NORMAL,
            start_announcement: None,
            end_announcement: None,
            start_announcement_color: GOLD,
            end_announcement_color: GOLD,
            start_audio: None,
            end_audio: None,
            earliest_start: 5,
            reoccurrence_delay: 30,
            duration: Some(1.0),
            max_duration: None,
            minimum_players: 0,
            max_occurrences: None,
            end_time: None,
            occurs_during_round_end: true,
        }
    }
}

fn first_event() -> f32 {
    200.0
}
fn first_span() -> f32 {
    120.0
}
fn event_timing() -> MinMax {
    MinMax {
        min: 3 * 60,
        max: 10 * 60,
    }
}

/// Планировщик: событие раз в случайный промежуток (`BasicStationEventSchedulerComponent`).
/// Времена — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BasicStationEventScheduler {
    #[serde(default = "first_event")]
    pub minimum_time_until_first_event: f32,
    #[serde(default = "first_span")]
    pub maximum_span_until_first_event: f32,
    #[serde(default = "event_timing")]
    pub min_max_event_timing: MinMax,
    #[serde(default)]
    pub time_until_next_event: f32,
    /// Таблица правил (`EntityTableSelector`).
    pub scheduled_game_rules: DataNode,
}

fn average_chaos() -> f32 {
    12.0
}
fn average_end_time() -> f32 {
    90.0
}

/// Планировщик с нарастающим хаосом (`RampingStationEventSchedulerComponent`):
/// события всё чаще к концу раунда. `averageEndTime` — минуты, `endTime` — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RampingStationEventScheduler {
    #[serde(default = "average_chaos")]
    pub average_chaos: f32,
    #[serde(default = "average_end_time")]
    pub average_end_time: f32,
    #[serde(default)]
    pub end_time: f32,
    #[serde(default)]
    pub max_chaos: f32,
    #[serde(default)]
    pub starting_chaos: f32,
    #[serde(default)]
    pub time_until_next_event: f32,
    pub scheduled_game_rules: DataNode,
}

/// Появление в космосе у станции (`SpaceSpawnRuleComponent`): место выбирается при
/// добавлении правила и отдаётся выбору антагонистов.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SpaceSpawnRule {
    pub spawn_distance: f32,
    pub clear_distance: f32,
    pub max_attempts: i32,
    #[serde(skip)]
    pub coords: Option<MapCoordinates>,
}

impl Default for SpaceSpawnRule {
    fn default() -> Self {
        Self {
            spawn_distance: 20.0,
            clear_distance: 5.0,
            max_attempts: 5,
            coords: None,
        }
    }
}

crate::marker_components! {
    /// Станция, на которой бывают события (`StationEventEligibleComponent`).
    StationEventEligible,
}

pub(super) fn register(world: &mut World) {
    world.register_data_component::<StationEvent>();
    world.register_data_component::<BasicStationEventScheduler>();
    world.register_data_component::<RampingStationEventScheduler>();
    world.register_data_component::<SpaceSpawnRule>();
    register_markers(world);
}
