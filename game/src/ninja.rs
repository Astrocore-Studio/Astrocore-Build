//! Космический ниндзя: костюм с невидимостью, звёздами, импульсом и отзывом катаны, перчатки
//! со способностями рукой (высасывание батарей, оглушение, взлом дверей), катана с рывком.
//! Образец — `Content.Shared/Ninja`, `Content.Server/Ninja` SS14 @ 2f4a2aad; подмодули
//! повторяют их части. Рывок — `crate::teleport_action`, действия катаны и привязка —
//! `crate::action_grant`.
//!
//! Нет пока: целей и взломов (кража исследований, угроза через консоль связи, массовый
//! арест, заряд-паук), правила и роли ниндзя.

pub mod abilities;
pub mod components;
pub mod gloves;
pub mod space_ninja;
pub mod suit;

pub use components::{
    BatteryDrainer, EmagProvider, ItemCreator, NinjaBatteryChanged, NinjaGloves, NinjaSuit,
    SpaceNinja, StunProvider,
};
pub use space_ninja::{is_ninja, ninja_battery, try_use_charge};

use astrocore_ecs::{GameWorldExt, Update};
use bevy_ecs::world::World;

use crate::Side;

pub fn install(world: &mut World, side: Side) {
    components::register(world);
    if !side.is_server() {
        return;
    }
    space_ninja::install(world);
    suit::install(world);
    gloves::install(world);
    abilities::install(world);
    world.add_game_systems(Update, space_ninja::update);
}

#[cfg(test)]
mod tests;
