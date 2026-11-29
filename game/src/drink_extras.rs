//! Мелочи напитков и ёмкостей: пустая банка становится мусором (метка `Trash`), брошенное
//! получает урон при приземлении (стаканы бьются), запечатанная бутылка показывает печать до
//! первого открытия (как в SS14, внешний вид печати задаётся только при открытии), ёмкость при появлении наливается случайным реагентом из набора по
//! весам. Образец — `TrashOnSolutionEmptySystem`/`Component`, `DamageOnLandSystem`/
//! `Component`, `SealableSystem`/`Component`, `SolutionRandomFillSystem`,
//! `RandomFillSolutionComponent`, `WeightedRandomFillSolutionPrototype`,
//! `SharedRandomExtensions.Pick` SS14 @ 2f4a2aad.

use astrocore_data::DataNode;
use astrocore_ecs::{EventWorldExt, MapInit, RegistryWorldExt};
use astrocore_net::{AppearanceWorldExt, NetRegistryWorldExt};
use astrocore_prototypes::Prototypes;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::damage::{DamageSpecifier, DamageableWorldExt};
use crate::examine::{Examined, loc};
use crate::fixed_point::FixedPoint2;
use crate::openable::OpenableOpened;
use crate::solution::ReagentId;
use crate::solution_container::{self as containers, SolutionChanged};
use crate::tag::TagWorldExt;
use crate::throwing::Land;

/// Метка мусора (`TrashTag`).
pub const TRASH_TAG: &str = "Trash";
/// Ключ внешнего вида печати (`SealableVisuals.Sealed`).
pub const SEALABLE_VISUALS: &str = "enum.SealableVisuals.Sealed";

/// Пустое — мусор (`TrashOnSolutionEmptyComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TrashOnSolutionEmpty {
    #[serde(default)]
    pub solution: String,
}

/// Урон при приземлении (`DamageOnLandComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DamageOnLand {
    #[serde(default)]
    pub ignore_resistances: bool,
    pub damage: DamageSpecifier,
}

fn yes() -> bool {
    true
}
fn sealed_text() -> String {
    "sealable-component-on-examine-is-sealed".into()
}
fn unsealed_text() -> String {
    "sealable-component-on-examine-is-unsealed".into()
}

/// Печать (`SealableComponent`). Сетевой компонент.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sealable {
    #[serde(default = "yes")]
    pub sealed: bool,
    #[serde(default = "sealed_text")]
    pub examine_text_sealed: String,
    #[serde(default = "unsealed_text")]
    pub examine_text_unsealed: String,
}

fn solution_name() -> String {
    "solution".into()
}

/// Случайный налив (`RandomFillSolutionComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RandomFillSolution {
    #[serde(default = "solution_name")]
    pub solution: String,
    pub weighted_random_id: Option<String>,
}

fn check_solutions(world: &mut World, entity: Entity) {
    let Some(name) = world
        .get::<TrashOnSolutionEmpty>(entity)
        .map(|t| t.solution.clone())
    else {
        return;
    };
    let Some((_, solution)) = containers::solution_named(world, entity, &name) else {
        return;
    };
    if solution.volume <= FixedPoint2::ZERO {
        world.add_tag(entity, TRASH_TAG);
    } else {
        world.remove_tag(entity, TRASH_TAG);
    }
}

/// Запечатано ли (`IsSealed`).
pub fn is_sealed(world: &World, entity: Entity) -> bool {
    world.get::<Sealable>(entity).is_some_and(|s| s.sealed)
}

/// Выбрать реагент и количество из набора (`Pick`): набор по весам, реагент — поровну.
pub fn pick_fill(world: &mut World, node: &DataNode) -> Option<(String, FixedPoint2)> {
    let fills = node.get("fills")?.as_seq()?;
    let weights: Vec<f32> = fills
        .iter()
        .map(|f| crate::entity_effects::number(f, "weight").unwrap_or(0.0))
        .collect();
    let index = crate::random::random(world).pick_weighted(&weights)?;
    let fill = &fills[index];
    let quantity = crate::entity_effects::number(fill, "quantity")
        .map_or(FixedPoint2::ZERO, FixedPoint2::from_f32);
    let reagents: Vec<String> = fill
        .get("reagents")?
        .as_seq()?
        .iter()
        .filter_map(|r| r.as_str().map(str::to_owned))
        .collect();
    if reagents.is_empty() {
        return None;
    }
    let roll = crate::random::random(world).next_f32() * reagents.len() as f32;
    let index = (roll.ceil() as usize)
        .saturating_sub(1)
        .min(reagents.len() - 1);
    Some((reagents[index].clone(), quantity))
}

fn random_fill(world: &mut World, entity: Entity) {
    let Some(component) = world.get::<RandomFillSolution>(entity).cloned() else {
        return;
    };
    let Some(id) = component.weighted_random_id else {
        return;
    };
    let Some(node) = world
        .get_resource::<Prototypes>()
        .and_then(|p| p.resolved_node("weightedRandomFillSolution", &id))
        .cloned()
    else {
        return;
    };
    let Some((reagent, quantity)) = pick_fill(world, &node) else {
        return;
    };
    if crate::solution::reagents(world).get(&reagent).is_none() {
        return;
    }
    let Some((soln, _)) = containers::ensure_solution(world, entity, &component.solution) else {
        return;
    };
    containers::try_add_reagent(world, soln, ReagentId::new(reagent), quantity, None);
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<TrashOnSolutionEmpty>();
    world.register_data_component::<DamageOnLand>();
    world.register_data_component::<Sealable>();
    world.register_net_serde::<Sealable>();
    world.register_data_component::<RandomFillSolution>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<TrashOnSolutionEmpty, MapInit>(|world, entity, _| {
        check_solutions(world, entity)
    });
    world.subscribe::<TrashOnSolutionEmpty, SolutionChanged>(|world, entity, _| {
        check_solutions(world, entity);
    });
    world.subscribe::<DamageOnLand, Land>(|world, entity, _| {
        let Some(component) = world.get::<DamageOnLand>(entity).cloned() else {
            return;
        };
        world.change_damage(
            entity,
            &component.damage,
            component.ignore_resistances,
            true,
            None,
        );
    });
    // После закрытых ёмкостей: строка печати ниже строки «открыто».
    world.subscribe::<Sealable, Examined>(|world, entity, event| {
        if !event.is_in_details_range {
            return;
        }
        let Some(component) = world.get::<Sealable>(entity).cloned() else {
            return;
        };
        let key = if component.sealed {
            component.examine_text_sealed
        } else {
            component.examine_text_unsealed
        };
        let text = loc(world, &key, &[]);
        event.push_markup(text, 0);
    });
    world.subscribe::<Sealable, OpenableOpened>(|world, entity, _| {
        if let Some(mut component) = world.get_mut::<Sealable>(entity) {
            component.sealed = false;
        }
        world.set_appearance(entity, SEALABLE_VISUALS, false);
    });
    world.subscribe::<RandomFillSolution, MapInit>(|world, entity, _| random_fill(world, entity));
}

#[cfg(test)]
mod tests;
