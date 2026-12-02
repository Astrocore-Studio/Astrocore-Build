//! Консоль мониторинга атмосферы: трубы грида консоли по сетям, слоям и цветам на
//! навигационной карте, устройства с отметками, показания датчиков труб. Образец —
//! `Content.Server/Atmos/Consoles/AtmosMonitoringConsoleSystem.cs`,
//! `Content.Shared/Atmos/Consoles` SS14 @ 2f4a2aad.
//!
//! - [`components`] — консоль, чанки труб, устройство, датчик, состояние окна;
//! - [`system`] — карта труб, устройства, окно.

pub mod components;
pub mod system;

use astrocore_ecs::{GameWorldExt, RegistryWorldExt, Update};
use astrocore_net::NetRegistryWorldExt;
use bevy_ecs::world::World;

pub use components::{
    ATMOS_MONITORING_UI_KEY, ATMOS_MONITORING_UI_KIND, AtmosDeviceNavMapData,
    AtmosMonitoringConsole, AtmosMonitoringConsoleDevice, AtmosMonitoringConsoleEntry,
    AtmosMonitoringConsoleState, AtmosMonitoringConsoleSubnet, AtmosPipeChunk, GasPipeSensor,
};

use crate::Side;

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<AtmosMonitoringConsole>();
    world.register_net_component::<AtmosMonitoringConsole>();
    world.register_data_component::<AtmosMonitoringConsoleDevice>();
    world.register_data_component::<GasPipeSensor>();
    if !side.is_server() {
        return;
    }
    system::install(world);
    world.add_game_systems(Update, system::update);
}

#[cfg(test)]
mod tests;
