//! Камеры наблюдения: камеры, роутеры подсетей, мониторы и карта камер. Монитор находит
//! роутеры, подключается к подсети, просит камеру по адресу через роутер и показывает
//! зрителям мир вокруг неё (подписка на вид, ADR движка о видах); камеры с микрофоном
//! передают речь мониторам с динамиком. Образец — `Content.Server/SurveillanceCamera`,
//! `Content.Shared/SurveillanceCamera`, `DeviceNetworkRouterSystem` SS14 @ 2f4a2aad.
//!
//! - [`components`] — компоненты, пакеты, состояния и сообщения окон;
//! - [`router`] — пересылка пакетов и роутер подсети;
//! - [`camera`] — камера: ответы, зрители, вид, настройка, питание, ЭМИ;
//! - [`map`] — метки камер на гриде;
//! - [`monitor`] — монитор: подсети, переключение, «пульс», окно;
//! - [`audio`] — микрофон камеры и динамик монитора.
//!
//! Нет пока: включения камеры от касания (`CameraActiveOnCollide`, нужен глазу ИИ —
//! фаза 7.10).

pub mod audio;
pub mod camera;
pub mod components;
pub mod map;
pub mod monitor;
pub mod router;

use std::collections::HashMap;

use astrocore_ecs::{GameWorldExt, RegistryWorldExt, Update};
use astrocore_net::{NetEntity, NetEventWorldExt};
use astrocore_ui::UiWorldExt;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;

pub use components::{
    MONITOR_UI_KEY, MONITOR_UI_KIND, SETUP_CAMERA_UI_KEY, SETUP_ROUTER_UI_KEY, SETUP_UI_KIND,
    SurveillanceCamera, SurveillanceCameraMonitor, SurveillanceCameraMonitorMessage,
    SurveillanceCameraMonitorUiState, SurveillanceCameraRouter, SurveillanceCameraSetupMessage,
    SurveillanceCameraSetupUiState, SurveillanceCameraVisuals,
};
pub use map::{CameraMarker, SurveillanceCameraMap};
pub use monitor::SurveillanceCameraMonitorMapUpdate;

use crate::Side;

/// Последняя карта камер каждого монитора на клиенте.
#[derive(Resource, Debug, Default)]
pub struct CameraMapUpdates(pub HashMap<NetEntity, SurveillanceCameraMonitorMapUpdate>);

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<SurveillanceCamera>();
    world.register_data_component::<SurveillanceCameraRouter>();
    world.register_data_component::<SurveillanceCameraMonitor>();
    world.register_data_component::<components::DeviceNetworkRouter>();
    world.register_data_component::<audio::SurveillanceCameraMicrophone>();
    world.register_data_component::<audio::SurveillanceCameraSpeaker>();
    world.register_data_component_as::<components::SurveillanceCameraSprites>(
        "SurveillanceCameraVisuals",
    );
    world.register_net_event::<SurveillanceCameraMonitorMapUpdate>();
    if !side.is_server() {
        world.init_resource::<CameraMapUpdates>();
        world.subscribe_net_event::<SurveillanceCameraMonitorMapUpdate>(|world, event| {
            let Some(monitor) = event.event.monitor else {
                return;
            };
            let update = event.event.clone();
            world
                .resource_mut::<CameraMapUpdates>()
                .0
                .insert(monitor, update);
        });
        return;
    }
    world.register_ui_message::<SurveillanceCameraSetupMessage>();
    router::install(world);
    camera::install(world);
    map::install(world);
    monitor::install(world);
    audio::install(world);
    world.add_game_systems(Update, (map::update, monitor::update));
}

#[cfg(test)]
mod tests;
