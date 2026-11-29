//! Виды реакций реагентов на тайле: разлив в лужу (всегда и только к уже лежащей луже), смыв
//! луж в воду, появление сущностей, чистка декалей, вскрытие пола, нагрев горящей клетки
//! горючим и тушение огня. Образец — `SpillTileReaction`, `SpillIfPuddlePresentTileReaction`,
//! `CleanTileReaction`, `CreateEntityTileReaction`, `CleanDecalsReaction`, `PryTileReaction`,
//! `FlammableTileReaction`, `ExtinguishTileReaction` (Content.Server/Chemistry/TileReactions)
//! SS14 @ 2f4a2aad.

use std::sync::Arc;

use astrocore_data::DataNode;
use astrocore_map::{EntityCoordinates, MapGrid, SpawnWorldExt, TileRef};
use astrocore_math::Vec2;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use crate::Side;
use crate::entity_effects::{number, text};
use crate::fixed_point::FixedPoint2;
use crate::puddle::Puddle;
use crate::solution::{ReagentData, ReagentId, Solution};
use crate::solution_container as containers;
use crate::tile_reactions::{TileReactionKind, TileReactionsWorldExt};
use crate::whitelist::EntityWhitelist;

/// Раствор одного реагента с данными.
fn single(reagent: &str, volume: FixedPoint2, data: &[ReagentData]) -> Solution {
    let mut solution = Solution::default();
    solution.add_reagent(
        ReagentId {
            prototype: reagent.to_owned(),
            data: data.to_vec(),
        },
        volume,
    );
    solution
}

fn anchored(world: &World, tile: TileRef) -> Vec<Entity> {
    world
        .get::<MapGrid>(tile.grid)
        .map(|g| g.anchored_at(tile.coord).to_vec())
        .unwrap_or_default()
}

/// Разлить реагент на клетку (`SpillTileReaction`).
#[derive(Debug)]
pub struct Spill;

impl TileReactionKind for Spill {
    fn react(
        &self,
        world: &mut World,
        tile: TileRef,
        reagent: &str,
        volume: FixedPoint2,
        data: &[ReagentData],
    ) -> FixedPoint2 {
        let spill = single(reagent, volume, data);
        match crate::puddle::try_spill_at_tile(world, tile, &spill, false, false) {
            Some(_) => volume,
            None => FixedPoint2::ZERO,
        }
    }
}

/// Разлить, только если на клетке уже лужа (`SpillIfPuddlePresentTileReaction`).
#[derive(Debug)]
pub struct SpillIfPuddlePresent;

impl TileReactionKind for SpillIfPuddlePresent {
    fn react(
        &self,
        world: &mut World,
        tile: TileRef,
        reagent: &str,
        volume: FixedPoint2,
        data: &[ReagentData],
    ) -> FixedPoint2 {
        if crate::puddle::puddle_at(world, tile.grid, tile.coord).is_none() {
            return FixedPoint2::ZERO;
        }
        Spill.react(world, tile, reagent, volume, data)
    }
}

/// Превратить лужи клетки в воду (`CleanTileReaction`).
#[derive(Debug)]
pub struct Clean {
    /// Цена очистки единицы (`cleanCost`).
    pub clean_amount_multiplier: f32,
    /// Чем заменить (`reagent`).
    pub replacement_reagent: String,
}

impl TileReactionKind for Clean {
    fn react(
        &self,
        world: &mut World,
        tile: TileRef,
        reagent: &str,
        volume: FixedPoint2,
        _: &[ReagentData],
    ) -> FixedPoint2 {
        // Очистить можно больше, чем израсходовать.
        let total = volume.div_f32(self.clean_amount_multiplier);
        let mut purge_amount = total;
        for entity in anchored(world, tile) {
            let Some(name) = world.get::<Puddle>(entity).map(|p| p.solution_name.clone()) else {
                continue;
            };
            let Some((soln, _)) = containers::solution_named(world, entity, &name) else {
                continue;
            };
            let purgeable = containers::split_solution_without(
                world,
                soln,
                purge_amount,
                &[self.replacement_reagent.as_str(), reagent],
            );
            purge_amount -= purgeable.volume;
            containers::try_add_solution(
                world,
                soln,
                &Solution::of(&self.replacement_reagent, purgeable.volume),
            );
            if purgeable.volume <= FixedPoint2::ZERO {
                break;
            }
        }
        (total - purge_amount).scale(self.clean_amount_multiplier)
    }
}

/// Создать сущность в клетке (`CreateEntityTileReaction`).
#[derive(Debug)]
pub struct CreateEntity {
    pub entity: String,
    pub usage: FixedPoint2,
    /// Сколько подходящих под белый список уже может стоять в клетке (`maxOnTile`).
    pub max_on_tile: i32,
    pub whitelist: Option<EntityWhitelist>,
    pub random_offset_max: f32,
}

impl TileReactionKind for CreateEntity {
    fn react(
        &self,
        world: &mut World,
        tile: TileRef,
        _: &str,
        volume: FixedPoint2,
        _: &[ReagentData],
    ) -> FixedPoint2 {
        if volume < self.usage {
            return FixedPoint2::ZERO;
        }
        if let Some(whitelist) = &self.whitelist {
            // Статичное в клетке — закреплённое на ней.
            let mut count = 0;
            for entity in anchored(world, tile) {
                if whitelist.is_valid(world, entity) {
                    count += 1;
                }
                if count >= self.max_on_tile {
                    return FixedPoint2::ZERO;
                }
            }
        }
        let (x, y) = {
            let mut rng = crate::random::random(world);
            let span = self.random_offset_max * 2.0;
            (
                rng.next_f32() * span - self.random_offset_max,
                rng.next_f32() * span - self.random_offset_max,
            )
        };
        let at = EntityCoordinates::on_level(
            tile.grid,
            tile.coord.center() + Vec2::new(x, y),
            tile.coord.z,
        );
        let _ = world.spawn_attached(&self.entity, at);
        self.usage
    }
}

/// Стереть смываемые декали клетки (`CleanDecalsReaction`).
#[derive(Debug)]
pub struct CleanDecals {
    /// Расход на одну декаль (`cleanCost`).
    pub clean_cost: FixedPoint2,
}

impl TileReactionKind for CleanDecals {
    fn react(
        &self,
        world: &mut World,
        tile: TileRef,
        _: &str,
        volume: FixedPoint2,
        _: &[ReagentData],
    ) -> FixedPoint2 {
        if volume <= self.clean_cost || world.get::<MapGrid>(tile.grid).is_none() {
            return FixedPoint2::ZERO;
        }
        let Some(mut decals) = world.get::<crate::decals::GridDecals>(tile.grid).cloned() else {
            return FixedPoint2::ZERO;
        };
        // Очень щедрая рамка: клетка, расширенная на полклетки и сдвинутая на полклетки вниз-влево.
        let min = Vec2::new(tile.coord.x as f32 - 1.0, tile.coord.y as f32 - 1.0);
        let max = Vec2::new(tile.coord.x as f32 + 1.0, tile.coord.y as f32 + 1.0);
        let inside: Vec<_> = decals
            .decals
            .iter()
            .filter(|(_, d)| {
                let c = d.coordinates;
                c.x >= min.x && c.y >= min.y && c.x <= max.x && c.y <= max.y
            })
            .map(|(key, d)| (*key, d.cleanable))
            .collect();
        let mut amount = FixedPoint2::ZERO;
        for (key, cleanable) in inside {
            if !cleanable {
                continue;
            }
            if amount + self.clean_cost > volume {
                break;
            }
            decals.remove(key);
            amount += self.clean_cost;
        }
        if amount > FixedPoint2::ZERO {
            world.entity_mut(tile.grid).insert(decals);
        }
        amount
    }
}

/// Вскрыть пол, как ломом (`PryTileReaction`, `TileSystem.PryTile`).
#[derive(Debug)]
pub struct Pry;

impl TileReactionKind for Pry {
    fn react(
        &self,
        world: &mut World,
        tile: TileRef,
        _: &str,
        volume: FixedPoint2,
        _: &[ReagentData],
    ) -> FixedPoint2 {
        if tile.tile.type_id != 0 {
            let name = world
                .get_resource::<astrocore_map::TileDefinitions>()
                .and_then(|d| d.get(tile.tile.type_id))
                .map(|d| d.id.clone());
            let can_crowbar = name
                .and_then(|n| crate::floor_tile::tile_def(world, &n))
                .is_some_and(|d| d.deconstruct_tools.iter().any(|t| t == "Prying"));
            if can_crowbar {
                crate::floor_tile::deconstruct_tile(world, tile.grid, tile.coord, true);
            }
        }
        volume
    }
}

/// Горючее над огнём разогревает клетку (`FlammableTileReaction`).
#[derive(Debug)]
pub struct Flammable {
    pub temperature_multiplier: f32,
}

impl TileReactionKind for Flammable {
    fn react(
        &self,
        world: &mut World,
        tile: TileRef,
        _: &str,
        volume: FixedPoint2,
        _: &[ReagentData],
    ) -> FixedPoint2 {
        if volume <= FixedPoint2::ZERO || tile.tile.type_id == 0 {
            return FixedPoint2::ZERO;
        }
        if crate::atmos::tile_mixture(world, tile.grid, tile.coord).is_none()
            || !crate::atmos::is_hotspot_active(world, tile.grid, tile.coord)
        {
            return FixedPoint2::ZERO;
        }
        let added = (self.temperature_multiplier * volume.float()).max(1.0);
        crate::atmos::with_tile_mixture(world, tile.grid, tile.coord, |air| {
            air.set_temperature(air.temperature() + added);
        });
        crate::atmos::react_tile_at(world, tile.grid, tile.coord);
        volume
    }
}

/// Гасит огонь клетки и остужает её воздух (`ExtinguishTileReaction`). Как в SS14: из двух
/// вариантов остывания (на 1000 × охлаждение и в охлаждение раз) берётся меньшая температура,
/// так что ниже 4000 K воздух клетки остывает до температуры космоса.
#[derive(Debug)]
pub struct Extinguish {
    pub cooling_temperature: f32,
}

impl TileReactionKind for Extinguish {
    fn react(
        &self,
        world: &mut World,
        tile: TileRef,
        _: &str,
        volume: FixedPoint2,
        _: &[ReagentData],
    ) -> FixedPoint2 {
        if volume <= FixedPoint2::ZERO || tile.tile.type_id == 0 {
            return FixedPoint2::ZERO;
        }
        if crate::atmos::tile_mixture(world, tile.grid, tile.coord).is_none()
            || !crate::atmos::is_hotspot_active(world, tile.grid, tile.coord)
        {
            return FixedPoint2::ZERO;
        }
        let cooling = self.cooling_temperature;
        crate::atmos::with_tile_mixture(world, tile.grid, tile.coord, |air| {
            let t = air.temperature();
            air.set_temperature(
                (t - cooling * 1000.0)
                    .min(t / cooling)
                    .max(crate::atmos::gas::TCMB),
            );
        });
        crate::atmos::react_tile_at(world, tile.grid, tile.coord);
        crate::atmos::hotspot_extinguish(world, tile.grid, tile.coord);
        // Как в SS14: вода не расходуется.
        FixedPoint2::ZERO
    }
}

fn amount(node: &DataNode, key: &str) -> Option<FixedPoint2> {
    number(node, key).map(FixedPoint2::from_f32)
}

pub fn install(world: &mut World, side: Side) {
    if !side.is_server() {
        return;
    }
    world.register_tile_reaction("SpillTileReaction", |_| Some(Arc::new(Spill)));
    world.register_tile_reaction("SpillIfPuddlePresentTileReaction", |_| {
        Some(Arc::new(SpillIfPuddlePresent))
    });
    world.register_tile_reaction("CleanTileReaction", |node| {
        Some(Arc::new(Clean {
            clean_amount_multiplier: number(node, "cleanCost").unwrap_or(0.25),
            replacement_reagent: text(node, "reagent").unwrap_or_else(|| "Water".to_owned()),
        }))
    });
    world.register_tile_reaction("CreateEntityTileReaction", |node| {
        let whitelist = node
            .get("maxOnTileWhitelist")
            .and_then(|n| astrocore_data::from_node::<EntityWhitelist>(n).ok());
        Some(Arc::new(CreateEntity {
            entity: text(node, "entity")?,
            usage: amount(node, "usage").unwrap_or(FixedPoint2::new(1)),
            max_on_tile: number(node, "maxOnTile").map_or(1, |v| v as i32),
            whitelist,
            random_offset_max: number(node, "randomOffsetMax").unwrap_or(0.0),
        }))
    });
    world.register_tile_reaction("CleanDecalsReaction", |node| {
        Some(Arc::new(CleanDecals {
            clean_cost: amount(node, "cleanCost").unwrap_or(FixedPoint2::from_cents(25)),
        }))
    });
    world.register_tile_reaction("PryTileReaction", |_| Some(Arc::new(Pry)));
    world.register_tile_reaction("FlammableTileReaction", |node| {
        Some(Arc::new(Flammable {
            temperature_multiplier: number(node, "temperatureMultiplier").unwrap_or(1.15),
        }))
    });
    world.register_tile_reaction("ExtinguishTileReaction", |node| {
        Some(Arc::new(Extinguish {
            cooling_temperature: number(node, "coolingTemperature").unwrap_or(2.0),
        }))
    });
}

#[cfg(test)]
mod tests;
