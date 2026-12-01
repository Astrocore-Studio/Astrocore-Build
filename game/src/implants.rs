//! Импланты: подкожные импланты в контейнере носителя, имплантер, пересылка событий
//! носителя в импланты, виды имплантов (автоимплант, хранилище, заменяющий, спуск
//! действием, имплант-аплинк). Образец — `Content.Shared/Implants`,
//! `Content.Server/Implants` SS14 @ 2f4a2aad; подмодули повторяют их системы.
//!
//! Нет пока: щита разума (следующий шаг), радио-импланта, хамелеона, окна состояния
//! имплантера под рукой.

pub mod implanter;
pub mod kinds;
pub mod relay;
pub mod subdermal;

pub use implanter::{Implanter, ImplanterToggleMode};
pub use kinds::AutoImplant;
pub use subdermal::{
    IMPLANT_SLOT, ImplantImplanted, ImplantRemoved, Implanted, SubdermalImplant, add_implant,
    add_implants, force_implant, force_remove, implants_of, wipe_implants,
};

use bevy_ecs::world::World;

use crate::Side;

pub fn install(world: &mut World, side: Side) {
    subdermal::register(world);
    implanter::register(world);
    kinds::register(world);
    if !side.is_server() {
        return;
    }
    subdermal::install(world);
    implanter::install(world);
    kinds::install(world);
    relay::install(world);
}

#[cfg(test)]
mod tests;
