//! Мутации растений: накопленная за шаг «сила мутаций» по таблице (`randomPlantMutationList`)
//! даёт шанс каждой мутации из неё (шанс больше единицы — несколько срабатываний); эффект
//! действует на растение, постоянные мутации запоминаются и действуют на плоды. Смена вида
//! переносит жизнь растения на новый вид. Образец — `PlantMutationSystem`,
//! `RandomPlantMutation`, `RandomPlantMutationListPrototype`,
//! `PlantChemicalsSystem.MutateRandomChemical`, `SharedPlantConsumeExudeGasSystem`
//! (`MutateRandom*Gasses`) SS14 @ 2f4a2aad.
//!
//! Как в SS14: при смене вида химия нового вида добавляется, а «врождённая» химия старого,
//! которой нет у нового, убирается.

use astrocore_data::DataNode;
use astrocore_ecs::{EventWorldExt, LifecycleWorldExt};
use astrocore_map::{SpawnWorldExt, TransformWorldExt};
use astrocore_prototypes::Prototypes;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::items;
use super::plant::{
    self, Plant, PlantChemQuantity, PlantChemicals, PlantConsumeExudeGas, PlantData,
};
use crate::entity_effects::{flag, number, parse_effect, text, try_apply_effect};
use crate::fixed_point::FixedPoint2;

/// Тип прототипа таблицы мутаций.
pub const TABLE_KIND: &str = "randomPlantMutationList";

/// Мутации растения изменились (`PlantMutationsChangedEvent`). Широковещательно.
#[derive(Debug, Clone, Copy)]
pub struct PlantMutationsChanged {
    pub plant: Entity,
}

/// Вид растения сменился (`PlantSpeciesChangedEvent`). Широковещательно.
#[derive(Debug, Clone)]
pub struct PlantSpeciesChanged {
    pub old_plant: Entity,
    pub new_plant: Entity,
    pub new_prototype: String,
}

/// Имя мутации (`Name`).
pub fn name(mutation: &DataNode) -> Option<String> {
    text(mutation, "name")
}

/// Строка осмотра (`Description`).
pub fn description(mutation: &DataNode) -> Option<String> {
    text(mutation, "description")
}

/// Действует на плоды (`AppliesToProduce`, по умолчанию да).
pub fn applies_to_produce(mutation: &DataNode) -> bool {
    flag(mutation, "appliesToProduce").unwrap_or(true)
}

/// Действует на растение (`AppliesToPlant`, по умолчанию да).
pub fn applies_to_plant(mutation: &DataNode) -> bool {
    flag(mutation, "appliesToPlant").unwrap_or(true)
}

/// Остаётся на растении (`Persists`, по умолчанию да).
pub fn persists(mutation: &DataNode) -> bool {
    flag(mutation, "persists").unwrap_or(true)
}

/// Применить эффект мутации к цели (`TryApplyEffect`).
pub fn apply_mutation_effect(world: &mut World, target: Entity, mutation: &DataNode) {
    let Some(node) = mutation.get("effect") else {
        return;
    };
    if let Some(effect) = parse_effect(world, node) {
        try_apply_effect(world, target, &effect, 1.0, None);
    }
}

/// Проверить мутации таблицы (`CheckRandomMutations`).
pub fn check_random_mutations(world: &mut World, plant_entity: Entity, table: &str, severity: f32) {
    if world.get::<Plant>(plant_entity).is_none() {
        return;
    }
    let Some(mutations) = world
        .get_resource::<Prototypes>()
        .and_then(|p| p.resolved_node(TABLE_KIND, table))
        .and_then(|n| n.get("mutations"))
        .and_then(DataNode::as_seq)
        .map(<[DataNode]>::to_vec)
    else {
        return;
    };
    for mutation in mutations {
        let odds = number(&mutation, "baseOdds").unwrap_or(0.0) * severity;
        let mut triggers = 0.0;
        // Шанс больше единицы — несколько попыток.
        while odds > triggers {
            let chance = odds - triggers;
            triggers += 1.0;
            if !crate::random::random(world).prob(chance.min(1.0)) {
                continue;
            }
            if applies_to_plant(&mutation) {
                apply_mutation_effect(world, plant_entity, &mutation);
            }
            if persists(&mutation)
                && let Some(mut core) = world.get_mut::<Plant>(plant_entity)
                && !core.mutations.iter().any(|m| name(m) == name(&mutation))
            {
                core.mutations.push(mutation.clone());
            }
        }
    }
    world.raise_broadcast(&mut PlantMutationsChanged {
        plant: plant_entity,
    });
}

/// Сменить вид, сохранив жизнь растения (`SpeciesChange`).
pub fn species_change(world: &mut World, old_plant: Entity, new_prototype: &str) {
    let Some(data) = world.get::<PlantData>(old_plant).cloned() else {
        return;
    };
    if data.mutation_prototypes.is_empty() {
        return;
    }
    let Some(snapshot) = items::clone_snapshot(world, old_plant, true) else {
        return;
    };
    let Some(at) = world.coordinates(old_plant) else {
        items::delete_snapshot(world, Some(snapshot));
        return;
    };
    let tray = plant::get_tray(world, old_plant);
    let place = match tray.and_then(|t| world.coordinates(t)) {
        Some(tray_at) => tray_at,
        None => at,
    };
    let Ok(new_plant) = world.spawn_attached(new_prototype, place) else {
        items::delete_snapshot(world, Some(snapshot));
        return;
    };
    items::apply_snapshot(world, Some(snapshot), new_plant, true);
    items::delete_snapshot(world, Some(snapshot));
    chemicals_species_change(world, new_plant, new_prototype);
    if let (Some(species), Some(mut core)) = (
        items::plant_component::<Plant>(world, None, Some(new_prototype)),
        world.get_mut::<Plant>(new_plant),
    ) {
        // Число стадий должно совпадать со спрайтом нового вида.
        core.growth_stages = species.growth_stages;
    }
    match tray {
        Some(tray) => super::tray::planting_plant_in_tray(world, tray, new_plant, None),
        None => plant::planting_plant(world, new_plant, None),
    }
    plant::force_update(world, new_plant);
    world.raise_broadcast(&mut PlantSpeciesChanged {
        old_plant,
        new_plant,
        new_prototype: new_prototype.to_owned(),
    });
    world.queue_delete(old_plant);
}

fn chemicals_species_change(world: &mut World, plant_entity: Entity, prototype: &str) {
    let Some(new_chems) = items::plant_component::<PlantChemicals>(world, None, Some(prototype))
    else {
        return;
    };
    let Some(mut chems) = world.get_mut::<PlantChemicals>(plant_entity) else {
        return;
    };
    for (id, quantity) in &new_chems.chemicals {
        chems.chemicals.entry(id.clone()).or_insert(*quantity);
    }
    chems
        .chemicals
        .retain(|id, q| new_chems.chemicals.contains_key(id) || !q.inherent);
}

/// Случайный новый реагент плодов (`MutateRandomChemical`).
pub fn mutate_random_chemical(world: &mut World, plant_entity: Entity, tables: &[String]) {
    if world.get::<PlantChemicals>(plant_entity).is_none() {
        return;
    }
    let nodes: Vec<DataNode> = {
        let Some(prototypes) = world.get_resource::<Prototypes>() else {
            return;
        };
        tables
            .iter()
            .filter_map(|t| {
                prototypes
                    .resolved_node("weightedRandomFillSolution", t)
                    .cloned()
            })
            .collect()
    };
    let weight_of = |node: &DataNode| -> f32 {
        node.get("fills")
            .and_then(DataNode::as_seq)
            .map(|fills| {
                fills
                    .iter()
                    .map(|f| number(f, "weight").unwrap_or(0.0))
                    .sum()
            })
            .unwrap_or(0.0)
    };
    let total: f32 = nodes.iter().map(weight_of).sum();
    if total <= 0.0 {
        return;
    }
    let selected = crate::random::random(world).next_f32() * total;
    let mut accumulated = 0.0;
    let mut chosen = None;
    for node in &nodes {
        accumulated += weight_of(node);
        if accumulated > selected {
            chosen = Some(node.clone());
            break;
        }
    }
    let Some(table) = chosen else {
        return;
    };
    let Some((chemical, quantity)) = crate::drink_extras::pick_fill(world, &table) else {
        return;
    };
    let roll = crate::random::random(world).next_f32();
    let amount = FixedPoint2::from_f32(roll * quantity.float()).max(FixedPoint2::EPSILON);
    let Some(mut chems) = world.get_mut::<PlantChemicals>(plant_entity) else {
        return;
    };
    let mut entry = match chems.chemicals.get(&chemical) {
        Some(existing) => PlantChemQuantity {
            min: existing.min,
            max: existing.max + amount,
            potency_divisor: 0.0,
            inherent: existing.inherent,
        },
        None => {
            // Пятая часть количества — немного защиты от невезения.
            let min = FixedPoint2::from_f32(quantity.float() / 5.0)
                .clamp(FixedPoint2::EPSILON, FixedPoint2::new(1));
            PlantChemQuantity {
                min,
                max: min + amount,
                potency_divisor: 0.0,
                inherent: false,
            }
        }
    };
    entry.potency_divisor = 100.0 / entry.max.float();
    chems.chemicals.insert(chemical, entry);
}

const GASES: [&str; crate::atmos::gas::GAS_COUNT] = crate::atmos::gas::GAS_NAMES;

/// Случайный выделяемый или поглощаемый газ (`MutateRandomExudeGasses`, `...Consume...`).
pub fn mutate_random_gas(world: &mut World, plant_entity: Entity, amount: f32, exude: bool) {
    if world.get::<PlantConsumeExudeGas>(plant_entity).is_none() {
        return;
    }
    let index = crate::random::random(world).range(0, GASES.len() as i32) as usize;
    let gas = GASES[index].to_owned();
    if let Some(mut gasses) = world.get_mut::<PlantConsumeExudeGas>(plant_entity) {
        let map = if exude {
            &mut gasses.exude_gasses
        } else {
            &mut gasses.consume_gasses
        };
        *map.entry(gas).or_insert(0.0) += amount;
    }
}

/// Сменить вид на случайный из мутаций вида (`PlantMutateSpeciesChange`).
pub fn random_species_change(world: &mut World, plant_entity: Entity) {
    let Some(data) = world.get::<PlantData>(plant_entity).cloned() else {
        return;
    };
    if data.mutation_prototypes.is_empty() {
        return;
    }
    let index =
        crate::random::random(world).range(0, data.mutation_prototypes.len() as i32) as usize;
    let target = data.mutation_prototypes[index].clone();
    species_change(world, plant_entity, &target);
}
