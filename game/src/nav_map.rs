//! Навигационная карта станции: чанки клеток грида с полом, стенами и шлюзами, маяки,
//! передача клиенту частями. Образец — `Content.Shared/Pinpointer` (`NavMapSystem`,
//! `NavMapComponent`, маяки), `Content.Server/Pinpointer/ServerNavMapSystem.cs`,
//! `Content.Client/Pinpointer/ClientNavMapSystem.cs` SS14 @ 2f4a2aad.
//!
//! - [`components`] — карта, чанки, маяки на карте, стены и двери для карты;
//! - [`beacons`] — маяки: текст, вид, настройка, ближайший маяк словами;
//! - [`server`] — сборка и обновление карты грида на сервере;
//! - [`net`] — состояние карты для клиента.

pub mod beacons;
pub mod components;
pub mod net;
pub mod server;

use astrocore_ecs::{EventWorldExt, RegistryWorldExt};
use astrocore_net::NetRegistryWorldExt;
use astrocore_ui::{BoundUiMessage, UiWorldExt};
use bevy_ecs::world::World;

pub use beacons::{
    ConfigurableNavMapBeacon, NAV_MAP_BEACON_UI_KEY, NavMapBeacon, NavMapBeaconConfigure,
    nearest_beacon_string, set_beacon_enabled, toggle_beacon,
};
pub use components::{NavMap, NavMapBeaconData, NavMapChunk, NavMapDoor, Wall};

use crate::Side;

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<NavMapBeacon>();
    world.register_data_component::<ConfigurableNavMapBeacon>();
    world.register_data_component::<NavMapDoor>();
    world.register_data_component::<Wall>();
    world.register_net_component::<NavMap>();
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
}

#[cfg(test)]
mod tests;
