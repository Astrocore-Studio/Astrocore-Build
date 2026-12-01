//! Шаттлы: каждый грид, кроме карт, — шаттл; включённый шаттл — свободное тело, которое
//! летает и вращается (ADR-0023 Build и движка) тягой двигателей и гироскопов, якорь
//! станции держит станцию на месте;
//! прыжок FTL — разгон, полёт по карте перехода, прибытие и перезарядка (ADR-0015, ADR-0023). Образец —
//! `Content.Server/Shuttles`, `Content.Shared/Shuttles` SS14 @ 2f4a2aad.
//!
//! Подмодули:
//! - `shuttle` — шаттл как тело (`ShuttleSystem`: появление грида, включение, трение);
//! - `console` — консоль шаттла, пилот, радар (`ShuttleConsoleSystem`, `RadarConsoleSystem`);
//! - `console_ftl` — экран карты и прыжки с консоли (`ShuttleConsoleSystem.FTL`);
//! - `drone` — консоль дрона, работающая через консоль шаттла станции
//!   (`ShuttleConsoleSystem.Drone`);
//! - `console_dock` — экран стыковки и ручная стыковка (`DockingSystem`, `GetAllDocks`);
//! - `mover` — полёт по вводу пилотов (`MoverController.HandleShuttleMovement`);
//! - `station_anchor` — якорь станции (`StationAnchorSystem`);
//! - `thruster` — двигатели и гироскопы (`ThrusterSystem`);
//! - `ftl` — прыжок FTL по стадиям (`ShuttleSystem.FasterThanLight`);
//! - `ftl_effects` — сбивание с ног, оставленное на месте, раздавливание при прибытии;
//! - `ftl_destinations` — назначения, маяки, зоны запрета, `CanFTL`;
//! - `impact` — удары гридов (`ShuttleSystem.Impact`);
//! - `iff` — опознавание гридов на радаре и консоль IFF (`ShuttleSystem.IFF`);
//! - `radar` — картинка радара консоли (`ShuttleNavControl`);
//! - `map_view` — картинка экрана карты консоли (`ShuttleMapControl`);
//! - `dock_view` — картинка экрана стыковки (`ShuttleDockControl`).

pub mod console;
pub mod console_dock;
pub mod console_ftl;
pub mod dock_view;
pub mod drone;
pub mod ftl;
pub mod ftl_destinations;
pub mod ftl_effects;
pub mod iff;
pub mod impact;
pub mod map_view;
pub mod mover;
pub mod radar;
pub mod shuttle;
pub mod station_anchor;
pub mod thruster;

pub use console::{Pilot, RadarConsole, ShuttleConsole};
pub use drone::DroneConsole;
pub use ftl::*;
pub use ftl_destinations::{FtlBeacon, FtlDestination, FtlExclusion, can_ftl, can_ftl_to};
pub use mover::PreventPilot;
pub use shuttle::{Shuttle, TILE_DENSITY_MULTIPLIER, disable, enable, toggle};
pub use station_anchor::StationAnchor;
pub use thruster::{Thruster, ThrusterType};

use astrocore_ecs::{GameWorldExt, RegistryWorldExt, Update};
use bevy_ecs::world::World;

use crate::Side;

pub fn install(world: &mut World, side: Side) {
    shuttle::register(world);
    station_anchor::register(world);
    thruster::register(world);
    console::register(world);
    console_ftl::register(world);
    console_dock::register(world);
    drone::register(world);
    iff::register(world);
    ftl_destinations::register(world);
    world.register_data_component::<PreventPilot>();
    if !side.is_server() {
        return;
    }
    shuttle::install(world);
    station_anchor::install(world);
    thruster::install(world);
    console::install(world);
    console_ftl::install(world);
    console_dock::install(world);
    drone::install(world);
    world.add_game_systems(Update, thruster::update);
    world.add_game_systems(Update, console::update);
    world.add_game_systems(Update, mover::handle_shuttle_movement);
    ftl::install(world);
    ftl_destinations::install(world);
    impact::install(world);
    iff::install(world);
}

#[cfg(test)]
mod tests;
