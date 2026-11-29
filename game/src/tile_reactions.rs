//! Реакции реагентов на тайле: при разливе каждый реагент раствора (с конца) отдаёт своим
//! реакциям (`tileReactions` прототипа, вид — по тегу `!type:`) свой объём, израсходованное
//! убирается из раствора. Реестр видов — как у эффектов (ADR-0018): неизвестные виды
//! считаются для проверки контента; сами виды — в `tile_reaction_kinds`. Образец —
//! `ReagentPrototype.ReactionTile`, `ITileReaction`, `SharedPuddleSystem.DoTileReactions`
//! SS14 @ 2f4a2aad.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use astrocore_data::DataNode;
use astrocore_map::TileRef;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;

use crate::fixed_point::FixedPoint2;
use crate::solution::{ReagentData, ReagentId, Solution};

/// Вид реакции на тайле (`ITileReaction`).
pub trait TileReactionKind: Send + Sync + fmt::Debug {
    /// Сколько израсходовано из `volume` реагента (`TileReact`).
    fn react(
        &self,
        world: &mut World,
        tile: TileRef,
        reagent: &str,
        volume: FixedPoint2,
        data: &[ReagentData],
    ) -> FixedPoint2;
}

type TileReactionParser = fn(&DataNode) -> Option<Arc<dyn TileReactionKind>>;

/// Виды реакций на тайле. Ресурс `World`.
#[derive(Resource, Default)]
pub struct TileReactionRegistry {
    parsers: BTreeMap<&'static str, TileReactionParser>,
    /// Разобранные реакции реагентов.
    cache: BTreeMap<String, Vec<Arc<dyn TileReactionKind>>>,
    /// Неизвестные виды и сколько раз встретились.
    pub unknown: BTreeMap<String, usize>,
}

/// Регистрация видов.
pub trait TileReactionsWorldExt {
    fn register_tile_reaction(&mut self, name: &'static str, parser: TileReactionParser);
}

impl TileReactionsWorldExt for World {
    fn register_tile_reaction(&mut self, name: &'static str, parser: TileReactionParser) {
        self.get_resource_or_insert_with(TileReactionRegistry::default)
            .parsers
            .insert(name, parser);
    }
}

/// Реакции реагента: из прототипа, при первом обращении.
pub fn reactions_of(world: &mut World, reagent: &str) -> Vec<Arc<dyn TileReactionKind>> {
    if let Some(cached) = world
        .get_resource::<TileReactionRegistry>()
        .and_then(|r| r.cache.get(reagent))
    {
        return cached.clone();
    }
    let nodes = crate::solution::reagents(world)
        .get(reagent)
        .map(|r| r.tile_reactions.clone())
        .unwrap_or_default();
    let mut list = Vec::new();
    let mut unknown = Vec::new();
    {
        let registry = world.get_resource_or_insert_with(TileReactionRegistry::default);
        for node in &nodes {
            let name = crate::entity_effects::tag(node).to_owned();
            match registry.parsers.get(name.as_str()).and_then(|p| p(node)) {
                Some(kind) => list.push(kind),
                None => unknown.push(name),
            }
        }
    }
    let mut registry = world.resource_mut::<TileReactionRegistry>();
    for name in unknown {
        *registry.unknown.entry(name).or_default() += 1;
    }
    registry.cache.insert(reagent.to_owned(), list.clone());
    list
}

/// Реакции раствора на тайле (`DoTileReactions`): реагенты с конца, израсходованное — вон.
pub fn do_tile_reactions(world: &mut World, tile: TileRef, solution: &mut Solution) {
    for index in (0..solution.contents.len()).rev() {
        let Some((id, quantity)) = solution.contents.get(index).cloned() else {
            continue;
        };
        let removed = reaction_tile(world, tile, &id, quantity);
        if removed <= FixedPoint2::ZERO {
            continue;
        }
        solution.remove_reagent(&id, removed, false);
    }
}

/// Реакции одного реагента (`ReactionTile`): сумма израсходованного, не больше объёма.
pub fn reaction_tile(
    world: &mut World,
    tile: TileRef,
    id: &ReagentId,
    volume: FixedPoint2,
) -> FixedPoint2 {
    let mut removed = FixedPoint2::ZERO;
    if tile.tile.type_id == 0 {
        return removed;
    }
    for reaction in reactions_of(world, &id.prototype) {
        removed += reaction.react(world, tile, &id.prototype, volume - removed, &id.data);
        // В SS14 — исключение; здесь — не больше объёма.
        if removed > volume {
            removed = volume;
        }
        if removed == volume {
            break;
        }
    }
    removed
}

#[cfg(test)]
mod tests;
