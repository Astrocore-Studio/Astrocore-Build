//! Передача состояния датчиков: раз в `updateRate` секунд датчик с частотой передачи и
//! станцией шлёт своё состояние на адрес сервера мониторинга станции (выбирается, пока не
//! выбран; адрес пропал из сети — забывается). Образец — `SuitSensorSystem` (сервер)
//! SS14 @ 2f4a2aad.

use std::time::Duration;

use astrocore_ecs::GameTime;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{SuitSensor, SuitSensorStatusPayload};
use super::system::{check_sensor_assigned_station, sensor_state};
use crate::device_network::DeviceNetwork;

pub(super) fn update(world: &mut World) {
    let now = world
        .get_resource::<GameTime>()
        .map(GameTime::cur_time)
        .unwrap_or_default();
    let mut sensors: Vec<(Entity, Option<u32>)> = world
        .query::<(Entity, &SuitSensor, &DeviceNetwork)>()
        .iter(world)
        .map(|(e, _, d)| (e, d.transmit_frequency))
        .collect();
    sensors.sort_by_key(|(e, _)| *e);
    for (sensor, frequency) in sensors {
        if frequency.is_none() {
            continue;
        }
        {
            let Some(mut comp) = world.get_mut::<SuitSensor>(sensor) else {
                continue;
            };
            if now < comp.next_update {
                continue;
            }
            let rate = Duration::from_secs_f64(comp.update_rate.max(0.0));
            comp.next_update += rate;
        }
        if !check_sensor_assigned_station(world, sensor) {
            continue;
        }
        let Some(status) = sensor_state(world, sensor) else {
            continue;
        };
        let Some(comp) = world.get::<SuitSensor>(sensor).cloned() else {
            continue;
        };
        let server = match comp.connected_server {
            Some(server) => server,
            None => {
                let Some(station) = comp.station_id else {
                    continue;
                };
                let Some(address) = crate::crew_monitoring::singleton::active_server_address::<
                    crate::crew_monitoring::CrewMonitoringServer,
                >(world, station) else {
                    continue;
                };
                if let Some(mut comp) = world.get_mut::<SuitSensor>(sensor) {
                    comp.connected_server = Some(address);
                }
                address
            }
        };
        let net_id = world
            .get::<DeviceNetwork>(sensor)
            .map_or(0, |d| d.device_net_id.0);
        if !crate::device_network::is_address_present(world, net_id, server) {
            if let Some(mut comp) = world.get_mut::<SuitSensor>(sensor) {
                comp.connected_server = None;
            }
            continue;
        }
        crate::device_network::send_packet(
            world,
            sensor,
            Some(server),
            SuitSensorStatusPayload { data: status },
            None,
            None,
        );
    }
}
