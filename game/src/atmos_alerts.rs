//! Консоль тревог атмосферы: воздушные и пожарные тревоги грида консоли на навигационной
//! карте и списками, области датчиков воздушных тревог на карте, показания выбранной
//! тревоги, заглушение тревог на консоли, экран по худшей тревоге. Образец —
//! `Content.Server/Atmos/Consoles/AtmosAlertsComputerSystem.cs`,
//! `Content.Shared/Atmos/Consoles` SS14 @ 2f4a2aad.
//!
//! - [`components`] — консоль, устройство, состояние и сообщения окна;
//! - [`system`] — сбор устройств, тревоги, области, окно.

pub mod components;
pub mod system;

use astrocore_ecs::{GameWorldExt, RegistryWorldExt, Update};
use astrocore_net::NetRegistryWorldExt;
use astrocore_ui::UiWorldExt;
use bevy_ecs::world::World;

pub use components::{
    ATMOS_ALERTS_UI_KEY, ATMOS_ALERTS_UI_KIND, AtmosAlertsComputer, AtmosAlertsComputerEntry,
    AtmosAlertsComputerGroup, AtmosAlertsComputerMessage, AtmosAlertsComputerState,
    AtmosAlertsDevice, AtmosAlertsFocusDeviceData,
};

use crate::Side;

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<AtmosAlertsComputer>();
    world.register_net_component::<AtmosAlertsComputer>();
    world.register_data_component::<AtmosAlertsDevice>();
    if !side.is_server() {
        return;
    }
    world.register_ui_message::<AtmosAlertsComputerMessage>();
    system::install(world);
    world.add_game_systems(Update, system::update);
}

#[cfg(test)]
mod tests;
