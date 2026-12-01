//! Мониторинг экипажа: одиночный сервер сети устройств, сервер мониторинга, собирающий
//! состояния датчиков костюмов, и консоль с окном. Образец —
//! `Content.Server/Medical/CrewMonitoring`, `Content.Shared/Medical/CrewMonitoring`,
//! `SingletonDeviceNetServerSystem` SS14 @ 2f4a2aad.
//!
//! - [`singleton`] — одиночный сервер сети устройств станции;
//! - [`server`] — сервер мониторинга: приём, устаревание, рассылка;
//! - [`console`] — консоль и состояние её окна.

pub mod console;
pub mod server;
pub mod singleton;

use astrocore_ecs::{GameWorldExt, RegistryWorldExt, Update};
use bevy_ecs::world::World;

pub use console::{
    CREW_MONITORING_UI_KEY, CREW_MONITORING_UI_KIND, CrewMonitoringConsole, CrewMonitoringState,
};
pub use server::{BroadcastSuitSensorStatePayload, CrewMonitoringServer};
pub use singleton::SingletonDeviceNetServer;

use crate::Side;

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<SingletonDeviceNetServer>();
    world.register_data_component::<CrewMonitoringServer>();
    world.register_data_component::<CrewMonitoringConsole>();
    if !side.is_server() {
        return;
    }
    singleton::install(world);
    server::install(world);
    console::install(world);
    world.add_game_systems(Update, server::update);
}

#[cfg(test)]
mod tests;
