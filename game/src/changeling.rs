//! Генокрад: хранит личности поглощённых (копии тел на карте-хранилище), поглощает мёртвых
//! гуманоидов ради личности и ДНК, превращается в них (окно — `crate::changeling_ui`),
//! принимает форму ужаса за ДНК, растворяет путы, жалом берёт ДНК живых, уходит в
//! регенеративный стазис, в последний шанс становится слизнем и занимает труп,
//! отращивает одежду из плоти; клонер ДНК переносит облик одного гуманоида на другого.
//! Образец — `Content.Shared/Changeling`, `Content.Server/Changeling` SS14 @ 2f4a2aad;
//! подмодули повторяют их части.
//!
//! Цели — `objectives`; правило — прототипы (`ChangelingRule`, выбор антагонистов и
//! случайные цели), своей системы у него, как и в SS14, нет.
//! Нет пока: генокрада из космоса (метеор, `SpaceChangeling`).

pub mod abilities;
pub mod cloner;
pub mod components;
pub mod devour;
pub mod flesh_clothing;
pub mod horror;
pub mod identity;
pub mod objectives;
pub mod stasis;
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
    stasis::install(world);
    flesh_clothing::install(world);
    cloner::install(world);
    objectives::install(world);
}

#[cfg(test)]
mod tests;
