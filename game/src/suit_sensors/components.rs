//! Датчик костюма и его состояние для мониторинга. Образец — `SuitSensorComponent`,
//! `SuitSensorMode`, `SuitSensorStatus`, `SuitSensorStatusPayload`,
//! `SuitSensorChangeDoAfterEvent` SS14 @ 2f4a2aad.
//!
//! Отличие: время следующей передачи не сохраняется в данных.

use std::time::Duration;

use astrocore_net::NetEntity;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use serde::{Deserialize, Serialize};

/// Режим датчика (`SuitSensorMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
pub enum SuitSensorMode {
    #[default]
    SensorOff = 0,
    SensorBinary = 1,
    SensorVitals = 2,
    SensorCords = 3,
}

impl SuitSensorMode {
    pub const ALL: [SuitSensorMode; 4] = [
        SuitSensorMode::SensorOff,
        SuitSensorMode::SensorBinary,
        SuitSensorMode::SensorVitals,
        SuitSensorMode::SensorCords,
    ];

    /// Ключ названия (`GetModeName`).
    pub fn name_key(self) -> &'static str {
        match self {
            Self::SensorOff => "suit-sensor-mode-off",
            Self::SensorBinary => "suit-sensor-mode-binary",
            Self::SensorVitals => "suit-sensor-mode-vitals",
            Self::SensorCords => "suit-sensor-mode-cords",
        }
    }

    /// Ключ описания (`GetModeDescription`).
    pub fn description_key(self) -> &'static str {
        match self {
            Self::SensorOff => "suit-sensor-description-off",
            Self::SensorBinary => "suit-sensor-description-binary",
            Self::SensorVitals => "suit-sensor-description-vitals",
            Self::SensorCords => "suit-sensor-description-cords",
        }
    }

    /// Ключ текста при осмотре (`OnExamine`).
    pub fn examine_key(self) -> &'static str {
        match self {
            Self::SensorOff => "suit-sensor-examine-off",
            Self::SensorBinary => "suit-sensor-examine-binary",
            Self::SensorVitals => "suit-sensor-examine-vitals",
            Self::SensorCords => "suit-sensor-examine-cords",
        }
    }
}

fn yes() -> bool {
    true
}

fn sensors_time() -> f32 {
    1.75
}

fn jumpsuit() -> String {
    "jumpsuit".into()
}

fn update_rate() -> f64 {
    2.0
}

/// Датчик костюма (`SuitSensorComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SuitSensor {
    /// Случайный режим при появлении.
    #[serde(default = "yes")]
    pub random_mode: bool,
    /// Режим нельзя менять.
    #[serde(default)]
    pub controls_locked: bool,
    /// Сколько секунд меняют режим на другом (`SensorsTime`).
    #[serde(default = "sensors_time")]
    pub sensors_time: f32,
    #[serde(default)]
    pub mode: SuitSensorMode,
    /// Слот, в котором датчик работает.
    #[serde(default = "jumpsuit")]
    pub activation_slot: String,
    /// Контейнер, в котором датчик работает (у существ-носителей).
    #[serde(default)]
    pub activation_container: Option<String>,
    /// Как часто передаётся состояние, секунды.
    #[serde(
        default = "update_rate",
        deserialize_with = "crate::signal_timer::seconds"
    )]
    pub update_rate: f64,
    #[serde(skip)]
    pub user: Option<Entity>,
    #[serde(skip)]
    pub next_update: Duration,
    #[serde(skip, rename = "station")]
    pub station_id: Option<Entity>,
    /// Адрес сервера мониторинга (`ConnectedServer`).
    #[serde(skip, rename = "server")]
    pub connected_server: Option<i32>,
    #[serde(default)]
    pub previous_mode: SuitSensorMode,
    #[serde(default)]
    pub previous_controls_locked: bool,
}

impl Default for SuitSensor {
    fn default() -> Self {
        Self {
            random_mode: true,
            controls_locked: false,
            sensors_time: sensors_time(),
            mode: SuitSensorMode::SensorOff,
            activation_slot: jumpsuit(),
            activation_container: None,
            update_rate: update_rate(),
            user: None,
            next_update: Duration::ZERO,
            station_id: None,
            connected_server: None,
            previous_mode: SuitSensorMode::SensorOff,
            previous_controls_locked: false,
        }
    }
}

/// Состояние датчика (`SuitSensorStatus`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SuitSensorStatus {
    pub timestamp: Duration,
    pub suit_sensor_uid: NetEntity,
    pub owner_uid: NetEntity,
    pub name: String,
    pub job: String,
    pub job_icon: String,
    pub job_departments: Vec<String>,
    pub is_alive: bool,
    pub total_damage: Option<i32>,
    pub total_damage_threshold: Option<i32>,
    /// Грид (или карта) и место на нём.
    pub coordinates: Option<(NetEntity, (f32, f32))>,
}

impl SuitSensorStatus {
    /// Доля урона до крита (`DamagePercentage`).
    pub fn damage_percentage(&self) -> Option<f32> {
        match (self.total_damage, self.total_damage_threshold) {
            (Some(damage), Some(threshold)) => Some(damage as f32 / threshold as f32),
            _ => None,
        }
    }
}

/// Пакет датчика серверу (`SuitSensorStatusPayload`).
#[derive(Debug, Clone, PartialEq)]
pub struct SuitSensorStatusPayload {
    pub data: SuitSensorStatus,
}

/// Итог смены режима на другом (`SuitSensorChangeDoAfterEvent`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SuitSensorChangeDoAfter {
    pub mode: SuitSensorMode,
}
