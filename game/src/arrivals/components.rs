//! Компоненты прибытия. Образец — `StationArrivalsComponent`, `ArrivalsShuttleComponent`,
//! `ArrivalsSourceComponent`, `PendingClockInComponent`, `ArrivalsBlacklistComponent`
//! SS14 @ 2f4a2aad.

use std::time::Duration;

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use serde::{Deserialize, Serialize};

/// Станция с шаттлом прибытия (`StationArrivalsComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct StationArrivals {
    /// Шаттл прибытия станции (`Shuttle`).
    #[serde(skip)]
    pub shuttle: Option<Entity>,
    /// Файл грида шаттла (`ShuttlePath`).
    pub shuttle_path: String,
}

impl Default for StationArrivals {
    fn default() -> Self {
        Self {
            shuttle: None,
            shuttle_path: "/Maps/Shuttles/arrivals.yml".into(),
        }
    }
}

/// Шаттл прибытия (`ArrivalsShuttleComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ArrivalsShuttle {
    #[serde(skip)]
    pub station: Option<Entity>,
    /// Когда следующий рейс (`NextTransfer`).
    #[serde(skip)]
    pub next_transfer: Duration,
    /// Когда шаттл в следующий раз прибудет на станцию (`NextArrivalsTime`).
    #[serde(skip)]
    pub next_arrivals_time: Duration,
    /// Первый рейс раунда (`FirstRun`).
    pub first_run: bool,
}

impl Default for ArrivalsShuttle {
    fn default() -> Self {
        Self {
            station: None,
            next_transfer: Duration::ZERO,
            next_arrivals_time: Duration::ZERO,
            first_run: true,
        }
    }
}

/// Грид терминала прибытия (`ArrivalsSourceComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct ArrivalsSource {}

/// Опоздавший ещё не прибыл на станцию (`PendingClockInComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct PendingClockIn {}

/// Высаживается с шаттла прибытия, как моб (`ArrivalsBlacklistComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct ArrivalsBlacklist {}
