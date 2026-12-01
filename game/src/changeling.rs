//! Генокрад: хранит личности поглощённых (копии тел на карте-хранилище), поглощает мёртвых
//! гуманоидов ради личности и ДНК, превращается в них (окно — `crate::changeling_ui`),
//! принимает форму ужаса за ДНК, растворяет путы, жалом берёт ДНК живых.
//! Образец — `Content.Shared/Changeling`, `Content.Server/Changeling` SS14 @ 2f4a2aad;
//! подмодули повторяют их части.
//!
//! Нет пока: последнего шанса (слизень), плоти-одежды, регенеративного стазиса, клонера,
//! целей и правила.

pub mod abilities;
pub mod components;
pub mod devour;
pub mod horror;
pub mod identity;
pub mod transform;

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
    transform::install(world);
    horror::install(world);
    abilities::install(world);
}

#[cfg(test)]
mod tests;
