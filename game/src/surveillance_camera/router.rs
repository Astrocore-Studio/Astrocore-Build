//! Пересылка пакетов сети устройств и роутер камер. Роутер пересылает пакет адресату (или
//! всем) на своей частоте передачи либо на заданной; роутер камер знает свою подсеть
//! (частоту камер), отвечает мониторам данными подсети, запоминает подключённые мониторы
//! и опрашивает камеры подсети; без питания забывает мониторы; без подсети её выбирают в
//! окне настройки (глаголом). Образец — `DeviceNetworkRouterSystem`,
//! `SurveillanceCameraRouterSystem` SS14 @ 2f4a2aad.

use astrocore_ecs::{EventWorldExt, MapInit};
use astrocore_ui::{BoundUiMessage, UiWorldExt};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{
    DeviceNetworkRouter, RoutablePayload, RoutedNetworkPayload, SETUP_ROUTER_UI_KEY,
    SurveillanceCameraConnect, SurveillanceCameraConnectRequest, SurveillanceCameraData,
    SurveillanceCameraHeartbeat, SurveillanceCameraHeartbeatRequest, SurveillanceCameraPing,
    SurveillanceCameraPingSubnet, SurveillanceCameraRouter, SurveillanceCameraSetupMessage,
    SurveillanceCameraSetupUiState, SurveillanceCameraSubnetConnect, SurveillanceCameraSubnetData,
    SurveillanceCameraSubnetDisconnect,
};
use crate::action_blocker::ActionBlockerWorldExt;
use crate::device_network::{DeviceNetwork, DeviceNetworkPacket, frequency_of, send_packet};
use crate::examine::loc;
use crate::verbs::{GetVerbs, Verb, VerbKind};

/// Отправить пакет через роутер (`SendPacketRouted`): пакет подписан отправителем, роутер
/// перешлёт его адресату `target` на частоте `override_frequency` (иначе своей).
#[allow(clippy::too_many_arguments)]
pub fn send_packet_routed<T: RoutablePayload>(
    world: &mut World,
    sender: Entity,
    mut data: T,
    router_address: Option<i32>,
    target_address: Option<i32>,
    override_frequency: Option<u32>,
    frequency: Option<u32>,
) {
    let Some(address) = world.get::<DeviceNetwork>(sender).map(|d| d.address) else {
        return;
    };
    data.set_sender(Some(address), sender);
    let payload = RoutedNetworkPayload {
        payload: data,
        override_frequency,
        override_network: None,
        target_address,
    };
    send_packet(world, sender, router_address, payload, frequency, None);
}

/// Переслать пакет (`OnRoutePayload`, `Reroute`).
fn reroute<T: Clone + Send + Sync + 'static>(
    world: &mut World,
    router: Entity,
    packet: &DeviceNetworkPacket<RoutedNetworkPayload<T>>,
) {
    let Some(device) = world.get::<DeviceNetwork>(router).cloned() else {
        return;
    };
    let routed = &packet.data;
    send_packet(
        world,
        router,
        routed.target_address,
        routed.payload.clone(),
        routed.override_frequency.or(device.transmit_frequency),
        Some(routed.override_network.unwrap_or(device.device_net_id.0)),
    );
}

fn register_route<T: Clone + Send + Sync + 'static>(world: &mut World) {
    world.subscribe::<DeviceNetworkRouter, DeviceNetworkPacket<RoutedNetworkPayload<T>>>(
        |world, router, packet| {
            let packet = packet.clone();
            reroute(world, router, &packet);
        },
    );
}

/// Окно настройки роутера (`UpdateSetupInterface`): без сетей на выбор или с подсетью —
/// закрыть.
fn update_setup_interface(world: &mut World, router: Entity) {
    let (Some(comp), Some(device)) = (
        world.get::<SurveillanceCameraRouter>(router).cloned(),
        world.get::<DeviceNetwork>(router).cloned(),
    ) else {
        return;
    };
    if comp.available_networks.is_empty() || comp.subnet_frequency_id.is_some() {
        world.close_ui_for_all(router, SETUP_ROUTER_UI_KEY);
        return;
    }
    let state = SurveillanceCameraSetupUiState {
        name: comp.subnet_name.clone(),
        network: device.receive_frequency.unwrap_or(0),
        networks: comp.available_networks.clone(),
        name_disabled: true,
        network_disabled: comp.subnet_frequency_id.is_some(),
    };
    world.set_ui_state(router, SETUP_ROUTER_UI_KEY, &state);
}

/// Опросить камеры подсети (`PingSubnet`).
fn ping_subnet(world: &mut World, router: Entity) {
    let Some(comp) = world.get::<SurveillanceCameraRouter>(router).cloned() else {
        return;
    };
    let payload = SurveillanceCameraPing {
        subnet: comp.subnet_name.clone(),
        sender_address: None,
        sender: None,
    };
    send_packet(
        world,
        router,
        None,
        payload,
        Some(comp.subnet_frequency),
        None,
    );
}

/// Подсеть из прототипа частоты (`OnMapInit`).
fn on_map_init(world: &mut World, router: Entity) {
    let Some(id) = world
        .get::<SurveillanceCameraRouter>(router)
        .and_then(|r| r.subnet_frequency_id.clone())
    else {
        return;
    };
    let Some(frequency) = frequency_of(world, &id) else {
        return;
    };
    let name = frequency_name(world, &id);
    let Some(mut comp) = world.get_mut::<SurveillanceCameraRouter>(router) else {
        return;
    };
    comp.subnet_frequency = frequency;
    comp.active = true;
    if comp.subnet_name.is_empty()
        && let Some(name) = name
    {
        comp.subnet_name = name;
    }
}

/// Название частоты из прототипа (`DeviceFrequencyPrototype.Name`).
pub fn frequency_name(world: &World, id: &str) -> Option<String> {
    let key = world
        .get_resource::<astrocore_prototypes::Prototypes>()?
        .resolved_node("deviceFrequency", id)?
        .get("name")?
        .as_str()?
        .to_owned();
    Some(loc(world, &key, &[]))
}

fn on_set_network(world: &mut World, router: Entity, network: i32) {
    let Some(comp) = world.get::<SurveillanceCameraRouter>(router).cloned() else {
        return;
    };
    let Some(id) = usize::try_from(network)
        .ok()
        .and_then(|i| comp.available_networks.get(i).cloned())
    else {
        return;
    };
    let Some(frequency) = frequency_of(world, &id) else {
        return;
    };
    if let Some(mut comp) = world.get_mut::<SurveillanceCameraRouter>(router) {
        comp.subnet_frequency_id = Some(id);
        comp.subnet_frequency = frequency;
        comp.active = true;
    }
    update_setup_interface(world, router);
}

pub(super) fn install(world: &mut World) {
    register_route::<SurveillanceCameraConnect>(world);
    register_route::<SurveillanceCameraConnectRequest>(world);
    register_route::<SurveillanceCameraHeartbeatRequest>(world);
    register_route::<SurveillanceCameraHeartbeat>(world);
    register_route::<SurveillanceCameraPing>(world);
    register_route::<SurveillanceCameraData>(world);
    world.subscribe::<SurveillanceCameraRouter, MapInit>(|world, router, _| {
        on_map_init(world, router);
    });
    world.subscribe::<SurveillanceCameraRouter, DeviceNetworkPacket<SurveillanceCameraSubnetConnect>>(
        |world, router, packet| {
            let address = packet.sender_address;
            if let Some(mut comp) = world.get_mut::<SurveillanceCameraRouter>(router) {
                comp.monitor_routes.insert(address);
            }
            ping_subnet(world, router);
        },
    );
    world.subscribe::<SurveillanceCameraRouter, DeviceNetworkPacket<SurveillanceCameraSubnetDisconnect>>(
        |world, router, packet| {
            let address = packet.sender_address;
            if let Some(mut comp) = world.get_mut::<SurveillanceCameraRouter>(router) {
                comp.monitor_routes.remove(&address);
            }
        },
    );
    world.subscribe::<SurveillanceCameraRouter, DeviceNetworkPacket<SurveillanceCameraPingSubnet>>(
        |world, router, packet| {
            let Some(comp) = world.get::<SurveillanceCameraRouter>(router).cloned() else {
                return;
            };
            let Some(id) = comp.subnet_frequency_id else {
                return;
            };
            let response = SurveillanceCameraSubnetData {
                subnet: comp.subnet_name,
                transmit_frequency: id,
            };
            let address = packet.sender_address;
            send_packet(world, router, Some(address), response, None, None);
        },
    );
    world.subscribe::<SurveillanceCameraRouter, crate::power::PowerChanged>(
        |world, router, event| {
            let powered = event.powered;
            if let Some(mut comp) = world.get_mut::<SurveillanceCameraRouter>(router) {
                comp.monitor_routes.clear();
                comp.active = powered;
            }
        },
    );
    world.subscribe::<SurveillanceCameraRouter, GetVerbs>(|world, router, event| {
        if event.kind != VerbKind::Alternative {
            return;
        }
        let user = event.user;
        if !world.can_interact(user, Some(router)) || !world.can_complex_interact(user) {
            return;
        }
        if world
            .get::<SurveillanceCameraRouter>(router)
            .is_none_or(|r| r.subnet_frequency_id.is_some())
        {
            return;
        }
        let text = loc(world, "surveillance-camera-setup", &[]);
        event
            .verbs
            .push(Verb::new(VerbKind::Alternative, text, move |world| {
                if world.open_ui(router, SETUP_ROUTER_UI_KEY, user) {
                    update_setup_interface(world, router);
                }
            }));
    });
    world.subscribe::<SurveillanceCameraRouter, BoundUiMessage<SurveillanceCameraSetupMessage>>(
        |world, router, event| {
            if event.key != SETUP_ROUTER_UI_KEY {
                return;
            }
            if let SurveillanceCameraSetupMessage::SetNetwork(network) = event.message {
                on_set_network(world, router, network);
            }
        },
    );
}
