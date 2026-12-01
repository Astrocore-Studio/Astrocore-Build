//! Аплинк Синдиката: магазин-аплинк в КПК с кодом на звонке, команда `adduplink`, ящик
//! излишков. Образец — `Content.Server/Traitor/Uplink` SS14 @ 2f4a2aad; подмодули
//! повторяют его системы.
//!
//! Нет пока: имплантов (запасной имплант-аплинк).

pub mod command;
pub mod surplus;
pub mod system;

pub use surplus::SurplusBundle;
pub use system::{AddUplinkResult, TELECRYSTAL, add_uplink, code_text, find_uplink_target};

use bevy_ecs::world::World;

use crate::Side;

pub fn install(world: &mut World, side: Side) {
    surplus::register(world);
    if !side.is_server() {
        return;
    }
    surplus::install(world);
    command::install(world);
}

#[cfg(test)]
mod tests;
