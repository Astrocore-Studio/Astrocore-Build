//! Одиночный сервер сети устройств: на станции работает один сервер своего вида; нет
//! работающего — включается последний доступный; без питания сервер недоступен и
//! отключается. Образец — `SingletonDeviceNetServerSystem`,
//! `SingletonDeviceNetServerComponent`, `DeviceNetServerConnectedEvent`,
//! `DeviceNetServerDisconnectedEvent` SS14 @ 2f4a2aad.

use astrocore_ecs::EventWorldExt;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::device_network::DeviceNetwork;

fn yes() -> bool {
    true
}

/// Одиночный сервер (`SingletonDeviceNetServerComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SingletonDeviceNetServer {
    /// Может работать (есть питание).
    #[serde(default = "yes")]
    pub available: bool,
    /// Работает.
    #[serde(default = "yes")]
    pub active: bool,
}

impl Default for SingletonDeviceNetServer {
    fn default() -> Self {
        Self {
            available: true,
            active: true,
        }
    }
}

/// Сервер включён (`DeviceNetServerConnectedEvent`). На сервере.
#[derive(Debug, Clone, Copy, Default)]
pub struct DeviceNetServerConnected;

/// Сервер отключён (`DeviceNetServerDisconnectedEvent`). На сервере.
#[derive(Debug, Clone, Copy, Default)]
pub struct DeviceNetServerDisconnected;

/// Работает ли сервер (`IsActiveServer`).
pub fn is_active_server(world: &World, server: Entity) -> bool {
    world
        .get::<SingletonDeviceNetServer>(server)
        .is_some_and(|s| s.active)
}

fn connect_server(world: &mut World, server: Entity) {
    let Some(mut comp) = world.get_mut::<SingletonDeviceNetServer>(server) else {
        return;
    };
    comp.active = true;
    world.raise(server, &mut DeviceNetServerConnected);
    if crate::device_network::is_device_connected(world, server) {
        return;
    }
    crate::device_network::connect_device(world, server);
}

fn disconnect_server(world: &mut World, server: Entity) {
    let Some(mut comp) = world.get_mut::<SingletonDeviceNetServer>(server) else {
        return;
    };
    comp.active = false;
    world.raise(server, &mut DeviceNetServerDisconnected);
    crate::device_network::disconnect_device(world, server, false);
}

/// Адрес работающего сервера вида `T` станции (`TryGetActiveServerAddress`); нет
/// работающего — включается последний доступный.
pub fn active_server_address<T: Component>(world: &mut World, station: Entity) -> Option<i32> {
    let mut servers: Vec<Entity> = world
        .query_filtered::<Entity, (
            bevy_ecs::query::With<SingletonDeviceNetServer>,
            bevy_ecs::query::With<DeviceNetwork>,
            bevy_ecs::query::With<T>,
        )>()
        .iter(world)
        .collect();
    servers.sort();
    let mut last = None;
    for server in servers {
        if crate::stations::owning_station(world, server) != Some(station) {
            continue;
        }
        let Some(comp) = world.get::<SingletonDeviceNetServer>(server).cloned() else {
            continue;
        };
        if !comp.available {
            disconnect_server(world, server);
            continue;
        }
        last = Some(server);
        let address = world.get::<DeviceNetwork>(server).map_or(0, |d| d.address);
        if !comp.active || address == 0 {
            continue;
        }
        return Some(address);
    }
    let last = last?;
    connect_server(world, last);
    world.get::<DeviceNetwork>(last).map(|d| d.address)
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<SingletonDeviceNetServer, crate::power::PowerChanged>(
        |world, server, event| {
            let powered = event.powered;
            let Some(mut comp) = world.get_mut::<SingletonDeviceNetServer>(server) else {
                return;
            };
            comp.available = powered;
            if !powered && comp.active {
                disconnect_server(world, server);
            }
        },
    );
}
