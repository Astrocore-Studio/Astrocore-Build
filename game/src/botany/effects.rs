//! Эффекты реагентов и мутаций для растений и лотков: изменение воды, удобрений, сорняков,
//! вредителей, ядов лотка; здоровья, силы, урожайности, сроков, терпимостей растения; рост,
//! омоложение (криоксадон), семена, признаки, «качание» свойства к диапазону
//! (`PlantChangeStat`), новые реагенты и газы, повтор урожая, смена вида. Образец —
//! `Content.Shared/EntityEffects/Effects/Botany` и `PlantChangeStatEntityEffectSystem` SS14
//! @ 2f4a2aad.

use std::sync::Arc;

use astrocore_data::DataNode;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::mutations;
use super::plant::{
    self, Plant, PlantAtmospheric, PlantData, PlantGrowth, PlantHolder, PlantToxins, PlantWeedPest,
};
use super::traits::PlantTraitSeedless;
use super::tray::{self, PlantTray};
use crate::entity_effects::{
    EffectKind, EffectsWorldExt, number, parse_effect, text, try_apply_effect,
};
use crate::examine::loc;
use crate::popups::{PopupType, PopupWorldExt};

/// Что меняет эффект с количеством (`BasePlantAdjustAttribute`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Attribute {
    Nutrition,
    Water,
    Weeds,
    Pests,
    Toxins,
    Health,
    MutationMod,
    Potency,
    Endurance,
    Lifespan,
    Yield,
    Maturation,
    Production,
    Growth,
    WaterConsumption,
    NutrientConsumption,
    LowHeat,
    HighHeat,
    LowPressure,
    HighPressure,
    PestTolerance,
    WeedTolerance,
    ToxinsTolerance,
}

#[derive(Debug)]
struct Adjust {
    attribute: Attribute,
    amount: f32,
}

fn alive_plant(world: &World, target: Entity) -> bool {
    world.get::<Plant>(target).is_some() && !plant::is_dead(world, target)
}

fn has_alive_plant(world: &World, tray_entity: Entity) -> bool {
    tray::get_alive_plant(world, tray_entity).is_some()
}

impl EffectKind for Adjust {
    fn apply(&self, world: &mut World, target: Entity, _: f32, _: Option<Entity>) {
        use Attribute::*;
        let amount = self.amount;
        let is_tray = world.get::<PlantTray>(target).is_some();
        match self.attribute {
            Nutrition if is_tray => tray::adjust_nutrient(world, target, amount),
            Water if is_tray => tray::adjust_water(world, target, amount),
            Weeds if is_tray && has_alive_plant(world, target) => {
                tray::adjust_weed(world, target, amount);
            }
            Pests if is_tray && has_alive_plant(world, target) => {
                tray::adjust_pest(world, target, amount);
            }
            Toxins if is_tray && has_alive_plant(world, target) => {
                tray::adjust_toxin(world, target, amount);
            }
            _ if !alive_plant(world, target) && world.get::<PlantHolder>(target).is_some() => {}
            Health if world.get::<Plant>(target).is_some() => {
                plant::adjust_health(world, target, amount);
            }
            MutationMod if world.get::<Plant>(target).is_some() => {
                plant::adjust_mutation_mod(world, target, amount);
            }
            Potency => plant::adjust_plant(world, target, |p| {
                p.potency = (p.potency + amount).max(0.0);
            }),
            Endurance => plant::adjust_plant(world, target, |p| {
                p.endurance = (p.endurance + amount.trunc()).max(0.0);
            }),
            Lifespan => plant::adjust_plant(world, target, |p| {
                p.lifespan = (p.lifespan + amount.trunc()).max(0.0);
            }),
            Yield => plant::adjust_plant(world, target, |p| {
                p.yield_ = (p.yield_ + amount as i32).max(0);
            }),
            Maturation => plant::adjust_plant(world, target, |p| {
                // Не меньше 1: на неё делится стадия роста.
                p.maturation = (p.maturation + amount).max(1.0);
            }),
            Production => plant::adjust_plant(world, target, |p| {
                p.production = (p.production + amount).max(1.0);
            }),
            Growth if world.get::<Plant>(target).is_some() => {
                plant::affect_growth(world, target, amount as i32);
            }
            WaterConsumption => {
                if let Some(mut growth) = world.get_mut::<PlantGrowth>(target) {
                    growth.water_consumption = (growth.water_consumption + amount).max(0.0);
                }
            }
            NutrientConsumption => {
                if let Some(mut growth) = world.get_mut::<PlantGrowth>(target) {
                    growth.nutrient_consumption = (growth.nutrient_consumption + amount).max(0.0);
                }
            }
            LowHeat | HighHeat | LowPressure | HighPressure => {
                if let Some(mut atmos) = world.get_mut::<PlantAtmospheric>(target) {
                    adjust_tolerance(&mut atmos, self.attribute, amount);
                }
            }
            PestTolerance => {
                if let Some(mut weed_pest) = world.get_mut::<PlantWeedPest>(target) {
                    weed_pest.pest_tolerance = (weed_pest.pest_tolerance + amount).max(0.0);
                }
            }
            WeedTolerance => {
                if let Some(mut weed_pest) = world.get_mut::<PlantWeedPest>(target) {
                    weed_pest.weed_tolerance = (weed_pest.weed_tolerance + amount).max(0.0);
                }
            }
            ToxinsTolerance => {
                if let Some(mut toxins) = world.get_mut::<PlantToxins>(target) {
                    toxins.toxins_tolerance = (toxins.toxins_tolerance + amount).max(0.0);
                }
            }
            _ => {}
        }
    }
}

/// Нижняя граница тянет верхнюю и наоборот (`AdjustLowHeatTolerance` и соседи).
fn adjust_tolerance(atmos: &mut PlantAtmospheric, attribute: Attribute, amount: f32) {
    match attribute {
        Attribute::LowHeat => {
            atmos.low_heat_tolerance = (atmos.low_heat_tolerance + amount).max(0.0);
            atmos.high_heat_tolerance = atmos.high_heat_tolerance.max(atmos.low_heat_tolerance);
        }
        Attribute::HighHeat => {
            atmos.high_heat_tolerance = (atmos.high_heat_tolerance + amount).max(0.0);
            atmos.low_heat_tolerance = atmos.low_heat_tolerance.min(atmos.high_heat_tolerance);
        }
        Attribute::LowPressure => {
            atmos.low_pressure_tolerance = (atmos.low_pressure_tolerance + amount).max(0.0);
            atmos.high_pressure_tolerance = atmos
                .high_pressure_tolerance
                .max(atmos.low_pressure_tolerance);
        }
        Attribute::HighPressure => {
            atmos.high_pressure_tolerance = (atmos.high_pressure_tolerance + amount).max(0.0);
            atmos.low_pressure_tolerance = atmos
                .low_pressure_tolerance
                .min(atmos.high_pressure_tolerance);
        }
        _ => {}
    }
}

/// Накопить мутации по таблице (`PlantAdjustMutationLevel`).
#[derive(Debug)]
struct MutationLevel {
    table: String,
    amount: f32,
}

impl EffectKind for MutationLevel {
    fn apply(&self, world: &mut World, target: Entity, _: f32, _: Option<Entity>) {
        if alive_plant(world, target) {
            plant::adjust_mutation_level(world, target, &self.table, self.amount);
        }
    }
}

/// Простые эффекты растения без полей.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Simple {
    Cryoxadone,
    Diethylamine,
    RestoreSeeds,
    DestroySeeds,
    MutateHarvest,
    SpeciesChange,
}

#[derive(Debug)]
struct SimpleEffect(Simple);

impl EffectKind for SimpleEffect {
    fn apply(&self, world: &mut World, target: Entity, _: f32, _: Option<Entity>) {
        match self.0 {
            Simple::MutateHarvest => {
                if world.get::<Plant>(target).is_some() {
                    plant::change_harvest_repeat(world, target);
                }
            }
            Simple::SpeciesChange => {
                if world.get::<PlantData>(target).is_some() {
                    mutations::random_species_change(world, target);
                }
            }
            _ if !alive_plant(world, target) => {}
            Simple::Cryoxadone => cryoxadone(world, target),
            Simple::Diethylamine => {
                if crate::random::random(world).prob(0.1) {
                    plant::adjust_plant(world, target, |p| {
                        p.lifespan = (p.lifespan + 1.0).max(0.0)
                    });
                }
                if crate::random::random(world).prob(0.1) {
                    plant::adjust_plant(world, target, |p| {
                        p.endurance = (p.endurance + 1.0).max(0.0)
                    });
                }
            }
            Simple::RestoreSeeds => {
                let text = loc(world, "botany-plant-seedsrestored", &[]);
                world.popup_entity(&text, target, PopupType::Small);
                world.entity_mut(target).remove::<PlantTraitSeedless>();
            }
            Simple::DestroySeeds => {
                let text = loc(world, "botany-plant-seedsdestroyed", &[]);
                world.popup_entity(&text, target, PopupType::SmallCaution);
                if world.get::<PlantTraitSeedless>(target).is_none() {
                    super::traits::insert_default(world, target, "PlantTraitSeedless");
                }
            }
        }
    }
}

/// Омоложение (`PlantCryoxadone`): назад на несколько шагов; слишком молодое — в семена.
fn cryoxadone(world: &mut World, target: Entity) {
    let (Some(core), Some(holder)) = (
        world.get::<Plant>(target).cloned(),
        world.get::<PlantHolder>(target).cloned(),
    ) else {
        return;
    };
    let deviation = if holder.age as f32 > core.maturation {
        let roll = crate::random::random(world).range(7, 10);
        ((core.maturation - 1.0).max((holder.age - roll) as f32)) as i32
    } else {
        (core.maturation / core.growth_stages as f32) as i32
    };
    if holder.age - deviation < 0 {
        super::items::try_revert_plant_to_seed(world, target);
        return;
    }
    plant::adjust_age(world, target, -deviation);
    plant::reset_harvest_progress(world, target);
    plant::force_update(world, target);
}

/// Как менять признак (`TraitModifyType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TraitChange {
    Add,
    Remove,
    Toggle,
}

/// Добавить, снять или переключить признак (`PlantChangeTraits`).
#[derive(Debug)]
struct ChangeTraits {
    name: String,
    change: TraitChange,
}

impl EffectKind for ChangeTraits {
    fn apply(&self, world: &mut World, target: Entity, _: f32, _: Option<Entity>) {
        if !alive_plant(world, target) {
            return;
        }
        if !super::traits::TRAITS.contains(&self.name.as_str()) {
            eprintln!("PlantChangeTraits: {} — не признак растения", self.name);
            return;
        }
        let has = crate::cloning_settings::has_component(world, target, &self.name);
        match (self.change, has) {
            (TraitChange::Add, _) | (TraitChange::Toggle, false) => {
                super::traits::insert_default(world, target, &self.name);
            }
            (TraitChange::Remove, _) | (TraitChange::Toggle, true) => {
                crate::cloning_settings::remove_component(world, target, &self.name);
            }
        }
    }
}

/// Тянуть свойство к диапазону (`PlantChangeStat`): у края — внутрь, внутри — случайно.
#[derive(Debug)]
struct ChangeStat {
    component: String,
    field: String,
    min: f32,
    max: f32,
    /// Эффекты в данных: разбираются при применении.
    up: Option<DataNode>,
    down: Option<DataNode>,
}

fn read_stat(world: &World, target: Entity, component: &str, field: &str) -> Option<f32> {
    let info = world
        .get_resource::<astrocore_ecs::ComponentRegistry>()?
        .get(component)?
        .clone();
    let node = info.write(world, target)?.ok()?;
    // Поле C# `WaterConsumption` в данных — `waterConsumption`.
    let mut key = field.to_owned();
    if let Some(first) = key.get(..1) {
        key.replace_range(..1, &first.to_lowercase());
    }
    node.get(&key)?.as_str()?.trim().parse().ok()
}

impl EffectKind for ChangeStat {
    fn apply(&self, world: &mut World, target: Entity, scale: f32, user: Option<Entity>) {
        if !alive_plant(world, target) {
            return;
        }
        let Some(current) = read_stat(world, target, &self.component, &self.field) else {
            return;
        };
        let close = |a: f32, b: f32| (a - b).abs() <= 1e-7_f32.max(a.abs().max(b.abs()) * 1e-7);
        let go_up = if close(self.min, self.max) {
            // Вырожденный диапазон — только к нему.
            if close(current, self.min) {
                return;
            }
            current < self.min
        } else if current <= self.min {
            true
        } else if current >= self.max {
            false
        } else {
            let thermometer = ((current - self.min) / (self.max - self.min)).clamp(0.0, 1.0);
            crate::random::random(world).prob(1.0 - thermometer)
        };
        let node = if go_up { &self.up } else { &self.down };
        if let Some(effect) = node.as_ref().and_then(|n| parse_effect(world, n)) {
            try_apply_effect(world, target, &effect, scale, user);
        }
    }
}

/// Новый случайный реагент плодов (`PlantMutateChemicals`).
#[derive(Debug)]
struct MutateChemicals {
    tables: Vec<String>,
}

impl EffectKind for MutateChemicals {
    fn apply(&self, world: &mut World, target: Entity, _: f32, _: Option<Entity>) {
        if world.get::<Plant>(target).is_some() {
            mutations::mutate_random_chemical(world, target, &self.tables);
        }
    }
}

/// Новый поглощаемый или выделяемый газ (`PlantMutateConsumeGases`, `PlantMutateExudeGases`).
#[derive(Debug)]
struct MutateGas {
    exude: bool,
    min: f32,
    max: f32,
}

impl EffectKind for MutateGas {
    fn apply(&self, world: &mut World, target: Entity, _: f32, _: Option<Entity>) {
        if world.get::<Plant>(target).is_none() {
            return;
        }
        let roll = crate::random::random(world).next_f32();
        let amount = self.min + roll * (self.max - self.min);
        mutations::mutate_random_gas(world, target, amount, self.exude);
    }
}

/// Удобрение «Обильный урожай» (`RobustHarvest`): сила до предела, сверх порога — без
/// семян; на пределе изредка падает урожайность.
#[derive(Debug)]
struct RobustHarvest {
    potency_limit: f32,
    potency_increase: f32,
    seedless_threshold: f32,
}

impl EffectKind for RobustHarvest {
    fn apply(&self, world: &mut World, target: Entity, _: f32, _: Option<Entity>) {
        if !alive_plant(world, target) {
            return;
        }
        let Some(core) = world.get::<Plant>(target).cloned() else {
            return;
        };
        if core.potency < self.potency_limit {
            let potency = (core.potency + self.potency_increase).min(self.potency_limit);
            plant::adjust_plant(world, target, |p| p.potency = potency.max(0.0));
            if potency > self.seedless_threshold
                && world.get::<PlantTraitSeedless>(target).is_none()
            {
                super::traits::insert_default(world, target, "PlantTraitSeedless");
            }
        } else if core.yield_ > 1 && crate::random::random(world).prob(0.1) {
            // Слишком хорошо — тоже плохо.
            plant::adjust_plant(world, target, |p| p.yield_ = (p.yield_ - 1).max(0));
        }
    }
}

fn amount(node: &DataNode) -> f32 {
    number(node, "amount").unwrap_or(1.0)
}

macro_rules! adjust {
    ($world:expr, $($name:literal => $attribute:ident),* $(,)?) => {
        $(
            $world.register_effect($name, |node| {
                Some(Arc::new(Adjust {
                    attribute: Attribute::$attribute,
                    amount: amount(node),
                }))
            });
        )*
    };
}

macro_rules! simple {
    ($world:expr, $($name:literal => $kind:ident),* $(,)?) => {
        $(
            $world.register_effect($name, |_| Some(Arc::new(SimpleEffect(Simple::$kind))));
        )*
    };
}

pub(super) fn install(world: &mut World) {
    adjust!(world,
        "PlantAdjustNutrition" => Nutrition,
        "PlantAdjustWater" => Water,
        "PlantAdjustWeeds" => Weeds,
        "PlantAdjustPests" => Pests,
        "PlantAdjustToxins" => Toxins,
        "PlantAdjustHealth" => Health,
        "PlantAdjustMutationMod" => MutationMod,
        "PlantAdjustPotency" => Potency,
        "PlantAdjustEndurance" => Endurance,
        "PlantAdjustLifespan" => Lifespan,
        "PlantAdjustYield" => Yield,
        "PlantAdjustMaturation" => Maturation,
        "PlantAdjustProduction" => Production,
        "PlantAffectGrowth" => Growth,
        "PlantAdjustWaterConsumption" => WaterConsumption,
        "PlantAdjustNutrientConsumption" => NutrientConsumption,
        "PlantAdjustLowHeatTolerance" => LowHeat,
        "PlantAdjustHighHeatTolerance" => HighHeat,
        "PlantAdjustLowPressureTolerance" => LowPressure,
        "PlantAdjustHighPressureTolerance" => HighPressure,
        "PlantAdjustPestTolerance" => PestTolerance,
        "PlantAdjustWeedTolerance" => WeedTolerance,
        "PlantAdjustToxinsTolerance" => ToxinsTolerance,
    );
    simple!(world,
        "PlantCryoxadone" => Cryoxadone,
        "PlantDiethylamine" => Diethylamine,
        "PlantRestoreSeeds" => RestoreSeeds,
        "PlantDestroySeeds" => DestroySeeds,
        "PlantMutateHarvest" => MutateHarvest,
        "PlantMutateSpeciesChange" => SpeciesChange,
    );
    world.register_effect("RobustHarvest", |node| {
        Some(Arc::new(RobustHarvest {
            potency_limit: number(node, "potencyLimit").unwrap_or(50.0),
            potency_increase: number(node, "potencyIncrease").unwrap_or(3.0),
            seedless_threshold: number(node, "potencySeedlessThreshold").unwrap_or(30.0),
        }))
    });
    world.register_effect("PlantAdjustMutationLevel", |node| {
        Some(Arc::new(MutationLevel {
            table: text(node, "mutationTable")?,
            amount: amount(node),
        }))
    });
    world.register_effect("PlantChangeTraits", |node| {
        let change = match text(node, "type").as_deref() {
            Some("Add") => TraitChange::Add,
            Some("Remove") => TraitChange::Remove,
            _ => TraitChange::Toggle,
        };
        Some(Arc::new(ChangeTraits {
            name: text(node, "trait")?,
            change,
        }))
    });
    world.register_effect("PlantChangeStat", |node| {
        let range = node.get("applyRange")?;
        Some(Arc::new(ChangeStat {
            component: text(node, "targetComponent")?,
            field: text(node, "targetDataField")?,
            min: number(range, "min").unwrap_or(0.0),
            max: number(range, "max").unwrap_or(0.0),
            up: node.get("up").cloned(),
            down: node.get("down").cloned(),
        }))
    });
    world.register_effect("PlantMutateChemicals", |node| {
        let tables = node
            .get("randomChemTables")
            .and_then(DataNode::as_seq)
            .map(|l| {
                l.iter()
                    .filter_map(|n| n.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        Some(Arc::new(MutateChemicals { tables }))
    });
    for (name, exude) in [
        ("PlantMutateConsumeGases", false),
        ("PlantMutateExudeGases", true),
    ] {
        let parser: fn(&DataNode) -> Option<Arc<dyn EffectKind>> = if exude {
            |node| {
                Some(Arc::new(MutateGas {
                    exude: true,
                    min: number(node, "minValue").unwrap_or(0.01),
                    max: number(node, "maxValue").unwrap_or(0.5),
                }))
            }
        } else {
            |node| {
                Some(Arc::new(MutateGas {
                    exude: false,
                    min: number(node, "minValue").unwrap_or(0.01),
                    max: number(node, "maxValue").unwrap_or(0.5),
                }))
            }
        };
        world.register_effect(name, parser);
    }
}
