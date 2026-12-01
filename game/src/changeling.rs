//! Генокрад: хранит личности поглощённых (копии тел на карте-хранилище), поглощает мёртвых
//! гуманоидов ради личности и ДНК. Образец — `Content.Shared/Changeling`,
//! `Content.Server/Changeling` SS14 @ 2f4a2aad; подмодули повторяют их части.
//!
//! Нет пока: превращения и окна выбора облика, способностей (форма ужаса, последний шанс,
//! плоть-одежда, растворение, регенеративный стазис, клонер), целей и правила.

pub mod components;
pub mod devour;
pub mod identity;

pub use components::{
    ChangelingDevour, ChangelingDevoured, ChangelingDevouredEvent, ChangelingGotDevoured,
    ChangelingIdentity, ChangelingIdentityData, ChangelingStoredIdentity, RecentlyDevoured,
};

use bevy_ecs::world::World;

use crate::Side;

pub fn install(world: &mut World, side: Side) {
    components::register(world);
    if !side.is_server() {
        return;
    }
    identity::install(world);
    devour::install(world);
}

#[cfg(test)]
mod tests;
