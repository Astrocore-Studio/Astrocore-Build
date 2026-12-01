//! Консоль мониторинга экипажа: берёт рассылку сервера; открытие тратит заряд батареи;
//! окно получает все состояния, грид консоли получает навигационную карту. Образец —
//! `CrewMonitoringConsoleSystem`, `CrewMonitoringConsoleComponent`, `CrewMonitoringState`,
//! `CrewMonitoringUIKey` SS14 @ 2f4a2aad.

use std::collections::BTreeMap;

use astrocore_ecs::EventWorldExt;
use astrocore_ui::{BoundUiOpened, UiWorldExt, UserInterface};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use super::server::BroadcastSuitSensorStatePayload;
use crate::device_network::DeviceNetworkPacket;
use crate::suit_sensors::SuitSensorStatus;

/// Ключ окна (`CrewMonitoringUIKey.Key`).
pub const CREW_MONITORING_UI_KEY: &str = "enum.CrewMonitoringUIKey.Key";
/// Вид окна на клиенте.
pub const CREW_MONITORING_UI_KIND: &str = "CrewMonitoringBoundUserInterface";

fn sensor_timeout() -> f32 {
    10.0
}

/// Консоль (`CrewMonitoringConsoleComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewMonitoringConsole {
    #[serde(skip)]
    pub connected_sensors: BTreeMap<i32, SuitSensorStatus>,
    #[serde(default = "sensor_timeout")]
    pub sensor_timeout: f32,
}

impl Default for CrewMonitoringConsole {
    fn default() -> Self {
        Self {
            connected_sensors: BTreeMap::new(),
            sensor_timeout: sensor_timeout(),
        }
    }
}

/// Состояние окна (`CrewMonitoringState`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CrewMonitoringState {
    pub sensors: Vec<SuitSensorStatus>,
}

/// Окно консоли (`UpdateUserInterface`).
fn update_user_interface(world: &mut World, console: Entity) {
    let open = world
        .get::<UserInterface>(console)
        .is_some_and(|ui| !ui.actors(CREW_MONITORING_UI_KEY).is_empty());
    if !open {
        return;
    }
    // Карта нужна окну.
    if let Some(grid) = world
        .get::<astrocore_map::Transform>(console)
        .and_then(astrocore_map::Transform::grid)
        && world.get::<crate::nav_map::NavMap>(grid).is_none()
    {
        crate::nav_map::server::refresh_grid(world, grid);
    }
    let Some(sensors) = world
        .get::<CrewMonitoringConsole>(console)
        .map(|c| c.connected_sensors.values().cloned().collect())
    else {
        return;
    };
    world.set_ui_state(
        console,
        CREW_MONITORING_UI_KEY,
        &CrewMonitoringState { sensors },
    );
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<CrewMonitoringConsole, DeviceNetworkPacket<BroadcastSuitSensorStatePayload>>(
        |world, console, event| {
            let status = event.data.sensor_status.clone();
            if let Some(mut comp) = world.get_mut::<CrewMonitoringConsole>(console) {
                comp.connected_sensors = status;
            }
            update_user_interface(world, console);
        },
    );
    world.subscribe::<CrewMonitoringConsole, BoundUiOpened>(|world, console, event| {
        if event.key != CREW_MONITORING_UI_KEY {
            return;
        }
        if !crate::power_cell::try_use_activatable_charge(world, console, None) {
            return;
        }
        update_user_interface(world, console);
    });
}
