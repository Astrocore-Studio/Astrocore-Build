//! Цены: оценка сущности (`GetPrice`) — событие для особых случаев, материалы, растворы,
//! цена стопки либо постоянная цена, содержимое контейнеров; оценка прототипа без
//! содержимого (`GetEstimatedPrice`); газ в баллонах и канистрах (дороже чистый), заряд
//! батарей, броня по защите, непоявившиеся патроны, мобы (мёртвые дешевле), случайная цена;
//! команда `appraisegrid`. Образец — `PricingSystem`, `PriceCalculationEvent`,
//! `EstimatedPriceCalculationEvent`, `StaticPriceComponent`, `StackPriceComponent`,
//! `MobPriceComponent`, `RandomPriceComponent`, `MaterialComponent`,
//! `PhysicalCompositionComponent`, `AtmosphereSystem.GetPrice`, цены `GasTankSystem`,
//! `GasCanisterSystem`, `SharedBatterySystem`, `ArmorSystem`, `GunSystem` (баллистика),
//! `VendingMachineSystem` SS14 @ 2f4a2aad.
//!
//! Нет пока: цен ящиков с выдачей по использованию, ядер аномалий, артефактов, дисков
//! технологий (`SpawnItemsOnUse`, `AnomalyCore`, `XenoArtifact`, `TechnologyDisk`) — вместе с
//! этими системами.

use std::collections::BTreeMap;

use astrocore_console::{ConsoleCommand, ConsoleShell, ConsoleWorldExt};
use astrocore_ecs::{EventWorldExt, LifeStage, MapInit, MetaData, RegistryWorldExt};
use astrocore_map::ContainerManager;
use astrocore_prototypes::{EntityPrototype, Prototypes};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::fixed_point::FixedPoint2;
use crate::mobs::MobStateWorldExt;

/// Цена (`PriceCalculationEvent`). На оцениваемом; `handled` — итог задан целиком.
#[derive(Debug, Clone, Copy, Default)]
pub struct PriceCalculation {
    pub price: f64,
    pub handled: bool,
}

/// Оценка прототипа (`EstimatedPriceCalculationEvent`). Широковещательно.
#[derive(Debug, Clone)]
pub struct EstimatedPriceCalculation {
    pub prototype: String,
    pub price: f64,
    pub handled: bool,
}

/// Постоянная цена (`StaticPriceComponent`).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StaticPrice {
    pub price: f64,
}

/// Цена за штуку стопки (`StackPriceComponent`).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StackPrice {
    pub price: f64,
}

fn death_penalty() -> f64 {
    0.2
}

/// Цена моба (`MobPriceComponent`): мёртвый — с понижающим множителем.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MobPrice {
    pub price: f64,
    #[serde(default = "death_penalty")]
    pub death_penalty: f64,
}

/// Кривая случайной цены (`RandomPricingCurve`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RandomPricingCurve {
    Linear,
    Squared,
    #[default]
    Cubed,
}

/// Случайная цена при появлении (`RandomPriceComponent`).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RandomPrice {
    pub max_random_price: f64,
    #[serde(default)]
    pub pricing_curve: RandomPricingCurve,
    #[serde(default)]
    pub random_price: Option<f64>,
}

/// Материал (`MaterialComponent`): цена по составу.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Material {}

/// Из чего сделано (`PhysicalCompositionComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhysicalComposition {
    #[serde(default)]
    pub material_composition: BTreeMap<String, i32>,
    #[serde(default)]
    pub chemical_composition: BTreeMap<String, FixedPoint2>,
}

fn number(node: &astrocore_data::DataNode, key: &str) -> Option<f64> {
    node.get(key)?.as_str()?.parse().ok()
}

/// Цена материала за единицу (`MaterialPrototype.Price`).
fn material_price(world: &World, material: &str) -> f64 {
    world
        .get_resource::<Prototypes>()
        .and_then(|p| p.resolved_node("material", material))
        .and_then(|node| number(node, "price"))
        .unwrap_or(0.0)
}

fn composition_price(world: &World, composition: &PhysicalComposition) -> f64 {
    composition
        .material_composition
        .iter()
        .map(|(id, quantity)| material_price(world, id) * f64::from(*quantity))
        .sum()
}

fn stack_count(world: &World, entity: Entity) -> Option<i32> {
    world.get::<crate::stack::Stack>(entity).map(|s| s.count)
}

fn materials_price(world: &World, entity: Entity) -> f64 {
    if world.get::<Material>(entity).is_none() {
        return 0.0;
    }
    let Some(composition) = world.get::<PhysicalComposition>(entity) else {
        return 0.0;
    };
    let mut price = composition_price(world, composition);
    if let Some(count) = stack_count(world, entity) {
        price *= f64::from(count);
    }
    price
}

fn reagent_price(world: &mut World, solution: &crate::solution::Solution) -> f64 {
    let catalog = crate::solution::reagents(world);
    solution
        .contents
        .iter()
        .filter_map(|(reagent, quantity)| {
            let info = catalog.get(&reagent.prototype)?;
            Some(f64::from(quantity.float()) * f64::from(info.price_per_unit))
        })
        .sum()
}

fn solutions_price(world: &mut World, entity: Entity) -> f64 {
    let stage = world.get::<MetaData>(entity).map(|m| m.stage);
    if stage.is_some_and(|s| s < LifeStage::MapInitialized) {
        let prototype = world
            .get::<MetaData>(entity)
            .and_then(|m| m.prototype.as_deref().map(str::to_owned));
        let proto = prototype.and_then(|id| {
            world
                .get_resource::<Prototypes>()
                .and_then(|p| p.entity(&id).cloned())
        });
        return proto.map_or(0.0, |p| prototype_solutions_price(world, &p));
    }
    let solutions: Vec<crate::solution::Solution> =
        crate::solution_container::enumerate_solutions(world, entity)
            .into_iter()
            .filter_map(|(_, soln)| crate::solution_container::solution(world, soln).cloned())
            .collect();
    solutions.iter().map(|s| reagent_price(world, s)).sum()
}

fn parsed<'a, T: 'static>(proto: &'a EntityPrototype, name: &str) -> Option<&'a T> {
    proto
        .component(name)?
        .parsed
        .as_ref()?
        .as_any()
        .downcast_ref::<T>()
}

/// Растворы прототипа: свой и дополнительные (`EnumerateSolutions(prototype)`).
fn prototype_solutions_price(world: &mut World, proto: &EntityPrototype) -> f64 {
    let mut solutions: Vec<crate::solution::Solution> = Vec::new();
    if let Some(own) = parsed::<crate::solution_container::SolutionComponent>(proto, "Solution") {
        solutions.push(own.solution.clone());
    }
    let extra: Vec<String> =
        parsed::<crate::solution_container::SolutionManager>(proto, "SolutionManager")
            .and_then(|m| m.solution_ents.clone())
            .unwrap_or_default();
    for id in extra {
        let solution = world
            .get_resource::<Prototypes>()
            .and_then(|p| p.entity(&id).cloned())
            .and_then(|p| {
                parsed::<crate::solution_container::SolutionComponent>(&p, "Solution")
                    .map(|s| s.solution.clone())
            });
        solutions.extend(solution);
    }
    solutions.iter().map(|s| reagent_price(world, s)).sum()
}

fn stack_price(world: &World, entity: Entity) -> f64 {
    match (world.get::<StackPrice>(entity), stack_count(world, entity)) {
        // Материалы уже посчитаны по составу.
        (Some(price), Some(count)) if world.get::<Material>(entity).is_none() => {
            f64::from(count) * price.price
        }
        _ => 0.0,
    }
}

/// Цена сущности (`GetPrice`). Содержимое контейнеров — по желанию.
pub fn get_price(world: &mut World, entity: Entity, include_contents: bool) -> f64 {
    let mut event = PriceCalculation::default();
    world.raise(entity, &mut event);
    if event.handled {
        return event.price;
    }
    let mut price = event.price;
    price += materials_price(world, entity);
    price += solutions_price(world, entity);
    // Цена стопки и постоянная вместе не считаются.
    let before = price;
    price += stack_price(world, entity);
    if before == price {
        price += world.get::<StaticPrice>(entity).map_or(0.0, |p| p.price);
    }
    if include_contents {
        let contained: Vec<Entity> = world
            .get::<ContainerManager>(entity)
            .map(|m| {
                m.containers
                    .values()
                    .flat_map(|c| c.entities().iter().copied())
                    .collect()
            })
            .unwrap_or_default();
        for item in contained {
            price += get_price(world, item, true);
        }
    }
    price
}

/// Оценка прототипа без содержимого (`GetEstimatedPrice`).
pub fn get_estimated_price(world: &mut World, prototype: &str) -> f64 {
    let mut event = EstimatedPriceCalculation {
        prototype: prototype.to_owned(),
        price: 0.0,
        handled: false,
    };
    world.raise_broadcast(&mut event);
    if event.handled {
        return event.price;
    }
    let Some(proto) = world
        .get_resource::<Prototypes>()
        .and_then(|p| p.entity(prototype).cloned())
    else {
        return event.price;
    };
    let mut price = event.price;
    let count = parsed::<crate::stack::Stack>(&proto, "Stack").map(|s| s.count);
    let is_material = proto.component("Material").is_some();
    if is_material
        && let Some(composition) = parsed::<PhysicalComposition>(&proto, "PhysicalComposition")
    {
        let mut material = composition_price(world, composition);
        if let Some(count) = count {
            material *= f64::from(count);
        }
        price += material;
    }
    price += prototype_solutions_price(world, &proto);
    let before = price;
    if let (Some(stack_price), Some(count)) = (parsed::<StackPrice>(&proto, "StackPrice"), count)
        && !is_material
    {
        price += f64::from(count) * stack_price.price;
    }
    if before == price {
        price += parsed::<StaticPrice>(&proto, "StaticPrice").map_or(0.0, |p| p.price);
    }
    price
}

/// Цена газа (`AtmosphereSystem.GetPrice`): моли по цене газа, умноженные на чистоту.
pub fn gas_price(world: &World, mixture: &crate::atmos::GasMixture) -> f64 {
    let prices: Vec<f32> = crate::atmos::gas::GAS_NAMES
        .iter()
        .map(|name| {
            world
                .get_resource::<Prototypes>()
                .and_then(|p| p.resolved_node("gas", name))
                .and_then(|node| node.get("pricePerMole")?.as_str()?.parse().ok())
                .unwrap_or(0.0)
        })
        .collect();
    let mut base = 0.0_f32;
    let mut total = 0.0_f32;
    let mut max = 0.0_f32;
    for (i, moles) in mixture.moles.iter().enumerate() {
        base += moles * prices.get(i).copied().unwrap_or(0.0);
        total += moles;
        max = max.max(*moles);
    }
    // Чистый газ дороже.
    let purity = if total > 0.0 { max / total } else { 1.0 };
    f64::from(base * purity)
}

/// Цена брони (`ArmorSystem.GetArmorPrice`).
fn armor_price(world: &World, armor: &crate::melee::Armor) -> f64 {
    let damage_type = |id: &str, key: &str| -> f64 {
        world
            .get_resource::<Prototypes>()
            .and_then(|p| p.resolved_node("damageType", id))
            .and_then(|node| number(node, key))
            .unwrap_or(0.0)
    };
    let multiplier = f64::from(armor.price_multiplier);
    let mut price = 0.0;
    for (id, coefficient) in &armor.modifiers.coefficients {
        price += multiplier
            * damage_type(id, "armorCoefficientPrice")
            * 100.0
            * (1.0 - f64::from(*coefficient));
    }
    for (id, flat) in &armor.modifiers.flat_reductions {
        price += multiplier * damage_type(id, "armorFlatPrice") * f64::from(*flat);
    }
    price
}

/// Оценка грида (`AppraiseGrid`): всё, что прямо на гриде.
pub fn appraise_grid(world: &mut World, grid: Entity) -> (f64, Vec<(f64, Entity)>) {
    let children: Vec<Entity> = world
        .get::<bevy_ecs::hierarchy::Children>(grid)
        .map(|c| c.iter().copied().collect())
        .unwrap_or_default();
    let mut total = 0.0;
    let mut valuable = Vec::new();
    for child in children {
        let price = get_price(world, child, true);
        total += price;
        valuable.push((price, child));
        valuable.sort_by(|a, b| b.0.total_cmp(&a.0));
        valuable.truncate(5);
    }
    (total, valuable)
}

fn appraisegrid_command(world: &mut World, shell: &mut ConsoleShell, args: &[String]) {
    if args.is_empty() {
        shell.write_error("Not enough arguments.");
        return;
    }
    for arg in args {
        let grid = arg
            .parse::<u32>()
            .ok()
            .and_then(|n| {
                world
                    .get_resource::<astrocore_net::NetEntities>()
                    .and_then(|e| e.entity(astrocore_net::NetEntity(n)))
            })
            .filter(|g| world.get::<astrocore_map::MapGrid>(*g).is_some());
        let Some(grid) = grid else {
            shell.write_error(format!("Invalid grid ID \"{arg}\"."));
            continue;
        };
        let (value, valuable) = appraise_grid(world, grid);
        shell.write_line(format!("Grid {arg} appraised to {value} spesos."));
        shell.write_line("The top most valuable items were:");
        for (price, entity) in valuable {
            let name = astrocore_loc::EntityNameWorldExt::entity_name(&*world, entity);
            shell.write_line(format!("- {name} @ {price} spesos"));
        }
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<StaticPrice>();
    world.register_data_component::<StackPrice>();
    world.register_data_component::<MobPrice>();
    world.register_data_component::<RandomPrice>();
    world.register_data_component::<Material>();
    world.register_data_component::<PhysicalComposition>();
    if !side.is_server() {
        return;
    }
    world.register_command(ConsoleCommand {
        name: "appraisegrid",
        description: "Calculates the total value of the given grids.",
        help: "appraisegrid <grid Ids>",
        execute: appraisegrid_command,
        complete: None,
    });
    world.subscribe::<MobPrice, PriceCalculation>(|world, entity, event| {
        if event.handled {
            return;
        }
        let Some(component) = world.get::<MobPrice>(entity).copied() else {
            return;
        };
        if world.mob_state(entity).is_none() {
            eprintln!("цена моба без состояния моба");
            return;
        }
        let alive = world.is_mob_alive(entity);
        event.price += component.price * if alive { 1.0 } else { component.death_penalty };
    });
    world.subscribe::<RandomPrice, MapInit>(|world, entity, _| {
        let Some(component) = world.get::<RandomPrice>(entity).copied() else {
            return;
        };
        if component.random_price.is_some() {
            return;
        }
        let roll = crate::random::random(world).next_f64();
        let modifier = match component.pricing_curve {
            RandomPricingCurve::Linear => roll,
            RandomPricingCurve::Squared => roll * roll,
            RandomPricingCurve::Cubed => roll * roll * roll,
        };
        if let Some(mut stored) = world.get_mut::<RandomPrice>(entity) {
            stored.random_price = Some(modifier * component.max_random_price);
        }
    });
    world.subscribe::<RandomPrice, PriceCalculation>(|world, entity, event| {
        if !event.handled {
            event.price += world
                .get::<RandomPrice>(entity)
                .and_then(|p| p.random_price)
                .unwrap_or(0.0);
        }
    });
    world.subscribe::<crate::gas_tank::GasTank, PriceCalculation>(|world, entity, event| {
        if let Some(air) = crate::gas_tank::tank_air(world, entity) {
            event.price += gas_price(world, air);
        }
    });
    world.subscribe::<crate::atmos_portables::GasCanister, PriceCalculation>(
        |world, entity, event| {
            use crate::gas_tank::PressureHolder;
            if let Some(air) = world
                .get::<crate::atmos_portables::GasCanister>(entity)
                .and_then(|c| c.air())
            {
                event.price += gas_price(world, air);
            }
        },
    );
    world.subscribe::<crate::power::Battery, PriceCalculation>(|world, entity, event| {
        let per_joule = world
            .get::<crate::power::Battery>(entity)
            .map_or(0.0, |b| b.price_per_joule);
        event.price += f64::from(crate::battery::charge(world, entity) * per_joule);
    });
    world.subscribe::<crate::melee::Armor, PriceCalculation>(|world, entity, event| {
        if let Some(armor) = world.get::<crate::melee::Armor>(entity).cloned() {
            event.price += armor_price(world, &armor);
        }
    });
    world.subscribe::<crate::gun_ammo::BallisticAmmoProvider, PriceCalculation>(
        |world, entity, event| {
            let Some(provider) = world
                .get::<crate::gun_ammo::BallisticAmmoProvider>(entity)
                .cloned()
            else {
                return;
            };
            let Some(proto) = provider.proto.filter(|p| !p.is_empty()) else {
                return;
            };
            if provider.unspawned_count == 0 {
                return;
            }
            // Оценки по прототипу достаточно.
            let price = get_estimated_price(world, &proto);
            event.price += price * f64::from(provider.unspawned_count);
        },
    );
    world.subscribe::<crate::vending::VendingMachine, PriceCalculation>(|world, entity, event| {
        let inventory = world
            .get::<crate::vending::VendingMachine>(entity)
            .map(|v| v.inventory.clone())
            .unwrap_or_default();
        for entry in inventory {
            event.price += f64::from(entry.amount) * get_estimated_price(world, &entry.id);
        }
    });
}

#[cfg(test)]
mod tests;
