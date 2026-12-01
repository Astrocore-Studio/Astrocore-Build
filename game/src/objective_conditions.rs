//! Простые условия целей: «код» (выполнено или нет — ставит система) и счётчик (сколько
//! сделано из числа цели). Образец — `CodeConditionSystem`, `CodeConditionComponent`,
//! `CounterConditionSystem`, `CounterConditionComponent` SS14 @ 2f4a2aad.

use astrocore_ecs::{EventWorldExt, RegistryWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::objectives::{ObjectiveGetProgress, find_objective, number_target};

/// Цель-«код» (`CodeConditionComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CodeCondition {
    pub completed: bool,
}

/// Цель-счётчик (`CounterConditionComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CounterCondition {
    pub count: i32,
}

/// Выполнена ли цель-«код» (`IsCompleted`).
pub fn is_code_completed(world: &World, objective: Entity) -> bool {
    world
        .get::<CodeCondition>(objective)
        .is_some_and(|c| c.completed)
}

/// Отметить цель-«код» (`SetCompleted`).
pub fn set_code_completed(world: &mut World, objective: Entity, completed: bool) {
    if let Some(mut c) = world.get_mut::<CodeCondition>(objective) {
        c.completed = completed;
    }
}

/// Отметить цель-«код» прототипа у разума существа (`SetCompleted(mob, prototype)`).
pub fn set_code_completed_for(world: &mut World, mob: Entity, prototype: &str, completed: bool) {
    let Some(mind) = crate::mind::mind_of(world, mob) else {
        return;
    };
    if let Some(objective) = find_objective(world, mind, prototype) {
        set_code_completed(world, objective, completed);
    }
}

/// Прибавить к счётчику (`IncreaseCount`).
pub fn increase_count(world: &mut World, objective: Entity) {
    if let Some(mut c) = world.get_mut::<CounterCondition>(objective) {
        c.count += 1;
    }
}

/// Доля счётчика от числа цели (`CounterConditionSystem.GetProgress`).
pub fn counter_progress(count: i32, target: i32) -> f32 {
    if target == 0 || count >= target {
        return 1.0;
    }
    count as f32 / target as f32
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<CodeCondition>();
    world.register_data_component::<CounterCondition>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<CodeCondition, ObjectiveGetProgress>(|world, objective, event| {
        event.progress = Some(if is_code_completed(world, objective) {
            1.0
        } else {
            0.0
        });
    });
    world.subscribe::<CounterCondition, ObjectiveGetProgress>(|world, objective, event| {
        let count = world
            .get::<CounterCondition>(objective)
            .map_or(0, |c| c.count);
        let target = number_target(world, objective);
        event.progress = Some(counter_progress(count, target));
    });
}
