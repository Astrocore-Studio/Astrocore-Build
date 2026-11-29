//! Раствор сам пополняется заданными реагентами и сам очищается от всего, кроме оставляемых,
//! по равным промежуткам (продвинутая швабра, уборщик-бот, ёмкости с бесконечным содержимым).
//! Образец — `SolutionRegenerationComponent`, `SolutionRegenerationSystem`,
//! `SolutionPurgeComponent`, `SolutionPurgeSystem` SS14 @ 2f4a2aad.
//!
//! Как в SS14: работает только у сущности, которая сама держит раствор (`Solution` на ней),
//! а счёт идёт ровным шагом, даже когда раствор полон или пуст.

use astrocore_ecs::{EventWorldExt, GameTime, GameWorldExt, MapInit, RegistryWorldExt, Update};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::fixed_point::FixedPoint2;
use crate::solution::Solution;
use crate::solution_container::{self as containers, SolutionComponent};

fn one_second() -> f64 {
    1.0
}

/// Пополнение (`SolutionRegenerationComponent`). Времена — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SolutionRegeneration {
    pub generated: Solution,
    #[serde(default = "one_second")]
    pub duration: f64,
    #[serde(default, rename = "nextChargeTime")]
    pub next_regen_time: f64,
}

/// Очистка (`SolutionPurgeComponent`). Времена — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SolutionPurge {
    #[serde(default)]
    pub preserve: Vec<String>,
    pub quantity: FixedPoint2,
    #[serde(default = "one_second")]
    pub duration: f64,
    #[serde(default)]
    pub next_purge_time: f64,
}

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

fn update(world: &mut World) {
    let time = now(world);
    let due: Vec<(Entity, SolutionRegeneration)> = world
        .query::<(Entity, &SolutionRegeneration, &SolutionComponent)>()
        .iter(world)
        .filter(|(_, regen, _)| time >= regen.next_regen_time)
        .map(|(e, regen, _)| (e, regen.clone()))
        .collect();
    for (uid, regen) in due {
        // Шаг ровный, даже если полон.
        if let Some(mut stored) = world.get_mut::<SolutionRegeneration>(uid) {
            stored.next_regen_time += regen.duration;
        }
        let Some(available) = containers::solution(world, uid).map(Solution::available_volume)
        else {
            continue;
        };
        let amount = available.min(regen.generated.volume);
        if amount <= FixedPoint2::ZERO {
            continue;
        }
        let generated = if amount == regen.generated.volume {
            regen.generated.clone()
        } else {
            regen.generated.clone().split(amount)
        };
        containers::try_add_solution(world, uid, &generated);
    }

    let due: Vec<(Entity, SolutionPurge)> = world
        .query::<(Entity, &SolutionPurge, &SolutionComponent)>()
        .iter(world)
        .filter(|(_, purge, _)| time >= purge.next_purge_time)
        .map(|(e, purge, _)| (e, purge.clone()))
        .collect();
    for (uid, purge) in due {
        if let Some(mut stored) = world.get_mut::<SolutionPurge>(uid) {
            stored.next_purge_time += purge.duration;
        }
        let preserve: Vec<&str> = purge.preserve.iter().map(String::as_str).collect();
        containers::split_solution_without(world, uid, purge.quantity, &preserve);
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<SolutionRegeneration>();
    world.register_data_component::<SolutionPurge>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<SolutionRegeneration, MapInit>(|world, entity, _| {
        let next = now(world);
        if let Some(mut regen) = world.get_mut::<SolutionRegeneration>(entity) {
            regen.next_regen_time = next + regen.duration;
        }
    });
    world.subscribe::<SolutionPurge, MapInit>(|world, entity, _| {
        let next = now(world);
        if let Some(mut purge) = world.get_mut::<SolutionPurge>(entity) {
            purge.next_purge_time = next + purge.duration;
        }
    });
    world.add_game_systems(Update, update);
}

#[cfg(test)]
mod tests;
