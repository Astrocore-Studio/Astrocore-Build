//! Сервер мониторинга экипажа: запоминает состояния датчиков по адресу отправителя с
//! временем получения; раз в 3 с работающий сервер забывает старые и рассылает всё всем на
//! своей частоте; при отключении всё забывает. Образец — `CrewMonitoringServerSystem`,
//! `CrewMonitoringServerComponent`, `BroadcastSuitSensorStatePayload` SS14 @ 2f4a2aad.
//!
//! Как в SS14: старым считается состояние, у которого секунды (без минут) разницы больше
//! `sensorTimeout` (`TimeSpan.Seconds`).

use std::collections::BTreeMap;

use astrocore_ecs::{EventWorldExt, GameTime};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use super::singleton::{DeviceNetServerDisconnected, is_active_server};
use crate::device_network::DeviceNetworkPacket;
use crate::suit_sensors::{SuitSensorStatus, SuitSensorStatusPayload};

/// Как часто рассылать, секунды (`UpdateRate`).
const UPDATE_RATE: f32 = 3.0;

fn sensor_timeout() -> f32 {
    10.0
}

/// Сервер мониторинга (`CrewMonitoringServerComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewMonitoringServer {
    #[serde(skip)]
    pub sensor_status: BTreeMap<i32, SuitSensorStatus>,
    #[serde(default = "sensor_timeout")]
    pub sensor_timeout: f32,
}

impl Default for CrewMonitoringServer {
    fn default() -> Self {
        Self {
            sensor_status: BTreeMap::new(),
            sensor_timeout: sensor_timeout(),
        }
    }
}

/// Все состояния (`BroadcastSuitSensorStatePayload`).
#[derive(Debug, Clone, PartialEq)]
pub struct BroadcastSuitSensorStatePayload {
    pub sensor_status: BTreeMap<i32, SuitSensorStatus>,
}

/// Накопленное время до рассылки. Ресурс сервера.
#[derive(bevy_ecs::resource::Resource, Debug, Default)]
struct UpdateDiff(f32);

fn now(world: &World) -> std::time::Duration {
    world
        .get_resource::<GameTime>()
        .map(GameTime::cur_time)
        .unwrap_or_default()
}

/// Забыть старые состояния (`UpdateTimeout`).
fn update_timeout(world: &mut World, server: Entity) {
    let now = now(world);
    let Some(mut comp) = world.get_mut::<CrewMonitoringServer>(server) else {
        return;
    };
    let timeout = comp.sensor_timeout;
    comp.sensor_status.retain(|_, sensor| {
        let dif = now.saturating_sub(sensor.timestamp);
        (dif.as_secs() % 60) as f32 <= timeout
    });
}

/// Разослать всё (`BroadcastSensorStatus`).
fn broadcast(world: &mut World, server: Entity) {
    let Some(status) = world
        .get::<CrewMonitoringServer>(server)
        .map(|c| c.sensor_status.clone())
    else {
        return;
    };
    crate::device_network::send_packet(
        world,
        server,
        None,
        BroadcastSuitSensorStatePayload {
            sensor_status: status,
        },
        None,
        None,
    );
}

pub(super) fn update(world: &mut World) {
    let frame_time = world
        .get_resource::<GameTime>()
        .map_or(0.0, GameTime::frame_time);
    {
        let mut diff = world.get_resource_or_insert_with(UpdateDiff::default);
        diff.0 += frame_time;
        if diff.0 < UPDATE_RATE {
            return;
        }
        diff.0 -= UPDATE_RATE;
    }
    let mut servers: Vec<Entity> = world
        .query_filtered::<Entity, bevy_ecs::query::With<CrewMonitoringServer>>()
        .iter(world)
        .collect();
    servers.sort();
    for server in servers {
        if !is_active_server(world, server) {
            continue;
        }
        update_timeout(world, server);
        broadcast(world, server);
    }
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<CrewMonitoringServer, DeviceNetworkPacket<SuitSensorStatusPayload>>(
        |world, server, event| {
            let mut data = event.data.data.clone();
            data.timestamp = now(world);
            let sender = event.sender_address;
            if let Some(mut comp) = world.get_mut::<CrewMonitoringServer>(server) {
                comp.sensor_status.insert(sender, data);
            }
        },
    );
    world.subscribe::<CrewMonitoringServer, DeviceNetServerDisconnected>(|world, server, _| {
        if let Some(mut comp) = world.get_mut::<CrewMonitoringServer>(server) {
            comp.sensor_status.clear();
        }
    });
}
