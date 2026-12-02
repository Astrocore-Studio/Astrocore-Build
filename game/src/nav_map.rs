//! Навигационная карта станции: чанки клеток грида с полом, стенами и шлюзами, маяки,
//! передача клиенту частями. Образец — `Content.Shared/Pinpointer` (`NavMapSystem`,
//! `NavMapComponent`, маяки), `Content.Server/Pinpointer/ServerNavMapSystem.cs`,
//! `Content.Client/Pinpointer/ClientNavMapSystem.cs` SS14 @ 2f4a2aad.
//!
//! - [`components`] — карта, чанки, маяки на карте, стены и двери для карты;
//! - [`geometry`] — что рисовать: пол, отрезки стен, прямоугольники шлюзов;
//! - [`beacons`] — маяки: текст, вид, настройка, ближайший маяк словами;
//! - [`server`] — сборка и обновление карты грида на сервере;
//! - [`net`] — состояние карты для клиента;
//! - [`regions`] — области карты: затравки, заливка, прямоугольники;
//! - [`render`] — картинка карты;
//! - [`station_map`] — карта станции: грид, смотрящие, карта оперативников.

pub mod beacons;
pub mod components;
pub mod geometry;
pub mod net;
pub mod regions;
pub mod render;
pub mod server;
pub mod station_map;

use astrocore_ecs::{EventWorldExt, RegistryWorldExt};
use astrocore_net::NetRegistryWorldExt;
use astrocore_ui::{BoundUiMessage, UiWorldExt};
use bevy_ecs::world::World;

pub use beacons::{
    ConfigurableNavMapBeacon, NAV_MAP_BEACON_UI_KEY, NavMapBeacon, NavMapBeaconConfigure,
    nearest_beacon_string, set_beacon_enabled, toggle_beacon,
};
pub use components::{NavMap, NavMapBeaconData, NavMapChunk, NavMapDoor, Wall};
pub use station_map::{
    NukeopsStationMap, STATION_MAP_UI_KEY, STATION_MAP_UI_KIND, StationMap, StationMapUser,
};

use crate::Side;

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<NavMapBeacon>();
    world.register_data_component::<ConfigurableNavMapBeacon>();
    world.register_data_component::<NavMapDoor>();
    world.register_data_component::<Wall>();
    world.register_net_component::<NavMap>();
    world.register_data_component::<StationMap>();
    world.register_net_component::<StationMap>();
    world.register_data_component::<NukeopsStationMap>();
    world.register_net_serde::<NavMapBeacon>();
    world.subscribe::<ConfigurableNavMapBeacon, crate::examine::Examined>(
        |world, entity, event| {
            if !event.is_in_details_range {
                return;
            }
            let Some(beacon) = world.get::<NavMapBeacon>(entity).cloned() else {
                return;
            };
            let text = beacons::examine_text(world, &beacon);
            event.push_markup(text, 0);
        },
    );
    if !side.is_server() {
        return;
    }
    world.register_ui_message::<NavMapBeaconConfigure>();
    world.subscribe::<ConfigurableNavMapBeacon, BoundUiMessage<NavMapBeaconConfigure>>(
        |world, entity, event| {
            let (actor, message) = (event.actor, event.message.clone());
            beacons::on_configure(world, entity, actor, &message);
        },
    );
    server::install(world);
    station_map::install(world);
}

#[cfg(test)]
mod tests;
