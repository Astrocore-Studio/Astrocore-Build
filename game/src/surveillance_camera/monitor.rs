//! Монитор камер: ищет роутеры подсетей, подключается к выбранной подсети, просит камеру
//! по адресу через роутер и показывает её всем, кто смотрит в окно; раз в 30 секунд
//! спрашивает камеру «ты жива?», без ответа 300 секунд отключается; без питания забывает
//! камеру и подсеть; открытое окно получает карту камер своего грида. Образец —
//! `SurveillanceCameraMonitorSystem`, `SurveillanceCameraMonitorComponent`,
//! `ActiveSurveillanceCameraMonitorComponent` SS14 @ 2f4a2aad.
//!
//! Как в SS14: монитор сравнивает выбранную подсеть с подсетью из данных камеры, а камера
//! её не заполняет — отключение от «чужой» подсети ничего не делает; «обновить камеры»
//! рассылает опрос с прототипом частоты, а камера сверяет его с названием подсети
//! роутера, поэтому камеры отвечают только на опрос самого роутера при подключении.
//! Отличие: смена грида монитора (`GridUidChangedEvent`) — по перемещению со сменой
//! родителя; карта камер уходит окну сетевым событием игрокам с открытым окном, а не
//! сообщением окна.

use astrocore_ecs::{ComponentRemove, ComponentStartup, EventWorldExt, GameTime};
use astrocore_map::{MoveEvent, Transform};
use astrocore_net::{NetEntity, NetEventWorldExt, NetTarget};
use astrocore_ui::{BoundUiClosed, BoundUiMessage, BoundUiOpened, UiWorldExt, UserInterface};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use super::camera::{
    add_active_viewer, add_active_viewers, remove_active_viewer, remove_active_viewers,
    switch_active_viewers,
};
use super::components::{
    ActiveSurveillanceCameraMonitor, MONITOR_UI_KEY, SurveillanceCameraConnect,
    SurveillanceCameraConnectRequest, SurveillanceCameraData, SurveillanceCameraDeactivate,
    SurveillanceCameraHeartbeat, SurveillanceCameraHeartbeatRequest, SurveillanceCameraMonitor,
    SurveillanceCameraMonitorMessage, SurveillanceCameraMonitorUiState, SurveillanceCameraPing,
    SurveillanceCameraPingSubnet, SurveillanceCameraSubnetConnect, SurveillanceCameraSubnetData,
    SurveillanceCameraSubnetDisconnect,
};
use super::map::{CameraMarker, SurveillanceCameraMap, SurveillanceCameraMapMarkersChanged};
use super::router::send_packet_routed;
use crate::device_network::{DeviceNetworkPacket, frequency_of, send_packet};

/// Без ответа камеры столько секунд — отключиться (`MaxHeartbeatTime`).
pub const MAX_HEARTBEAT_TIME: f32 = 300.0;
/// Спрашивать камеру раз в столько секунд (`HeartbeatDelay`).
pub const HEARTBEAT_DELAY: f32 = 30.0;

/// Карта камер для окна (`SurveillanceCameraMonitorMapUpdateMessage`). Сетевое событие
/// игрокам, у которых открыто окно монитора `monitor`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SurveillanceCameraMonitorMapUpdate {
    pub monitor: Option<NetEntity>,
    pub map: Option<NetEntity>,
    pub markers: Vec<(NetEntity, CameraMarker)>,
}

fn monitor(world: &World, uid: Entity) -> Option<SurveillanceCameraMonitor> {
    world.get::<SurveillanceCameraMonitor>(uid).cloned()
}

fn with_monitor(world: &mut World, uid: Entity, f: impl FnOnce(&mut SurveillanceCameraMonitor)) {
    if let Some(mut comp) = world.get_mut::<SurveillanceCameraMonitor>(uid) {
        f(&mut comp);
    }
}

fn ui_open(world: &World, uid: Entity) -> bool {
    world
        .get::<UserInterface>(uid)
        .is_some_and(|ui| !ui.actors(MONITOR_UI_KEY).is_empty())
}

/// Спросить камеру «ты жива?» (`SendHeartbeat`).
fn send_heartbeat(world: &mut World, uid: Entity) {
    let Some(comp) = monitor(world, uid) else {
        return;
    };
    if comp.last_heartbeat_sent < HEARTBEAT_DELAY {
        return;
    }
    let Some(subnet) = comp.active_subnet.clone() else {
        return;
    };
    let Some(&subnet_address) = comp.known_subnets.get(&subnet) else {
        return;
    };
    let frequency = frequency_of(world, &subnet);
    let payload = SurveillanceCameraHeartbeatRequest {
        sender_address: None,
        sender: None,
    };
    send_packet_routed(
        world,
        uid,
        payload,
        Some(subnet_address),
        Some(comp.active_camera_address),
        frequency,
        None,
    );
    with_monitor(world, uid, |m| m.last_heartbeat_sent = 0.0);
}

/// Отключить камеру (`DisconnectCamera`).
fn disconnect_camera(world: &mut World, uid: Entity, remove_viewers: bool) {
    if world.get::<SurveillanceCameraMonitor>(uid).is_none() {
        return;
    }
    if remove_viewers {
        remove_active_camera(world, uid);
    }
    with_monitor(world, uid, |m| {
        m.active_camera = None;
        m.active_camera_address = 0;
    });
    world
        .entity_mut(uid)
        .remove::<ActiveSurveillanceCameraMonitor>();
    update_user_interface(world, uid);
}

/// Заново найти подсети (`RefreshSubnets`).
fn refresh_subnets(world: &mut World, uid: Entity) {
    if world.get::<SurveillanceCameraMonitor>(uid).is_none() {
        return;
    }
    with_monitor(world, uid, |m| m.known_subnets.clear());
    ping_subnets(world, uid);
}

/// Опросить камеры подсети (`PingCameraNetwork`).
fn ping_camera_network(world: &mut World, uid: Entity) {
    let Some(comp) = monitor(world, uid) else {
        return;
    };
    let Some(subnet) = comp.active_subnet.clone() else {
        return;
    };
    if !comp.known_subnets.contains_key(&subnet) {
        return;
    }
    let frequency = frequency_of(world, &subnet);
    let payload = SurveillanceCameraPing {
        subnet,
        sender_address: None,
        sender: None,
    };
    send_packet_routed(world, uid, payload, None, None, frequency, None);
}

/// Выбрать подсеть (`SetActiveSubnet`).
fn set_active_subnet(world: &mut World, uid: Entity, subnet: &str) {
    let Some(comp) = monitor(world, uid) else {
        return;
    };
    if !comp.known_subnets.contains_key(subnet) {
        return;
    }
    if let Some(previous) = &comp.active_subnet {
        disconnect_from_subnet(world, uid, previous);
    }
    disconnect_camera(world, uid, true);
    with_monitor(world, uid, |m| {
        m.active_subnet = Some(subnet.to_owned());
        m.known_cameras.clear();
    });
    update_user_interface(world, uid);
    connect_to_subnet(world, uid, subnet);
}

/// Найти роутеры подсетей (`PingSubnets`).
fn ping_subnets(world: &mut World, uid: Entity) {
    if world.get::<SurveillanceCameraMonitor>(uid).is_none() {
        return;
    }
    send_packet(world, uid, None, SurveillanceCameraPingSubnet, None, None);
}

/// Подключиться к подсети (`ConnectToSubnet`).
fn connect_to_subnet(world: &mut World, uid: Entity, subnet: &str) {
    let Some(&address) = monitor(world, uid)
        .as_ref()
        .and_then(|m| m.known_subnets.get(subnet))
    else {
        return;
    };
    send_packet(
        world,
        uid,
        Some(address),
        SurveillanceCameraSubnetConnect,
        None,
        None,
    );
    ping_subnets(world, uid);
}

/// Отключиться от подсети (`DisconnectFromSubnet`).
fn disconnect_from_subnet(world: &mut World, uid: Entity, subnet: &str) {
    let Some(&address) = monitor(world, uid)
        .as_ref()
        .and_then(|m| m.known_subnets.get(subnet))
    else {
        return;
    };
    send_packet(
        world,
        uid,
        Some(address),
        SurveillanceCameraSubnetDisconnect,
        None,
        None,
    );
}

/// Новый зритель (`AddViewer`).
fn add_viewer(world: &mut World, uid: Entity, player: Entity) {
    let Some(comp) = monitor(world, uid) else {
        return;
    };
    with_monitor(world, uid, |m| {
        m.viewers.insert(player);
    });
    if let Some(camera) = comp.active_camera {
        add_active_viewer(world, camera, player, Some(uid));
    }
    update_user_interface(world, uid);
}

/// Зритель ушёл (`RemoveViewer`).
fn remove_viewer(world: &mut World, uid: Entity, player: Entity) {
    let Some(comp) = monitor(world, uid) else {
        return;
    };
    with_monitor(world, uid, |m| {
        m.viewers.remove(&player);
    });
    if let Some(camera) = comp.active_camera {
        remove_active_viewer(world, camera, player, None);
    }
}

/// Показать камеру, если ещё никакой не показывается (`SetCamera`).
fn set_camera(world: &mut World, uid: Entity, camera: Entity) {
    let Some(comp) = monitor(world, uid) else {
        return;
    };
    if comp.active_camera.is_some() {
        return;
    }
    add_active_viewers(world, camera, &comp.viewers, Some(uid));
    with_monitor(world, uid, |m| {
        m.active_camera = Some(camera);
        m.last_heartbeat = 0.0;
        m.last_heartbeat_sent = 0.0;
    });
    world
        .entity_mut(uid)
        .insert(ActiveSurveillanceCameraMonitor);
    update_user_interface(world, uid);
}

/// Перевести зрителей на другую камеру (`SwitchCamera`).
fn switch_camera(world: &mut World, uid: Entity, camera: Entity) {
    let Some(comp) = monitor(world, uid) else {
        return;
    };
    let Some(old) = comp.active_camera else {
        return;
    };
    switch_active_viewers(world, old, camera, &comp.viewers, Some(uid));
    with_monitor(world, uid, |m| {
        m.active_camera = Some(camera);
        m.last_heartbeat = 0.0;
        m.last_heartbeat_sent = 0.0;
    });
    update_user_interface(world, uid);
}

/// Попросить камеру по адресу (`TrySwitchCameraByAddress`).
fn try_switch_camera_by_address(
    world: &mut World,
    uid: Entity,
    address: i32,
    camera_subnet: Option<&str>,
) {
    let Some(comp) = monitor(world, uid) else {
        return;
    };
    if let Some(subnet) = camera_subnet
        && comp.active_subnet.as_deref() != Some(subnet)
    {
        set_active_subnet(world, uid, subnet);
    }
    let Some(comp) = monitor(world, uid) else {
        return;
    };
    let Some(subnet) = comp.active_subnet.clone() else {
        return;
    };
    let Some(&subnet_address) = comp.known_subnets.get(&subnet) else {
        return;
    };
    with_monitor(world, uid, |m| m.next_camera_address = Some(address));
    let frequency = frequency_of(world, &subnet);
    let payload = SurveillanceCameraConnectRequest {
        sender_address: None,
        sender: None,
    };
    send_packet_routed(
        world,
        uid,
        payload,
        Some(subnet_address),
        Some(address),
        frequency,
        None,
    );
}

/// Показать камеру: первую или вместо прежней (`TrySwitchCameraByUid`).
fn try_switch_camera_by_uid(world: &mut World, uid: Entity, camera: Entity) {
    let Some(comp) = monitor(world, uid) else {
        return;
    };
    if comp.active_camera.is_none() {
        set_camera(world, uid, camera);
    } else {
        switch_camera(world, uid, camera);
    }
}

/// Отпустить зрителей камеры (`RemoveActiveCamera`).
fn remove_active_camera(world: &mut World, uid: Entity) {
    let Some(comp) = monitor(world, uid) else {
        return;
    };
    let Some(camera) = comp.active_camera else {
        return;
    };
    remove_active_viewers(world, camera, &comp.viewers, Some(uid));
    update_user_interface(world, uid);
}

/// Состояние окна (`UpdateUserInterface`).
fn update_user_interface(world: &mut World, uid: Entity) {
    let Some(comp) = monitor(world, uid) else {
        return;
    };
    let state = SurveillanceCameraMonitorUiState {
        active_camera: comp
            .active_camera
            .and_then(|c| world.get::<NetEntity>(c).copied()),
        subnets: comp.known_subnets.keys().cloned().collect(),
        active_address: comp.active_camera_address,
        active_subnet: comp.active_subnet.clone(),
        cameras: comp.known_cameras.clone(),
    };
    world.set_ui_state(uid, MONITOR_UI_KEY, &state);
}

/// Карта камер грида монитора (`SendCameraMapUpdate`).
pub fn camera_map_update(world: &World, uid: Entity) -> SurveillanceCameraMonitorMapUpdate {
    let grid = world.get::<Transform>(uid).and_then(Transform::grid);
    let markers = grid
        .and_then(|g| world.get::<SurveillanceCameraMap>(g))
        .map(|map| {
            map.cameras
                .iter()
                .filter_map(|(camera, marker)| {
                    Some((world.get::<NetEntity>(*camera).copied()?, marker.clone()))
                })
                .collect()
        })
        .unwrap_or_default();
    SurveillanceCameraMonitorMapUpdate {
        monitor: world.get::<NetEntity>(uid).copied(),
        map: grid.and_then(|g| world.get::<NetEntity>(g).copied()),
        markers,
    }
}

fn send_camera_map_update(world: &mut World, uid: Entity) {
    let message = camera_map_update(world, uid);
    let sessions: Vec<Entity> = world
        .get::<UserInterface>(uid)
        .map(|ui| ui.actors(MONITOR_UI_KEY).to_vec())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|actor| world.get::<astrocore_net::Actor>(actor).map(|a| a.session))
        .collect();
    for session in sessions {
        world.send_net_event(NetTarget::Session(session), &message);
    }
}

/// «Пульс» мониторов (`Update`).
pub(super) fn update(world: &mut World) {
    let frame_time = world
        .get_resource::<GameTime>()
        .map_or(0.0, GameTime::frame_time);
    let monitors: Vec<Entity> = world
        .query_filtered::<Entity, (
            bevy_ecs::query::With<ActiveSurveillanceCameraMonitor>,
            bevy_ecs::query::With<SurveillanceCameraMonitor>,
        )>()
        .iter(world)
        .collect();
    for uid in monitors {
        with_monitor(world, uid, |m| m.last_heartbeat_sent += frame_time);
        send_heartbeat(world, uid);
        let mut expired = false;
        with_monitor(world, uid, |m| {
            m.last_heartbeat += frame_time;
            expired = m.last_heartbeat > MAX_HEARTBEAT_TIME;
        });
        if expired {
            disconnect_camera(world, uid, true);
            world
                .entity_mut(uid)
                .remove::<ActiveSurveillanceCameraMonitor>();
        }
    }
}

fn on_message(
    world: &mut World,
    uid: Entity,
    actor: Entity,
    message: &SurveillanceCameraMonitorMessage,
) {
    match message {
        SurveillanceCameraMonitorMessage::RefreshCameras => {
            with_monitor(world, uid, |m| m.known_cameras.clear());
            ping_camera_network(world, uid);
        }
        SurveillanceCameraMonitorMessage::RefreshSubnets => refresh_subnets(world, uid),
        SurveillanceCameraMonitorMessage::Disconnect => disconnect_camera(world, uid, true),
        SurveillanceCameraMonitorMessage::SubnetRequest(subnet) => {
            if world.get_entity(actor).is_ok() {
                set_active_subnet(world, uid, subnet);
            }
        }
        SurveillanceCameraMonitorMessage::Switch {
            address,
            camera_subnet,
        } => try_switch_camera_by_address(world, uid, *address, camera_subnet.as_deref()),
    }
}

pub(super) fn install(world: &mut World) {
    world.register_ui_message::<SurveillanceCameraMonitorMessage>();
    world.subscribe::<SurveillanceCameraMonitor, ComponentStartup>(|world, uid, _| {
        refresh_subnets(world, uid);
    });
    world.subscribe::<SurveillanceCameraMonitor, MoveEvent>(|world, uid, event| {
        if event.parent_changed() && ui_open(world, uid) {
            send_camera_map_update(world, uid);
        }
    });
    world.subscribe::<SurveillanceCameraMonitor, DeviceNetworkPacket<SurveillanceCameraConnect>>(
        |world, uid, packet| {
            let (sender_address, sender) = (packet.data.sender_address, packet.data.sender);
            let next = monitor(world, uid).and_then(|m| m.next_camera_address);
            if next == sender_address {
                if let Some(address) = sender_address {
                    with_monitor(world, uid, |m| m.active_camera_address = address);
                }
                if let Some(camera) = sender {
                    try_switch_camera_by_uid(world, uid, camera);
                }
            }
            with_monitor(world, uid, |m| m.next_camera_address = None);
        },
    );
    world.subscribe::<SurveillanceCameraMonitor, DeviceNetworkPacket<SurveillanceCameraHeartbeat>>(
        |world, uid, packet| {
            let address = packet.data.sender_address;
            with_monitor(world, uid, |m| {
                if address == Some(m.active_camera_address) {
                    m.last_heartbeat = 0.0;
                }
            });
        },
    );
    world.subscribe::<SurveillanceCameraMonitor, DeviceNetworkPacket<SurveillanceCameraData>>(
        |world, uid, packet| {
            let data = packet.data.clone();
            let active = monitor(world, uid).and_then(|m| m.active_subnet);
            if active.as_deref() != Some(data.subnet.as_str()) {
                disconnect_from_subnet(world, uid, &data.subnet);
            }
            if let Some(address) = data.sender_address {
                with_monitor(world, uid, |m| {
                    m.known_cameras.entry(address).or_insert(data.name);
                });
            }
            update_user_interface(world, uid);
        },
    );
    world
        .subscribe::<SurveillanceCameraMonitor, DeviceNetworkPacket<SurveillanceCameraSubnetData>>(
            |world, uid, packet| {
                let (frequency, address) = (
                    packet.data.transmit_frequency.clone(),
                    packet.sender_address,
                );
                with_monitor(world, uid, |m| {
                    m.known_subnets.entry(frequency).or_insert(address);
                });
                update_user_interface(world, uid);
            },
        );
    world.subscribe::<SurveillanceCameraMonitor, BoundUiMessage<SurveillanceCameraMonitorMessage>>(
        |world, uid, event| {
            if event.key != MONITOR_UI_KEY {
                return;
            }
            let (actor, message) = (event.actor, event.message.clone());
            on_message(world, uid, actor, &message);
        },
    );
    world.subscribe::<SurveillanceCameraMonitor, crate::power::PowerChanged>(
        |world, uid, event| {
            if !event.powered {
                remove_active_camera(world, uid);
                with_monitor(world, uid, |m| {
                    m.next_camera_address = None;
                    m.active_subnet = None;
                });
            }
        },
    );
    world.subscribe::<SurveillanceCameraMonitor, ComponentRemove>(|world, uid, _| {
        remove_active_camera(world, uid);
    });
    world.subscribe::<SurveillanceCameraMonitor, SurveillanceCameraDeactivate>(|world, uid, _| {
        disconnect_camera(world, uid, false)
    });
    world.subscribe::<SurveillanceCameraMap, SurveillanceCameraMapMarkersChanged>(
        |world, grid, _| {
            let monitors: Vec<Entity> = world
                .query_filtered::<(Entity, &Transform), bevy_ecs::query::With<SurveillanceCameraMonitor>>()
                .iter(world)
                .filter(|(_, xform)| xform.grid() == Some(grid))
                .map(|(e, _)| e)
                .collect();
            for uid in monitors {
                if ui_open(world, uid) {
                    send_camera_map_update(world, uid);
                }
            }
        },
    );
    world.subscribe::<SurveillanceCameraMonitor, BoundUiOpened>(|world, uid, event| {
        if event.key != MONITOR_UI_KEY {
            return;
        }
        let actor = event.actor;
        add_viewer(world, uid, actor);
        send_camera_map_update(world, uid);
    });
    world.subscribe::<SurveillanceCameraMonitor, BoundUiClosed>(|world, uid, event| {
        if event.key != MONITOR_UI_KEY {
            return;
        }
        let actor = event.actor;
        remove_viewer(world, uid, actor);
    });
}
