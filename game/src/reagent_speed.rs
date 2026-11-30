//! Ускорение реагентами: устройство при каждом использовании тратит из своего раствора
//! реагенты-модификаторы (по `cost` каждого) и меняет длительность действия; чем меньше
//! реагента нашлось, тем слабее эффект. Множитель меньше единицы ускоряет, больше —
//! замедляет. Образец — `ReagentSpeedSystem`, `ReagentSpeedComponent` SS14 @ 2f4a2aad.

use std::collections::BTreeMap;

use astrocore_ecs::RegistryWorldExt;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::fixed_point::FixedPoint2;
use crate::solution::ReagentId;
use crate::solution_container as containers;

fn five() -> FixedPoint2 {
    FixedPoint2::new(5)
}

/// Ускорение реагентами (`ReagentSpeedComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReagentSpeed {
    pub solution: String,
    #[serde(default = "five")]
    pub cost: FixedPoint2,
    /// Реагент → множитель длительности при полной чистоте.
    pub modifiers: BTreeMap<String, f32>,
}

/// Потратить реагенты и изменить длительность (`ApplySpeed`), секунды.
pub fn apply_speed(world: &mut World, entity: Entity, time: f64) -> f64 {
    let Some(speed) = world.get::<ReagentSpeed>(entity).cloned() else {
        return time;
    };
    let Some(solution) = containers::try_get_solution(world, entity, &speed.solution) else {
        return time;
    };
    let mut time = time;
    for (reagent, full_modifier) in &speed.modifiers {
        let used =
            containers::remove_reagent(world, solution, &ReagentId::new(reagent), speed.cost);
        let efficiency = (used / speed.cost).float();
        // Малая доза — слабее эффект.
        let reduction = (1.0 - full_modifier) * efficiency;
        let modifier = 1.0 - reduction;
        time *= f64::from(modifier);
    }
    time
}

pub fn install(world: &mut World) {
    world.register_data_component::<ReagentSpeed>();
}
