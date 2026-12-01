//! Космический дракон: призывает разломы карпов, ослабевает при их потере, без разломов
//! взрывается; режим «Дракон» — станционное событие с появлением в космосе, брифинг и
//! цель «зарядить разломы». Образец — `Content.Server/Dragon`, `Content.Shared/Dragon`,
//! `DragonRuleSystem`, `CarpRiftsConditionSystem` SS14 @ 2f4a2aad; подмодули
//! повторяют их части. Пожирание — `crate::devour`, вид разлома — `crate::dragon_view`.
//!
//! Нет пока: дыхания огнём (`ProjectileSpellEvent`), фракций NPC, ИИ карпов и
//! следования за драконом, окраски карпов под дракона.

pub mod components;
pub mod rift;
pub mod rule;
pub mod system;

pub use components::{
    CarpRiftsCondition, Dragon, DragonRift, DragonRiftState, DragonRule, RIFT_STATE_VISUALS,
    SPAWN_RIFT_EVENT,
};
pub use system::{delete_rifts, rift_charged, rift_destroyed};

use astrocore_ecs::{GameWorldExt, Update};
use bevy_ecs::world::World;

use crate::Side;

pub fn install(world: &mut World, side: Side) {
    components::register(world);
    if !side.is_server() {
        return;
    }
    system::install(world);
    rift::install(world);
    rule::install(world);
    world.add_game_systems(Update, (system::update, rift::update));
}

#[cfg(test)]
mod tests;
