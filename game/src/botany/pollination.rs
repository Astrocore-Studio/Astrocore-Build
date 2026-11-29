//! Тампон и пробоотборник. Тампон за 2 с берёт пыльцу (снимок генов) с растения, а с
//! пыльцой — опыляет следующее: свойства, химия, газы, мутации и признаки смешиваются
//! поровну случайно, гибрид разных видов чаще всего бесплоден; на тампоне остаётся пыльца
//! опылённого. Пробоотборник срезает с растения пакет семян с его генами, раня растение; иногда
//! растение помечается «образец взят» и второй раз не даётся. Образец — `BotanySwabSystem`,
//! `BotanySwabComponent`, `BotanySampleTakerSystem`, `BotanySampleTakerComponent`,
//! `PlantCrossPollinateEvent`, `PlantMutationSystem.Cross*`, подписки `OnCrossPollinate` систем
//! растений SS14 @ 2f4a2aad.

use std::collections::BTreeMap;

use astrocore_ecs::{ComponentShutdown, EventWorldExt, MetaData, RegistryWorldExt};
use astrocore_loc::LocArg;
use astrocore_map::TransformWorldExt;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use super::items::{self, plant_component};
use super::mutations::name as mutation_name;
use super::plant::{
    self, Plant, PlantAtmospheric, PlantChemicals, PlantConsumeExudeGas, PlantData, PlantGrowth,
    PlantHolder, PlantToxins, PlantWeedPest,
};
use super::traits::{self, PlantTraitSampled, PlantTraitSeedless};
use crate::do_after::{DoAfterArgs, DoAfterDone, DoAfterWorldExt};
use crate::examine::{Examined, loc};
use crate::interaction::AfterInteract;
use crate::popups::{PopupType, PopupWorldExt};

fn two() -> f32 {
    2.0
}

/// Тампон (`BotanySwabComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotanySwab {
    /// С.
    #[serde(default = "two")]
    pub swab_delay: f32,
    #[serde(default, rename = "plantId")]
    pub plant_proto_id: Option<String>,
    #[serde(skip)]
    pub plant_data: Option<Entity>,
}

/// Урон растению (`MinMax`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DamageRange {
    pub min: f32,
    pub max: f32,
}

fn sample_damage() -> DamageRange {
    DamageRange {
        min: 30.0,
        max: 50.0,
    }
}

fn one() -> i32 {
    1
}

fn sample_probability() -> f32 {
    0.3
}

/// Пробоотборник (`BotanySampleTakerComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotanySampleTaker {
    #[serde(default = "sample_damage")]
    pub sample_damage: DamageRange,
    #[serde(default = "one")]
    pub min_sample_stage: i32,
    #[serde(default = "sample_probability")]
    pub sample_probability: f32,
}

/// Опылили (`PlantCrossPollinateEvent`). На растении.
#[derive(Debug, Clone)]
pub struct PlantCrossPollinate {
    pub pollen_data: Entity,
    pub pollen_proto_id: Option<String>,
}

/// Взять образец (`PlantSampleAttemptEvent`). На растении.
#[derive(Debug, Clone, Copy)]
pub struct PlantSampleAttempt {
    pub sample: Entity,
    pub user: Entity,
    pub cancelled: bool,
}

/// Задержка тампона (`BotanySwabDoAfterEvent`).
#[derive(Debug, Clone, Copy)]
pub struct BotanySwabDoAfter;

fn coin(world: &mut World) -> bool {
    crate::random::random(world).prob(0.5)
}

/// Своё или пыльцы (`CrossFloat`, `CrossInt`).
fn cross<T: Copy>(world: &mut World, value: T, other: T) -> T {
    if coin(world) { value } else { other }
}

/// Мутации обоих — каждая с шансом половина, без повторов по имени (`CrossMutations`).
pub fn cross_mutations(
    world: &mut World,
    pollen: Entity,
    pollen_proto: Option<&str>,
    target: Entity,
) {
    let Some(pollen_core) = plant_component::<Plant>(world, Some(pollen), pollen_proto) else {
        return;
    };
    let Some(own) = world.get::<Plant>(target).map(|p| p.mutations.clone()) else {
        return;
    };
    let mut result = Vec::new();
    for mutation in own.into_iter().chain(pollen_core.mutations) {
        if coin(world)
            && !result
                .iter()
                .any(|m| mutation_name(m) == mutation_name(&mutation))
        {
            result.push(mutation);
        }
    }
    if let Some(mut core) = world.get_mut::<Plant>(target) {
        core.mutations = result;
    }
}

/// Химия (`CrossChemicals`).
fn cross_chemicals(
    world: &mut World,
    own: &mut BTreeMap<String, super::plant::PlantChemQuantity>,
    other: &BTreeMap<String, super::plant::PlantChemQuantity>,
) {
    for (id, quantity) in other {
        match own.get(id).copied() {
            // У обоих — случайно одна из долей.
            Some(existing) => {
                let chosen = if coin(world) { *quantity } else { existing };
                own.insert(id.clone(), chosen);
            }
            // Нет у растения — с шансом половина добавляется как не врождённое.
            None => {
                if coin(world) {
                    let mut fixed = *quantity;
                    fixed.inherent = false;
                    own.insert(id.clone(), fixed);
                }
            }
        }
    }
    let missing: Vec<String> = own
        .keys()
        .filter(|id| !other.contains_key(*id))
        .cloned()
        .collect();
    for id in missing {
        if coin(world) && own.len() > 1 {
            own.remove(&id);
        }
    }
}

/// Газы (`CrossGasses`).
fn cross_gasses(world: &mut World, own: &mut BTreeMap<String, f32>, other: &BTreeMap<String, f32>) {
    for (gas, amount) in other {
        match own.get(gas).copied() {
            Some(existing) => {
                let chosen = if coin(world) { *amount } else { existing };
                own.insert(gas.clone(), chosen);
            }
            None => {
                if coin(world) {
                    own.insert(gas.clone(), *amount);
                }
            }
        }
    }
    let missing: Vec<String> = own
        .keys()
        .filter(|gas| !other.contains_key(*gas))
        .cloned()
        .collect();
    for gas in missing {
        if coin(world) {
            own.remove(&gas);
        }
    }
}

/// Признаки (`CrossTrait`): незащищённые признаки, которых нет у второго, снимаются или
/// переносятся с шансом половина.
fn cross_traits(world: &mut World, target: Entity, pollen: Entity) {
    for name in traits::TRAITS {
        let own = traits::trait_info(world, target, name);
        let theirs = traits::trait_info(world, pollen, name);
        match (own, theirs) {
            (Some((_, _, protected)), None) if !protected && coin(world) => {
                crate::cloning_settings::remove_component(world, target, name);
            }
            (None, Some((_, _, protected))) if !protected && coin(world) => {
                crate::cloning_settings::copy_component(world, name, pollen, target);
            }
            _ => {}
        }
    }
}

fn on_plant_cross(world: &mut World, target: Entity, event: &mut PlantCrossPollinate) {
    let pollen = event.pollen_data;
    let proto = event.pollen_proto_id.clone();
    let Some(other) = plant_component::<Plant>(world, Some(pollen), proto.as_deref()) else {
        return;
    };
    let Some(mut core) = world.get::<Plant>(target).cloned() else {
        return;
    };
    core.yield_ = cross(world, core.yield_, other.yield_);
    core.endurance = cross(world, core.endurance, other.endurance);
    core.lifespan = cross(world, core.lifespan, other.lifespan);
    core.maturation = cross(world, core.maturation, other.maturation);
    core.production = cross(world, core.production, other.production);
    core.potency = cross(world, core.potency, other.potency);
    world.entity_mut(target).insert(core);
    cross_traits(world, target, pollen);
    // Гибриды разных видов чаще всего без семян.
    let own_proto = world
        .get::<MetaData>(target)
        .and_then(|m| m.prototype.as_deref().map(str::to_owned));
    if proto.is_some()
        && proto != own_proto
        && crate::random::random(world).prob(0.7)
        && world.get::<PlantTraitSeedless>(target).is_none()
    {
        traits::insert_default(world, target, "PlantTraitSeedless");
    }
}

/// Подписки скрещивания по компонентам: своё значение или пыльцы.
fn install_cross(world: &mut World) {
    world.subscribe::<Plant, PlantCrossPollinate>(on_plant_cross);
    world.subscribe::<PlantGrowth, PlantCrossPollinate>(|world, target, event| {
        let proto = event.pollen_proto_id.clone();
        let (Some(other), Some(mut own)) = (
            plant_component::<PlantGrowth>(world, Some(event.pollen_data), proto.as_deref()),
            world.get::<PlantGrowth>(target).cloned(),
        ) else {
            return;
        };
        own.water_consumption = cross(world, own.water_consumption, other.water_consumption);
        own.nutrient_consumption =
            cross(world, own.nutrient_consumption, other.nutrient_consumption);
        world.entity_mut(target).insert(own);
    });
    world.subscribe::<PlantWeedPest, PlantCrossPollinate>(|world, target, event| {
        let proto = event.pollen_proto_id.clone();
        let (Some(other), Some(mut own)) = (
            plant_component::<PlantWeedPest>(world, Some(event.pollen_data), proto.as_deref()),
            world.get::<PlantWeedPest>(target).cloned(),
        ) else {
            return;
        };
        own.weed_tolerance = cross(world, own.weed_tolerance, other.weed_tolerance);
        own.pest_tolerance = cross(world, own.pest_tolerance, other.pest_tolerance);
        world.entity_mut(target).insert(own);
    });
    world.subscribe::<PlantToxins, PlantCrossPollinate>(|world, target, event| {
        let proto = event.pollen_proto_id.clone();
        let (Some(other), Some(mut own)) = (
            plant_component::<PlantToxins>(world, Some(event.pollen_data), proto.as_deref()),
            world.get::<PlantToxins>(target).cloned(),
        ) else {
            return;
        };
        own.toxins_tolerance = cross(world, own.toxins_tolerance, other.toxins_tolerance);
        own.toxin_uptake_divisor =
            cross(world, own.toxin_uptake_divisor, other.toxin_uptake_divisor);
        world.entity_mut(target).insert(own);
    });
    world.subscribe::<PlantAtmospheric, PlantCrossPollinate>(|world, target, event| {
        let proto = event.pollen_proto_id.clone();
        let (Some(other), Some(mut own)) = (
            plant_component::<PlantAtmospheric>(world, Some(event.pollen_data), proto.as_deref()),
            world.get::<PlantAtmospheric>(target).cloned(),
        ) else {
            return;
        };
        own.low_heat_tolerance = cross(world, own.low_heat_tolerance, other.low_heat_tolerance);
        own.high_heat_tolerance = cross(world, own.high_heat_tolerance, other.high_heat_tolerance);
        own.low_pressure_tolerance = cross(
            world,
            own.low_pressure_tolerance,
            other.low_pressure_tolerance,
        );
        own.high_pressure_tolerance = cross(
            world,
            own.high_pressure_tolerance,
            other.high_pressure_tolerance,
        );
        world.entity_mut(target).insert(own);
    });
    world.subscribe::<PlantChemicals, PlantCrossPollinate>(|world, target, event| {
        let proto = event.pollen_proto_id.clone();
        let (Some(other), Some(mut own)) = (
            plant_component::<PlantChemicals>(world, Some(event.pollen_data), proto.as_deref()),
            world.get::<PlantChemicals>(target).cloned(),
        ) else {
            return;
        };
        cross_chemicals(world, &mut own.chemicals, &other.chemicals);
        world.entity_mut(target).insert(own);
    });
    world.subscribe::<PlantConsumeExudeGas, PlantCrossPollinate>(|world, target, event| {
        let proto = event.pollen_proto_id.clone();
        let (Some(other), Some(mut own)) = (
            plant_component::<PlantConsumeExudeGas>(
                world,
                Some(event.pollen_data),
                proto.as_deref(),
            ),
            world.get::<PlantConsumeExudeGas>(target).cloned(),
        ) else {
            return;
        };
        cross_gasses(world, &mut own.consume_gasses, &other.consume_gasses);
        cross_gasses(world, &mut own.exude_gasses, &other.exude_gasses);
        world.entity_mut(target).insert(own);
    });
}

fn plant_proto(world: &World, entity: Entity) -> Option<String> {
    world
        .get::<MetaData>(entity)
        .and_then(|m| m.prototype.as_deref().map(str::to_owned))
}

fn on_swab_done(world: &mut World, swab: Entity, event: &mut DoAfterDone<BotanySwabDoAfter>) {
    if event.cancelled || event.handled {
        return;
    }
    let Some(target) = event.target.filter(|t| world.get::<Plant>(*t).is_some()) else {
        return;
    };
    let Some(component) = world.get::<BotanySwab>(swab).cloned() else {
        return;
    };
    let user = event.user;
    let proto = plant_proto(world, target);
    match component.plant_data {
        None => {
            // Взять пыльцу.
            let snapshot = items::clone_snapshot(world, target, false);
            if let Some(mut swab_component) = world.get_mut::<BotanySwab>(swab) {
                swab_component.plant_proto_id = proto;
                swab_component.plant_data = snapshot;
            }
            let text = loc(world, "botany-swab-from", &[]);
            world.popup_entity_for(&text, target, user, PopupType::Small);
        }
        Some(pollen) => {
            cross_mutations(world, pollen, component.plant_proto_id.as_deref(), target);
            world.raise(
                target,
                &mut PlantCrossPollinate {
                    pollen_data: pollen,
                    pollen_proto_id: component.plant_proto_id.clone(),
                },
            );
            // На тампоне теперь пыльца опылённого.
            let snapshot = items::clone_snapshot(world, target, false);
            if let Some(mut swab_component) = world.get_mut::<BotanySwab>(swab) {
                swab_component.plant_proto_id = proto;
                swab_component.plant_data = snapshot;
            }
            items::delete_snapshot(world, Some(pollen));
            let text = loc(world, "botany-swab-to", &[]);
            world.popup_entity_for(&text, target, user, PopupType::Small);
        }
    }
    event.handled = true;
}

fn on_sample(world: &mut World, plant_entity: Entity, event: &mut PlantSampleAttempt) {
    if event.cancelled {
        return;
    }
    let user = event.user;
    let (Some(holder), Some(data), Some(core)) = (
        world.get::<PlantHolder>(plant_entity).cloned(),
        world.get::<PlantData>(plant_entity).cloned(),
        world.get::<Plant>(plant_entity).cloned(),
    ) else {
        return;
    };
    if holder.dead {
        let text = loc(world, "plant-sample-component-dead-plant-popup", &[]);
        world.popup_cursor(&text, user, PopupType::Small);
        return;
    }
    let Some(sampler) = world.get::<BotanySampleTaker>(event.sample).cloned() else {
        return;
    };
    // Рано — пока не выросло хотя бы до нужной стадии.
    let stage = plant::growth_stage(world, plant_entity);
    if stage < core.growth_stages && stage <= sampler.min_sample_stage {
        let text = loc(world, "plant-sample-component-early-sample-popup", &[]);
        world.popup_cursor(&text, user, PopupType::Small);
        return;
    }
    let roll = crate::random::random(world).next_f32();
    let damage =
        sampler.sample_damage.min + roll * (sampler.sample_damage.max - sampler.sample_damage.min);
    plant::adjust_health(world, plant_entity, -damage);
    let health_override = if holder.ready_for_harvest {
        None
    } else {
        world.get::<PlantHolder>(plant_entity).map(|h| h.health)
    };
    let Some(proto) = plant_proto(world, plant_entity) else {
        return;
    };
    if let Some(at) = world.coordinates(user) {
        items::spawn_seed_packet(
            world,
            &data,
            &proto,
            Some(plant_entity),
            at,
            user,
            health_override,
        );
    }
    let name = loc(world, &data.name, &[]);
    let text = loc(
        world,
        "plant-sample-component-take-sample-popup",
        &[("seedName", LocArg::from(name))],
    );
    world.popup_cursor(&text, user, PopupType::Small);
    if crate::random::random(world).prob(sampler.sample_probability)
        && world.get::<PlantTraitSampled>(plant_entity).is_none()
    {
        traits::insert_default(world, plant_entity, "PlantTraitSampled");
    }
}

pub(super) fn register(world: &mut World) {
    world.register_data_component::<BotanySwab>();
    world.register_data_component::<BotanySampleTaker>();
}

pub(super) fn install(world: &mut World) {
    install_cross(world);
    world.subscribe::<BotanySwab, Examined>(|world, swab, event| {
        if !event.is_in_details_range {
            return;
        }
        let used = world
            .get::<BotanySwab>(swab)
            .is_some_and(|s| s.plant_data.is_some());
        let key = if used { "swab-used" } else { "swab-unused" };
        let text = loc(world, key, &[]);
        event.push_markup(text, 0);
    });
    world.subscribe::<BotanySwab, ComponentShutdown>(|world, swab, _| {
        let snapshot = world.get::<BotanySwab>(swab).and_then(|s| s.plant_data);
        items::delete_snapshot(world, snapshot);
    });
    world.subscribe::<BotanySwab, AfterInteract>(|world, swab, event| {
        let Some(target) = event.target else {
            return;
        };
        if !event.can_reach || world.get::<Plant>(target).is_none() {
            return;
        }
        let delay = world.get::<BotanySwab>(swab).map_or(2.0, |s| s.swab_delay);
        let mut args = DoAfterArgs::new(
            event.user,
            f64::from(delay),
            Some(target),
            Some(swab),
            Some(swab),
        );
        args.broadcast = true;
        args.break_on_move = true;
        args.need_hand = true;
        world.try_start_do_after(args, BotanySwabDoAfter);
    });
    world.subscribe::<BotanySwab, DoAfterDone<BotanySwabDoAfter>>(on_swab_done);
    world.subscribe::<BotanySampleTaker, AfterInteract>(|world, sampler, event| {
        let Some(target) = event.target else {
            return;
        };
        if event.handled || !event.can_reach || world.get::<Plant>(target).is_none() {
            return;
        }
        let mut attempt = PlantSampleAttempt {
            sample: sampler,
            user: event.user,
            cancelled: false,
        };
        world.raise(target, &mut attempt);
        event.handled = true;
    });
    // «Образец взят» — раньше растения: второй раз не даётся.
    world.subscribe::<PlantTraitSampled, PlantSampleAttempt>(|world, _, event| {
        let text = loc(world, "plant-sample-component-already-sampled-popup", &[]);
        world.popup_cursor(&text, event.user, PopupType::Small);
        event.cancelled = true;
    });
    world.subscribe::<Plant, PlantSampleAttempt>(on_sample);
}
