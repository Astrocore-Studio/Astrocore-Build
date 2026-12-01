//! Камера: отвечает через роутер на подключение, на «ты жива?» и на опрос своей подсети
//! (только опрос от роутера её подсети) — если включена; питание включает и выключает;
//! выключенная отпускает всех зрителей и сообщает мониторам; зрителям виден мир вокруг
//! камеры; вид — выключена, включена, на неё смотрят; имя (до 32 знаков) и сеть задают в
//! окне настройки (глаголом, пока не заданы оба), журнал администратора; ЭМИ выключает до
//! конца выключения. Образец — `SurveillanceCameraSystem`, `SharedSurveillanceCameraSystem`
//! SS14 @ 2f4a2aad.
//!
//! Как в SS14: открытое окно настройки закрывается, когда заданы и имя, и сеть.

use astrocore_ecs::EventWorldExt;
use astrocore_loc::EntityNameWorldExt;
use astrocore_net::{Actor, AppearanceWorldExt, ViewSubscriberWorldExt};
use astrocore_ui::{BoundUiMessage, UiWorldExt};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{
    CAMERA_NAME_LIMIT, SETUP_CAMERA_UI_KEY, SurveillanceCamera, SurveillanceCameraConnect,
    SurveillanceCameraConnectRequest, SurveillanceCameraData, SurveillanceCameraDeactivate,
    SurveillanceCameraGetIsViewedExternally, SurveillanceCameraHeartbeat,
    SurveillanceCameraHeartbeatRequest, SurveillanceCameraPing, SurveillanceCameraRouter,
    SurveillanceCameraSetActiveAttempt, SurveillanceCameraSetupMessage,
    SurveillanceCameraSetupUiState, SurveillanceCameraVisuals, VISUALS_KEY,
};
use super::router::send_packet_routed;
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::device_network::{DeviceNetwork, DeviceNetworkPacket, frequency_of};
use crate::examine::loc;
use crate::verbs::{GetVerbs, Verb, VerbKind};

/// Имя камеры для монитора.
pub fn camera_name(world: &World, camera: Entity) -> String {
    match world.get::<SurveillanceCamera>(camera) {
        Some(comp) if comp.use_entity_name_as_camera_id => world.entity_name(camera),
        Some(comp) => comp.camera_id.clone(),
        None => String::new(),
    }
}

/// Смотрят ли на камеру (`IsGettingViewed`).
pub fn is_getting_viewed(world: &mut World, camera: Entity) -> bool {
    let Some(comp) = world.get::<SurveillanceCamera>(camera) else {
        return false;
    };
    if !comp.active_pvs_viewers.is_empty() || !comp.active_monitors.is_empty() {
        return true;
    }
    let mut event = SurveillanceCameraGetIsViewedExternally::default();
    world.raise(camera, &mut event);
    event.viewed
}

/// Вид камеры (`UpdateVisuals`).
pub fn update_visuals(world: &mut World, camera: Entity) {
    let Some(active) = world.get::<SurveillanceCamera>(camera).map(|c| c.active) else {
        return;
    };
    let mut key = if active {
        SurveillanceCameraVisuals::Active
    } else {
        SurveillanceCameraVisuals::Disabled
    };
    if is_getting_viewed(world, camera) {
        key = SurveillanceCameraVisuals::InUse;
    }
    world.set_appearance(camera, VISUALS_KEY, format!("{key:?}"));
}

fn session_of(world: &World, player: Entity) -> Option<Entity> {
    world.get::<Actor>(player).map(|a| a.session)
}

/// Выключить и отпустить всех (`Deactivate`).
fn deactivate(world: &mut World, camera: Entity) {
    let Some(comp) = world.get::<SurveillanceCamera>(camera).cloned() else {
        return;
    };
    remove_active_viewers(world, camera, &comp.active_pvs_viewers, None);
    let mut event = SurveillanceCameraDeactivate { camera };
    if let Some(mut stored) = world.get_mut::<SurveillanceCamera>(camera) {
        stored.active = false;
    }
    for monitor in &comp.active_monitors {
        world.raise(*monitor, &mut event);
    }
    if let Some(mut stored) = world.get_mut::<SurveillanceCamera>(camera) {
        stored.active_monitors.clear();
    }
    world.raise_broadcast(&mut event);
    update_visuals(world, camera);
}

/// Включить или выключить (`SetActive`).
pub fn set_active(world: &mut World, camera: Entity, setting: bool) {
    if world.get::<SurveillanceCamera>(camera).is_none() {
        return;
    }
    if setting {
        let mut attempt = SurveillanceCameraSetActiveAttempt::default();
        world.raise(camera, &mut attempt);
        if attempt.cancelled {
            return;
        }
        if let Some(mut comp) = world.get_mut::<SurveillanceCamera>(camera) {
            comp.active = true;
        }
    } else {
        deactivate(world, camera);
    }
    update_visuals(world, camera);
    super::map::update_camera_marker(world, camera);
}

/// Зритель видит вокруг камеры (`AddActiveViewer`).
pub fn add_active_viewer(
    world: &mut World,
    camera: Entity,
    player: Entity,
    monitor: Option<Entity>,
) {
    if !world
        .get::<SurveillanceCamera>(camera)
        .is_some_and(|c| c.active)
    {
        return;
    }
    let Some(session) = session_of(world, player) else {
        return;
    };
    world.add_view_subscriber(camera, session);
    if let Some(mut comp) = world.get_mut::<SurveillanceCamera>(camera) {
        comp.active_pvs_viewers.insert(player);
        if let Some(monitor) = monitor {
            comp.active_monitors.insert(monitor);
        }
    }
    update_visuals(world, camera);
}

/// Зрители видят вокруг камеры (`AddActiveViewers`); без зрителей — запомнить монитор.
pub fn add_active_viewers(
    world: &mut World,
    camera: Entity,
    players: &std::collections::BTreeSet<Entity>,
    monitor: Option<Entity>,
) {
    if !world
        .get::<SurveillanceCamera>(camera)
        .is_some_and(|c| c.active)
    {
        return;
    }
    for player in players {
        add_active_viewer(world, camera, *player, monitor);
    }
    if players.is_empty()
        && let Some(monitor) = monitor
    {
        if let Some(mut comp) = world.get_mut::<SurveillanceCamera>(camera) {
            comp.active_monitors.insert(monitor);
        }
        update_visuals(world, camera);
    }
}

/// Перевести зрителей на другую камеру (`SwitchActiveViewers`).
pub fn switch_active_viewers(
    world: &mut World,
    old_camera: Entity,
    new_camera: Entity,
    players: &std::collections::BTreeSet<Entity>,
    monitor: Option<Entity>,
) {
    let both_active = [old_camera, new_camera].iter().all(|c| {
        world
            .get::<SurveillanceCamera>(*c)
            .is_some_and(|c| c.active)
    });
    if !both_active {
        return;
    }
    if let Some(monitor) = monitor {
        if let Some(mut old) = world.get_mut::<SurveillanceCamera>(old_camera) {
            old.active_monitors.remove(&monitor);
        }
        if let Some(mut new) = world.get_mut::<SurveillanceCamera>(new_camera) {
            new.active_monitors.insert(monitor);
        }
    }
    for player in players {
        remove_active_viewer(world, old_camera, *player, None);
        add_active_viewer(world, new_camera, *player, None);
    }
}

/// Зритель больше не видит вокруг камеры (`RemoveActiveViewer`).
pub fn remove_active_viewer(
    world: &mut World,
    camera: Entity,
    player: Entity,
    monitor: Option<Entity>,
) {
    if world.get::<SurveillanceCamera>(camera).is_none() {
        return;
    }
    if let Some(session) = session_of(world, player) {
        world.remove_view_subscriber(camera, session);
    }
    if let Some(mut comp) = world.get_mut::<SurveillanceCamera>(camera) {
        comp.active_pvs_viewers.remove(&player);
        if let Some(monitor) = monitor {
            comp.active_monitors.remove(&monitor);
        }
    }
    update_visuals(world, camera);
}

/// Зрители больше не видят (`RemoveActiveViewers`); без зрителей — забыть монитор.
pub fn remove_active_viewers(
    world: &mut World,
    camera: Entity,
    players: &std::collections::BTreeSet<Entity>,
    monitor: Option<Entity>,
) {
    if world.get::<SurveillanceCamera>(camera).is_none() {
        return;
    }
    for player in players {
        remove_active_viewer(world, camera, *player, monitor);
    }
    if players.is_empty()
        && let Some(monitor) = monitor
    {
        if let Some(mut comp) = world.get_mut::<SurveillanceCamera>(camera) {
            comp.active_monitors.remove(&monitor);
        }
        update_visuals(world, camera);
    }
}

/// Окно настройки камеры (`UpdateSetupInterface`).
fn update_setup_interface(world: &mut World, camera: Entity) {
    let (Some(comp), Some(device)) = (
        world.get::<SurveillanceCamera>(camera).cloned(),
        world.get::<DeviceNetwork>(camera).cloned(),
    ) else {
        return;
    };
    if comp.name_set && comp.network_set {
        world.close_ui_for_all(camera, SETUP_CAMERA_UI_KEY);
        return;
    }
    let mut networks = comp.available_networks.clone();
    if networks.is_empty() {
        if let Some(receive) = device.receive_frequency_id.clone() {
            networks.push(receive);
            if let Some(mut stored) = world.get_mut::<SurveillanceCamera>(camera) {
                stored.available_networks.clone_from(&networks);
            }
        } else if !comp.network_set {
            world.close_ui_for_all(camera, SETUP_CAMERA_UI_KEY);
            return;
        }
    }
    let state = SurveillanceCameraSetupUiState {
        name: camera_name(world, camera),
        network: device.receive_frequency.unwrap_or(0),
        networks,
        name_disabled: comp.name_set,
        network_disabled: comp.network_set,
    };
    world.set_ui_state(camera, SETUP_CAMERA_UI_KEY, &state);
}

fn on_setup(
    world: &mut World,
    camera: Entity,
    actor: Entity,
    message: &SurveillanceCameraSetupMessage,
) {
    match message {
        SurveillanceCameraSetupMessage::SetName(name) => {
            if name.is_empty() || name.chars().count() > CAMERA_NAME_LIMIT {
                return;
            }
            if let Some(mut comp) = world.get_mut::<SurveillanceCamera>(camera) {
                comp.camera_id.clone_from(name);
                comp.name_set = true;
            }
            update_setup_interface(world, camera);
            let text = format!(
                "{} set the name of {} to \"{name}.\"",
                world.entity_name(actor),
                world.entity_name(camera)
            );
            add_admin_log(world, LogType::Chat, LogImpact::Low, &text, &[], &[]);
        }
        SurveillanceCameraSetupMessage::SetNetwork(network) => {
            let Some(id) = usize::try_from(*network).ok().and_then(|i| {
                world
                    .get::<SurveillanceCamera>(camera)?
                    .available_networks
                    .get(i)
                    .cloned()
            }) else {
                return;
            };
            let Some(frequency) = frequency_of(world, &id) else {
                return;
            };
            crate::device_network::set_receive_frequency(world, camera, Some(frequency));
            if let Some(mut comp) = world.get_mut::<SurveillanceCamera>(camera) {
                comp.network_set = true;
            }
            update_setup_interface(world, camera);
        }
    }
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<SurveillanceCamera, DeviceNetworkPacket<SurveillanceCameraConnectRequest>>(
        |world, camera, packet| {
            if !world
                .get::<SurveillanceCamera>(camera)
                .is_some_and(|c| c.active)
            {
                return;
            }
            let (router, target) = (packet.sender_address, packet.data.sender_address);
            let response = SurveillanceCameraConnect {
                sender_address: None,
                sender: None,
            };
            send_packet_routed(world, camera, response, Some(router), target, None, None);
        },
    );
    world.subscribe::<SurveillanceCamera, DeviceNetworkPacket<SurveillanceCameraHeartbeatRequest>>(
        |world, camera, packet| {
            if !world
                .get::<SurveillanceCamera>(camera)
                .is_some_and(|c| c.active)
            {
                return;
            }
            let (router, target) = (packet.sender_address, packet.data.sender_address);
            let response = SurveillanceCameraHeartbeat {
                sender_address: None,
                sender: None,
            };
            send_packet_routed(world, camera, response, Some(router), target, None, None);
        },
    );
    world.subscribe::<SurveillanceCamera, DeviceNetworkPacket<SurveillanceCameraPing>>(
        |world, camera, packet| {
            if !world
                .get::<SurveillanceCamera>(camera)
                .is_some_and(|c| c.active)
            {
                return;
            }
            let Some(router) = world.get::<SurveillanceCameraRouter>(packet.sender) else {
                return;
            };
            if router.subnet_name != packet.data.subnet {
                return;
            }
            let (router_address, target) = (packet.sender_address, packet.data.sender_address);
            let response = SurveillanceCameraData {
                name: camera_name(world, camera),
                subnet: String::new(),
                sender_address: None,
                sender: None,
            };
            send_packet_routed(
                world,
                camera,
                response,
                Some(router_address),
                target,
                None,
                None,
            );
        },
    );
    world.subscribe::<SurveillanceCamera, crate::power::PowerChanged>(|world, camera, event| {
        let powered = event.powered;
        set_active(world, camera, powered);
    });
    world.subscribe::<SurveillanceCamera, astrocore_ecs::EntityTerminating>(|world, camera, _| {
        deactivate(world, camera)
    });
    world.subscribe::<SurveillanceCamera, BoundUiMessage<SurveillanceCameraSetupMessage>>(
        |world, camera, event| {
            if event.key != SETUP_CAMERA_UI_KEY {
                return;
            }
            let (actor, message) = (event.actor, event.message.clone());
            on_setup(world, camera, actor, &message);
        },
    );
    world.subscribe::<SurveillanceCamera, GetVerbs>(|world, camera, event| {
        if event.kind != VerbKind::Alternative || !event.can_interact || !event.can_complex_interact
        {
            return;
        }
        if world
            .get::<SurveillanceCamera>(camera)
            .is_none_or(|c| c.name_set && c.network_set)
        {
            return;
        }
        let user = event.user;
        let text = loc(world, "surveillance-camera-setup", &[]);
        event
            .verbs
            .push(Verb::new(VerbKind::Alternative, text, move |world| {
                if world.open_ui(camera, SETUP_CAMERA_UI_KEY, user) {
                    update_setup_interface(world, camera);
                }
            }));
    });
    world.subscribe::<SurveillanceCamera, crate::emp::EmpPulse>(|world, camera, event| {
        if world
            .get::<SurveillanceCamera>(camera)
            .is_some_and(|c| c.active)
        {
            event.affected = true;
            event.disabled = true;
            set_active(world, camera, false);
        }
    });
    world.subscribe::<SurveillanceCamera, crate::emp::EmpDisabledRemoved>(|world, camera, _| {
        set_active(world, camera, true);
    });
}
