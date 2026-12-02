//! Консоль мониторинга энергосети: устройства грида по группам (генераторы, СМЭС,
//! подстанции, АПЦ), суммы источников и нагрузок, источники и нагрузки выбранного
//! устройства, кабели на навигационной карте с сетью выбранного. Образец —
//! `Content.Server/Power/EntitySystems/PowerMonitoringConsoleSystem.cs`,
//! `Content.Shared/Power` (консоль, кабели) SS14 @ 2f4a2aad.
//!
//! - [`components`] — консоль, кабели, устройство, состояние и сообщение окна;
//! - [`system`] — устройства, наборы, кабели, показатели, окно.

pub mod components;
pub mod system;

use astrocore_ecs::{GameWorldExt, RegistryWorldExt, Update};
use astrocore_net::NetRegistryWorldExt;
use astrocore_ui::UiWorldExt;
use bevy_ecs::world::World;

pub use components::{
    POWER_MONITORING_UI_KEY, POWER_MONITORING_UI_KIND, PowerCableChunk,
    PowerMonitoringCableNetworks, PowerMonitoringConsole, PowerMonitoringConsoleEntry,
    PowerMonitoringConsoleGroup, PowerMonitoringConsoleMessage, PowerMonitoringConsoleState,
    PowerMonitoringDevice, PowerMonitoringDeviceMetaData,
};

use crate::Side;

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<PowerMonitoringConsole>();
    world.register_net_component::<PowerMonitoringConsole>();
    world.register_data_component::<PowerMonitoringCableNetworks>();
    world.register_net_component::<PowerMonitoringCableNetworks>();
    world.register_data_component::<PowerMonitoringDevice>();
    if !side.is_server() {
        return;
    }
    world.register_ui_message::<PowerMonitoringConsoleMessage>();
    system::install(world);
    world.add_game_systems(Update, system::update);
}

#[cfg(test)]
mod tests;
