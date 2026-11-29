//! Меняющийся стакан: по главному реагенту раствора налива стакан берёт описание напитка и
//! имя «стакан …», пустой возвращает своё описание и имя; вид меняет клиент по
//! `SolutionContainerVisuals` (`metamorphic`). Образец — `TransformableContainerSystem`,
//! `TransformableContainerComponent` SS14 @ 2f4a2aad.

use astrocore_ecs::{EventWorldExt, MapInit, MetaData, RegistryWorldExt};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::examine::loc;
use crate::name_modifier::{RefreshNameModifiers, refresh_name_modifiers};
use crate::solution_container::{self as containers, SolutionChanged};

/// Меняющийся стакан (`TransformableContainerComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransformableContainer {
    #[serde(default)]
    pub initial_description: Option<String>,
    #[serde(default)]
    pub current_reagent: Option<String>,
    #[serde(default)]
    pub transformed: bool,
}

fn set_description(world: &mut World, entity: Entity, text: String) {
    if let Some(mut meta) = world.get_mut::<MetaData>(entity) {
        meta.description = Some(text);
    }
}

fn on_solution_change(world: &mut World, entity: Entity) {
    let Some(soln) = containers::fits_in_dispenser_solution(world, entity) else {
        return;
    };
    let Some(solution) = containers::solution(world, soln).cloned() else {
        return;
    };
    let Some(component) = world.get::<TransformableContainer>(entity).cloned() else {
        return;
    };
    // Опустел — назад.
    if component.current_reagent.is_some() && solution.contents.is_empty() {
        cancel_transformation(world, entity);
    }
    // Вид решает главный реагент.
    let primary = solution.primary_reagent().map(|r| r.prototype.clone());
    let current = world
        .get::<TransformableContainer>(entity)
        .and_then(|c| c.current_reagent.clone());
    if current.is_some() && current == primary {
        return;
    }
    if let Some(id) = primary.filter(|id| !id.trim().is_empty()) {
        let catalog = crate::solution::reagents(world);
        if let Some(info) = catalog.get(&id) {
            let description = loc(world, &info.desc, &[]);
            set_description(world, entity, description);
            if let Some(mut stored) = world.get_mut::<TransformableContainer>(entity) {
                stored.current_reagent = Some(id);
                stored.transformed = true;
            }
        }
    }
    refresh_name_modifiers(world, entity);
}

/// Вернуть исходное (`CancelTransformation`).
fn cancel_transformation(world: &mut World, entity: Entity) {
    let initial = {
        let Some(mut component) = world.get_mut::<TransformableContainer>(entity) else {
            return;
        };
        component.current_reagent = None;
        component.transformed = false;
        component.initial_description.clone()
    };
    refresh_name_modifiers(world, entity);
    if let Some(initial) = initial.filter(|d| !d.is_empty()) {
        set_description(world, entity, initial);
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<TransformableContainer>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<TransformableContainer, MapInit>(|world, entity, _| {
        if world
            .get::<TransformableContainer>(entity)
            .is_some_and(|c| c.initial_description.as_deref().is_none_or(str::is_empty))
        {
            let description = world.entity_description(entity);
            if let Some(mut component) = world.get_mut::<TransformableContainer>(entity) {
                component.initial_description = description;
            }
        }
    });
    world.subscribe::<TransformableContainer, SolutionChanged>(|world, entity, _| {
        on_solution_change(world, entity);
    });
    world.subscribe::<TransformableContainer, RefreshNameModifiers>(|world, entity, event| {
        let Some(id) = world
            .get::<TransformableContainer>(entity)
            .and_then(|c| c.current_reagent.clone())
        else {
            return;
        };
        let catalog = crate::solution::reagents(world);
        let Some(info) = catalog.get(&id) else {
            return;
        };
        let name = loc(world, &info.name, &[]);
        event.add_modifier(
            "transformable-container-component-glass",
            -1,
            vec![("reagent".to_owned(), LocArg::from(name))],
        );
    });
}

#[cfg(test)]
mod tests;
