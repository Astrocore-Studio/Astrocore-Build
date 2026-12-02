//! Ядерные оперативники: правило режима (цель, брифинг, исходы, итоги, ограничения шаттлов
//! после объявления войны), оперативник, точки появления и шаттл оперативников. Бомба —
//! `nuke.rs`, карта аванпоста — правило с картой (`load_map_rule.rs`, `rule_grids.rs`).
//! Образец — `NukeopsRuleSystem`, `ServerNukeopsRuleSystem`, `Content.Shared/NukeOps`
//! SS14 @ 2f4a2aad.
//!
//! - [`components`] — правило, оперативник, точка появления, шаттл, исходы;
//! - [`rule`] — цель, брифинг, исходы и конец раунда, шаттлы;
//! - [`round_end_text`] — итоги раунда;
//! - [`war`] — объявление войны. Окно декларатора — `war_declarator_ui.rs`.
//!
//! Нет пока: значков оперативников, карты станции-цели у оперативников
//! (`NukeopsStationMap`).

pub mod components;
pub mod round_end_text;
pub mod rule;
pub mod war;

use astrocore_ecs::{EventWorldExt, RegistryWorldExt};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

pub use components::*;
pub use rule::{NUKEOPS_GAME_RULE, get_outpost, get_shuttle};

use crate::Side;
use crate::game_ticker::{GameRule, RoundEndTextAppend};

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<NukeopsRule>();
    world.register_data_component::<NukeOperative>();
    astrocore_net::NetRegistryWorldExt::register_net_serde::<NukeOperative>(world);
    world.register_data_component::<NukeOperativeSpawner>();
    world.register_data_component::<NukeOpsShuttle>();
    war::install(world, side);
    if !side.is_server() {
        return;
    }
    rule::install(world);
    world.subscribe_broadcast::<RoundEndTextAppend>(|world, event| {
        let mut rules: Vec<Entity> = world
            .query_filtered::<Entity, (
                bevy_ecs::query::With<NukeopsRule>,
                bevy_ecs::query::With<GameRule>,
            )>()
            .iter(world)
            .collect();
        rules.sort();
        for rule in rules {
            round_end_text::append_round_end_text(world, rule, event);
        }
    });
}

#[cfg(test)]
mod tests;
