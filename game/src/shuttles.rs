//! Шаттлы: каждый грид, кроме карт, — шаттл; включённый шаттл — свободное тело, которое
//! летает и вращается (ADR-0023 Build и движка) тягой двигателей и гироскопов, якорь
//! станции держит станцию на месте;
//! прыжок FTL — карта перехода и прибытие (ADR-0015). Образец —
//! `Content.Server/Shuttles`, `Content.Shared/Shuttles` SS14 @ 2f4a2aad.
//!
//! Подмодули:
//! - `shuttle` — шаттл как тело (`ShuttleSystem`: появление грида, включение, трение);
//! - `station_anchor` — якорь станции (`StationAnchorSystem`);
//! - `thruster` — двигатели и гироскопы (`ThrusterSystem`);
//! - `ftl` — прыжок FTL (`ShuttleSystem.FasterThanLight`).

pub mod ftl;
pub mod shuttle;
pub mod station_anchor;
pub mod thruster;

pub use ftl::*;
pub use shuttle::{Shuttle, TILE_DENSITY_MULTIPLIER, disable, enable, toggle};
pub use station_anchor::StationAnchor;
pub use thruster::{Thruster, ThrusterType};

use astrocore_ecs::{GameWorldExt, Update};
use bevy_ecs::world::World;

use crate::Side;

pub fn install(world: &mut World, side: Side) {
    shuttle::register(world);
    station_anchor::register(world);
    thruster::register(world);
    if !side.is_server() {
        return;
    }
    shuttle::install(world);
    station_anchor::install(world);
    thruster::install(world);
    world.add_game_systems(Update, thruster::update);
    ftl::install(world);
}

#[cfg(test)]
mod tests;
