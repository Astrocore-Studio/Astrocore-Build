//! Растение — отдельная сущность, дочерняя лотку. Каждые 15 с у живого растения «шаг роста»:
//! оно стареет, пьёт воду и ест удобрения лотка, болеет без них, от сорняков, вредителей,
//! ядов, неподходящих температуры и давления, нехватки газов, а состарившись — от старости;
//! созревшее даёт урожай раз в `production` шагов. Сбор рукой (живое) или уборка (мёртвое).
//! Образец — `PlantSystem`, `PlantHolderSystem`, `PlantGrowthSystem`, `PlantHarvestSystem`,
//! `PlantToxinsSystem`, `PlantWeedPestSystem`, `PlantAtmosphericSystem`,
//! `PlantConsumeExudeGasSystem` и их компоненты SS14 @ 2f4a2aad.

use std::collections::BTreeMap;
use std::time::Duration;

use astrocore_data::DataNode;
use astrocore_ecs::{EventWorldExt, GameTime, GameWorldExt, LifecycleWorldExt, MapInit, MetaData};
use astrocore_loc::LocArg;
use astrocore_map::TransformWorldExt;
use astrocore_net::AppearanceWorldExt;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use super::tray::{self, PlantTray};
use crate::admin_logs::LogImpact;
use crate::cloning_settings::CloningEvent;
use crate::damage::DamageDealt;
use crate::examine::{Examined, loc};
use crate::fixed_point::FixedPoint2;
use crate::interaction::{InteractHand, InteractUsing, InteractionWorldExt};
use crate::popups::{PopupType, PopupWorldExt};

/// Вид растения (`PlantLayers.Plant`): состояние слоя — `dead`, `harvest` или `stage-N`.
pub const PLANT_STATE: &str = "enum.PlantVisuals.State";

fn hundred() -> f32 {
    100.0
}

fn one() -> f32 {
    1.0
}

fn one_i() -> i32 {
    1
}

fn two_i() -> i32 {
    2
}

fn four() -> f32 {
    4.0
}

fn six() -> i32 {
    6
}

fn ten() -> f32 {
    10.0
}

fn twenty_five() -> f32 {
    25.0
}

fn three() -> f32 {
    3.0
}

fn fifteen() -> f32 {
    15.0
}

fn noun() -> String {
    "seeds-noun-seeds".into()
}

/// Свойства растения (`PlantComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plant {
    /// Мутации (`RandomPlantMutation`) как данные: эффект разбирается при применении.
    #[serde(default)]
    pub mutations: Vec<DataNode>,
    #[serde(default = "hundred")]
    pub endurance: f32,
    #[serde(default, rename = "yield")]
    pub yield_: i32,
    #[serde(default)]
    pub lifespan: f32,
    #[serde(default = "four")]
    pub old_age_damage: f32,
    #[serde(default)]
    pub maturation: f32,
    #[serde(default)]
    pub production: f32,
    #[serde(default = "six")]
    pub growth_stages: i32,
    #[serde(default = "one")]
    pub potency: f32,
}

/// Вид, семена и плоды (`PlantDataComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlantData {
    #[serde(default = "noun")]
    pub noun: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub packet_prototype: String,
    #[serde(default)]
    pub mutation_prototypes: Vec<String>,
    #[serde(default)]
    pub product_prototypes: Vec<String>,
    #[serde(default)]
    pub harvest_log_impact: Option<LogImpact>,
    #[serde(default)]
    pub plant_log_impact: Option<LogImpact>,
}

/// Жизнь растения (`PlantHolderComponent`). Время — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlantHolder {
    #[serde(default = "one_i")]
    pub age: i32,
    #[serde(default)]
    pub skip_aging: i32,
    #[serde(default)]
    pub dead: bool,
    #[serde(default = "one_i")]
    pub yield_mod: i32,
    #[serde(default = "two_i")]
    pub max_yield_mod: i32,
    #[serde(default)]
    pub mutation_levels: BTreeMap<String, f32>,
    #[serde(default = "twenty_five")]
    pub max_mutation_level: f32,
    #[serde(default = "one")]
    pub mutation_mod: f32,
    #[serde(default = "three")]
    pub max_mutation_mod: f32,
    #[serde(default = "hundred")]
    pub health: f32,
    #[serde(default)]
    pub ready_for_harvest: bool,
    #[serde(default)]
    pub last_harvest: i32,
    #[serde(default = "fifteen")]
    pub cycle_delay: f32,
    /// Время сервера прошлого шага; `None` — шага ещё не было.
    #[serde(skip)]
    pub last_cycle: Option<Duration>,
    #[serde(default)]
    pub improper_heat: bool,
    #[serde(default)]
    pub improper_pressure: bool,
    #[serde(default)]
    pub missing_gas: bool,
}

impl Default for PlantHolder {
    fn default() -> Self {
        Self {
            age: 1,
            skip_aging: 0,
            dead: false,
            yield_mod: 1,
            max_yield_mod: 2,
            mutation_levels: BTreeMap::new(),
            max_mutation_level: 25.0,
            mutation_mod: 1.0,
            max_mutation_mod: 3.0,
            health: 100.0,
            ready_for_harvest: false,
            last_harvest: 0,
            cycle_delay: 15.0,
            last_cycle: None,
            improper_heat: false,
            improper_pressure: false,
            missing_gas: false,
        }
    }
}

/// Потребление воды и удобрений (`PlantGrowthComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlantGrowth {
    #[serde(default = "half")]
    pub water_consumption: f32,
    #[serde(default = "three_quarters")]
    pub nutrient_consumption: f32,
}

fn half() -> f32 {
    0.5
}

fn three_quarters() -> f32 {
    0.75
}

/// Стойкость к ядам (`PlantToxinsComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlantToxins {
    #[serde(default = "four")]
    pub toxins_tolerance: f32,
    #[serde(default = "ten")]
    pub toxin_uptake_divisor: f32,
}

fn five() -> f32 {
    5.0
}

fn hundredth() -> f32 {
    0.01
}

/// Сорняки и вредители (`PlantWeedPestComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlantWeedPest {
    #[serde(default = "five")]
    pub weed_tolerance: f32,
    #[serde(default = "one")]
    pub weed_damage_amount: f32,
    #[serde(default = "five")]
    pub pest_tolerance: f32,
    #[serde(default = "hundredth")]
    pub pest_growth_chance: f32,
    #[serde(default = "half")]
    pub pest_growth_amount: f32,
    #[serde(default = "one")]
    pub pest_damage_amount: f32,
}

fn epsilon() -> FixedPoint2 {
    FixedPoint2::EPSILON
}

fn yes() -> bool {
    true
}

/// Реагент плода (`PlantChemQuantity`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlantChemQuantity {
    #[serde(default = "epsilon")]
    pub min: FixedPoint2,
    #[serde(default)]
    pub max: FixedPoint2,
    #[serde(default)]
    pub potency_divisor: f32,
    #[serde(default = "yes")]
    pub inherent: bool,
}

/// Реагенты плодов (`PlantChemicalsComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlantChemicals {
    pub chemicals: BTreeMap<String, PlantChemQuantity>,
}

fn two() -> f32 {
    2.0
}

/// Терпимость к воздуху (`PlantAtmosphericComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlantAtmospheric {
    #[serde(default = "two")]
    pub heat_tolerance_damage: f32,
    #[serde(default = "low_heat")]
    pub low_heat_tolerance: f32,
    #[serde(default = "high_heat")]
    pub high_heat_tolerance: f32,
    #[serde(default = "two")]
    pub pressure_tolerance_damage: f32,
    #[serde(default = "low_pressure")]
    pub low_pressure_tolerance: f32,
    #[serde(default = "high_pressure")]
    pub high_pressure_tolerance: f32,
}

fn low_heat() -> f32 {
    283.0
}

fn high_heat() -> f32 {
    303.0
}

fn low_pressure() -> f32 {
    81.0
}

fn high_pressure() -> f32 {
    121.0
}

/// Газы растения (`PlantConsumeExudeGasComponent`): имя газа → молей за шаг.
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PlantConsumeExudeGas {
    pub consume_gasses: BTreeMap<String, f32>,
    pub exude_gasses: BTreeMap<String, f32>,
}

/// Повтор урожая (`HarvestType`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum HarvestType {
    #[default]
    NoRepeat,
    Repeat,
    SelfHarvest,
}

/// Урожай (`PlantHarvestComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PlantHarvest {
    pub harvest_repeat: HarvestType,
}

/// Шаг роста (`PlantGrowEvent`). На растении.
#[derive(Debug, Clone, Copy)]
pub struct PlantGrow {
    pub tray: Option<Entity>,
    pub force_update: bool,
}

/// Перед сбором (`PlantHarvestAttemptEvent`). На растении.
#[derive(Debug, Clone, Copy)]
pub struct PlantHarvestAttempt {
    pub user: Entity,
    pub target: Entity,
    pub used: Option<Entity>,
    pub cancelled: bool,
}

/// Собрали (`PlantHarvestedEvent`). На растении.
#[derive(Debug, Clone, Copy)]
pub struct PlantHarvested {
    pub user: Entity,
    pub target: Entity,
}

/// Событие растения, переданное лотку (`PlantHolderRelayedEvent`).
#[derive(Debug)]
pub struct PlantHolderRelayed<'a, E> {
    pub args: &'a mut E,
    pub applied_to: Entity,
}

fn now(world: &World) -> Duration {
    world.resource::<GameTime>().cur_time()
}

fn rng(world: &mut World) -> bevy_ecs::world::Mut<'_, crate::random::GameRandom> {
    crate::random::random(world)
}

/// Лоток растения (`TryGetTray`): родитель по положению, если это лоток.
pub fn get_tray(world: &World, plant: Entity) -> Option<Entity> {
    world.get::<Plant>(plant)?;
    let parent = world.coordinates(plant)?.parent;
    world.get::<PlantTray>(parent).map(|_| parent)
}

/// Мертво ли (`IsDead`).
pub fn is_dead(world: &World, plant: Entity) -> bool {
    world.get::<PlantHolder>(plant).is_some_and(|h| h.dead)
}

/// Здоровье не выше половины выносливости (`GetHealthThreshold`).
pub fn health_threshold(world: &World, plant: Entity) -> bool {
    let (Some(holder), Some(core)) = (world.get::<PlantHolder>(plant), world.get::<Plant>(plant))
    else {
        return false;
    };
    holder.health <= core.endurance * 0.5
}

/// Убить (`KillPlant`).
pub fn kill_plant(world: &mut World, plant: Entity) {
    if let Some(mut holder) = world.get_mut::<PlantHolder>(plant) {
        holder.dead = true;
        holder.health = holder.health.max(0.0);
    }
    update_visuals(world, plant);
}

/// Изменить здоровье в пределах выносливости (`AdjustsHealth`).
pub fn adjust_health(world: &mut World, plant: Entity, amount: f32) {
    let Some(endurance) = world.get::<Plant>(plant).map(|p| p.endurance) else {
        return;
    };
    let dying = {
        let Some(mut holder) = world.get_mut::<PlantHolder>(plant) else {
            return;
        };
        holder.health = (holder.health + amount).clamp(0.0, endurance);
        holder.health <= 0.0
    };
    if dying {
        kill_plant(world, plant);
    }
}

/// Накопить мутации по таблице (`AdjustsMutationLevel`).
pub fn adjust_mutation_level(world: &mut World, plant: Entity, table: &str, amount: f32) {
    let ignore_mod = world
        .get_resource::<astrocore_prototypes::Prototypes>()
        .and_then(|p| p.resolved_node("randomPlantMutationList", table))
        .and_then(|n| crate::entity_effects::flag(n, "ignoreMutationMod"))
        .unwrap_or(false);
    let dying = {
        let Some(mut holder) = world.get_mut::<PlantHolder>(plant) else {
            return;
        };
        let current = holder.mutation_levels.get(table).copied().unwrap_or(0.0);
        let adjustment = if ignore_mod {
            amount
        } else {
            amount * holder.mutation_mod
        };
        let max = holder.max_mutation_level;
        holder
            .mutation_levels
            .insert(table.to_owned(), (current + adjustment).clamp(0.0, max));
        holder.health <= 0.0
    };
    if dying {
        kill_plant(world, plant);
    }
}

/// Изменить множитель мутаций (`AdjustsMutationMod`).
pub fn adjust_mutation_mod(world: &mut World, plant: Entity, amount: f32) {
    if let Some(mut holder) = world.get_mut::<PlantHolder>(plant) {
        holder.mutation_mod = (holder.mutation_mod + amount).clamp(0.0, holder.max_mutation_mod);
    }
}

/// Изменить возраст (`AdjustsAge`).
pub fn adjust_age(world: &mut World, plant: Entity, amount: i32) {
    if let Some(mut holder) = world.get_mut::<PlantHolder>(plant) {
        holder.age = (holder.age + amount).max(0);
    }
}

/// Изменить множитель урожая (`AdjustsYieldMod`).
pub fn adjust_yield_mod(world: &mut World, plant: Entity, amount: i32) {
    if let Some(mut holder) = world.get_mut::<PlantHolder>(plant) {
        holder.yield_mod = (holder.yield_mod + amount).clamp(1, holder.max_yield_mod);
    }
}

/// Пропустить шаги старения (`AdjustsSkipAging`).
pub fn adjust_skip_aging(world: &mut World, plant: Entity, amount: i32) {
    if let Some(mut holder) = world.get_mut::<PlantHolder>(plant) {
        holder.skip_aging = (holder.skip_aging + amount).max(0);
    }
}

/// Свойства растения (`AdjustPotency` и соседи).
pub fn adjust_plant(world: &mut World, plant: Entity, change: impl FnOnce(&mut Plant)) {
    if let Some(mut core) = world.get_mut::<Plant>(plant) {
        change(&mut core);
    }
}

/// Стадия роста (`GetGrowthStageValue`): от 1 до числа стадий.
pub fn growth_stage(world: &World, plant: Entity) -> i32 {
    let (Some(core), Some(holder)) = (world.get::<Plant>(plant), world.get::<PlantHolder>(plant))
    else {
        return 1;
    };
    let stage = if (holder.age as f32) < core.maturation {
        (holder.age as f32 * core.growth_stages as f32 / core.maturation) as i32
    } else {
        core.growth_stages
    };
    stage.max(1)
}

/// Возраст следующего урожая (`GetNextHarvestAge`).
pub fn next_harvest_age(world: &World, plant: Entity) -> i32 {
    let (Some(core), Some(holder)) = (world.get::<Plant>(plant), world.get::<PlantHolder>(plant))
    else {
        return 0;
    };
    if holder.ready_for_harvest {
        return holder.age;
    }
    let ticks = core.production.floor() as i32;
    let start = if (holder.age as f32) < core.maturation {
        core.maturation.ceil() as i32
    } else {
        holder.last_harvest + 1
    };
    holder.age.max(start + ticks)
}

/// Посадили (`PlantingPlant`): здоровье — выносливость или заданное.
pub fn planting_plant(world: &mut World, plant: Entity, health_override: Option<f32>) {
    let Some(endurance) = world.get::<Plant>(plant).map(|p| p.endurance) else {
        return;
    };
    if let Some(mut holder) = world.get_mut::<PlantHolder>(plant) {
        holder.health = health_override.unwrap_or(endurance);
    }
    update_visuals(world, plant);
}

/// Убрать растение (`RemovePlant`).
pub fn remove_plant(world: &mut World, plant: Entity) {
    if world.get::<Plant>(plant).is_some() {
        let tray = get_tray(world, plant);
        world.queue_delete(plant);
        if let Some(tray) = tray {
            if let Some(mut component) = world.get_mut::<PlantTray>(tray)
                && component.plant_entity == Some(plant)
            {
                component.plant_entity = None;
            }
            tray::update_visuals(world, tray);
        }
    }
}

/// Шаг роста растения (`UpdatePlant`); `force` — вне очереди.
pub fn update_plant(world: &mut World, plant: Entity, force: bool) {
    let time = now(world);
    let Some(holder) = world.get::<PlantHolder>(plant) else {
        return;
    };
    let delay = Duration::from_secs_f32(holder.cycle_delay);
    if !force && holder.last_cycle.is_some_and(|last| time < last + delay) {
        return;
    }
    if let Some(mut holder) = world.get_mut::<PlantHolder>(plant) {
        holder.last_cycle = Some(time);
    }
    if is_dead(world, plant) {
        return;
    }
    let tray = get_tray(world, plant);
    world.raise(
        plant,
        &mut PlantGrow {
            tray,
            force_update: force,
        },
    );
    // Мутации копятся до шага и срабатывают все разом.
    let levels: Vec<(String, f32)> = world
        .get::<PlantHolder>(plant)
        .map(|h| {
            h.mutation_levels
                .iter()
                .map(|(k, v)| (k.clone(), (*v).min(h.max_mutation_level)))
                .collect()
        })
        .unwrap_or_default();
    for (table, level) in levels {
        if level <= 0.0 {
            continue;
        }
        if let Some(mut holder) = world.get_mut::<PlantHolder>(plant) {
            holder.mutation_levels.insert(table.clone(), 0.0);
        }
        super::mutations::check_random_mutations(world, plant, &table, level);
    }
    if world
        .get::<PlantHolder>(plant)
        .is_some_and(|h| h.health <= 0.0)
    {
        kill_plant(world, plant);
    }
    update_visuals(world, plant);
}

/// Обновить вне очереди (`ForceUpdate`).
pub fn force_update(world: &mut World, plant: Entity) {
    if world.get::<Plant>(plant).is_none() {
        return;
    }
    adjust_skip_aging(world, plant, 1);
    update_plant(world, plant, true);
}

/// Вид растения и лампочки лотка.
pub fn update_visuals(world: &mut World, plant: Entity) {
    let Some(holder) = world.get::<PlantHolder>(plant).cloned() else {
        return;
    };
    let state = if holder.dead {
        "dead".to_owned()
    } else if holder.ready_for_harvest {
        "harvest".to_owned()
    } else {
        format!("stage-{}", growth_stage(world, plant))
    };
    world.set_appearance(plant, PLANT_STATE, state);
    if let Some(tray) = get_tray(world, plant) {
        tray::update_visuals(world, tray);
    }
    super::analyzer::update_plant_ui(world, plant);
}

fn on_plant_grow(world: &mut World, plant: Entity, _: &mut PlantGrow) {
    let (Some(core), Some(holder)) = (
        world.get::<Plant>(plant).cloned(),
        world.get::<PlantHolder>(plant),
    ) else {
        return;
    };
    // Слишком старое болеет.
    if holder.age as f32 > core.lifespan {
        adjust_health(world, plant, -core.old_age_damage);
    }
}

fn on_growth_grow(world: &mut World, plant: Entity, event: &mut PlantGrow) {
    let Some(growth) = world.get::<PlantGrowth>(plant).cloned() else {
        return;
    };
    let Some(tray) = event.tray else {
        return;
    };
    let Some(holder) = world.get::<PlantHolder>(plant).cloned() else {
        return;
    };
    if holder.skip_aging > 0 {
        adjust_skip_aging(world, plant, -1);
    } else if rng(world).prob(0.8) {
        adjust_age(world, plant, 1);
    }
    let Some(soil) = world.get::<PlantTray>(tray).cloned() else {
        return;
    };
    if growth.water_consumption > 0.0 && soil.water_level > 0.0 && rng(world).prob(0.75) {
        let amount = (growth.water_consumption * soil.tray_consumption_multiplier).max(0.0);
        tray::adjust_water(world, tray, -amount);
    }
    if growth.nutrient_consumption > 0.0 && soil.nutrition_level > 0.0 && rng(world).prob(0.75) {
        let amount = (growth.nutrient_consumption * soil.tray_consumption_multiplier).max(0.0);
        tray::adjust_nutrient(world, tray, -amount);
    }
    let health_mod = rng(world).range(1, 3) as f32;
    let skip = world.get::<PlantHolder>(plant).map_or(0, |h| h.skip_aging);
    if skip < 10 {
        let soil = world.get::<PlantTray>(tray).cloned().unwrap_or(soil);
        // Не хочет ли пить.
        if soil.water_level > 10.0 {
            let bonus = if rng(world).prob(0.35) { 1.0 } else { 0.0 };
            adjust_health(world, plant, bonus * health_mod);
        } else {
            affect_growth(world, plant, -1);
            adjust_health(world, plant, -health_mod);
        }
        if soil.nutrition_level > 5.0 {
            let bonus = if rng(world).prob(0.35) { 1.0 } else { 0.0 };
            adjust_health(world, plant, bonus * health_mod);
        } else {
            affect_growth(world, plant, -1);
            adjust_health(world, plant, -health_mod);
        }
    }
}

fn on_harvest_grow(world: &mut World, plant: Entity, _: &mut PlantGrow) {
    if world.get::<PlantHarvest>(plant).is_none() {
        return;
    }
    let Some(core) = world.get::<Plant>(plant).cloned() else {
        return;
    };
    if let Some(mut holder) = world.get_mut::<PlantHolder>(plant)
        && (holder.age as f32) < core.maturation
    {
        // Не созрело — отсчёт урожая от текущего возраста.
        holder.last_harvest = holder.age;
    }
    try_auto_harvest(world, plant);
    if let Some(mut holder) = world.get_mut::<PlantHolder>(plant) {
        let since = holder.age - holder.last_harvest;
        if since as f32 > core.production && !holder.ready_for_harvest {
            holder.ready_for_harvest = true;
            holder.last_harvest = holder.age;
        }
    }
}

fn on_weed_pest_grow(world: &mut World, plant: Entity, event: &mut PlantGrow) {
    let Some(weed_pest) = world.get::<PlantWeedPest>(plant).cloned() else {
        return;
    };
    let Some(tray) = event.tray else {
        return;
    };
    if world.get::<PlantTray>(tray).is_none() {
        return;
    }
    if rng(world).prob(weed_pest.pest_growth_chance) {
        tray::adjust_pest(world, tray, weed_pest.pest_growth_amount);
    }
    let Some(soil) = world.get::<PlantTray>(tray).cloned() else {
        return;
    };
    if soil.weed_level > weed_pest.weed_tolerance {
        adjust_health(world, plant, -weed_pest.weed_damage_amount);
    }
    if soil.pest_level > weed_pest.pest_tolerance {
        adjust_health(world, plant, -weed_pest.pest_damage_amount);
    }
}

fn on_toxins_grow(world: &mut World, plant: Entity, event: &mut PlantGrow) {
    let Some(toxins) = world.get::<PlantToxins>(plant).cloned() else {
        return;
    };
    let Some(tray) = event.tray else {
        return;
    };
    let (Some(soil), Some(holder)) = (
        world.get::<PlantTray>(tray).cloned(),
        world.get::<PlantHolder>(plant).cloned(),
    ) else {
        return;
    };
    if toxins.toxin_uptake_divisor <= 0.0 {
        return;
    }
    let uptake = (soil.toxin_level / toxins.toxin_uptake_divisor)
        .round()
        .max(1.0);
    if soil.toxin_level > toxins.toxins_tolerance {
        // Не больше оставшегося здоровья.
        let actual = uptake.min(holder.health);
        adjust_health(world, plant, -actual);
        tray::adjust_toxin(world, tray, -actual);
    } else {
        tray::adjust_toxin(world, tray, -uptake);
    }
}

fn on_atmospheric_grow(world: &mut World, plant: Entity, _: &mut PlantGrow) {
    let Some(atmos) = world.get::<PlantAtmospheric>(plant).cloned() else {
        return;
    };
    if world.get::<PlantHolder>(plant).is_none() {
        return;
    }
    let environment = crate::barotrauma::containing_mixture(world, plant)
        .unwrap_or_else(crate::atmos::gas::GasMixture::space);
    let temperature = environment.temperature();
    let improper_heat =
        temperature < atmos.low_heat_tolerance || temperature > atmos.high_heat_tolerance;
    if improper_heat {
        adjust_health(world, plant, -atmos.heat_tolerance_damage);
    }
    let pressure = environment.pressure();
    let improper_pressure =
        pressure < atmos.low_pressure_tolerance || pressure > atmos.high_pressure_tolerance;
    if improper_pressure {
        adjust_health(world, plant, -atmos.pressure_tolerance_damage);
    }
    if let Some(mut holder) = world.get_mut::<PlantHolder>(plant) {
        holder.improper_heat = improper_heat;
        holder.improper_pressure = improper_pressure;
    }
}

fn on_gas_grow(world: &mut World, plant: Entity, _: &mut PlantGrow) {
    let Some(gasses) = world.get::<PlantConsumeExudeGas>(plant).cloned() else {
        return;
    };
    let (Some(potency), true) = (
        world.get::<Plant>(plant).map(|p| p.potency),
        world.get::<PlantHolder>(plant).is_some(),
    ) else {
        return;
    };
    let mut missing = 0;
    let exude_count = gasses.exude_gasses.len();
    crate::barotrauma::with_containing_mixture(world, plant, true, |air| {
        for (gas, amount) in &gasses.consume_gasses {
            let Some(index) = crate::atmos::gas::gas_index(gas) else {
                continue;
            };
            if air.moles[index] < *amount {
                missing += 1;
                continue;
            }
            air.adjust_moles(index, -amount);
        }
        for (gas, amount) in &gasses.exude_gasses {
            let Some(index) = crate::atmos::gas::gas_index(gas) else {
                continue;
            };
            let moles = (amount * potency.round() / exude_count as f32)
                .round()
                .max(1.0);
            air.adjust_moles(index, moles);
        }
    });
    if missing > 0 {
        adjust_health(world, plant, -(missing as f32));
    }
    if let Some(mut holder) = world.get_mut::<PlantHolder>(plant) {
        holder.missing_gas = missing > 0;
    }
}

/// Сам собирается (`TryAutoHarvest`).
fn try_auto_harvest(world: &mut World, plant: Entity) {
    if world
        .get::<PlantHarvest>(plant)
        .is_none_or(|h| h.harvest_repeat != HarvestType::SelfHarvest)
    {
        return;
    }
    if let Some(data) = world.get::<PlantData>(plant).cloned()
        && let Some(impact) = data.harvest_log_impact
    {
        let name = loc(world, &data.name, &[]);
        let text = format!("Auto-harvested {name}");
        crate::admin_logs::add_admin_log(
            world,
            crate::admin_logs::LogType::Botany,
            impact,
            &text,
            &[],
            &[],
        );
    }
    do_harvest(world, plant, plant);
}

/// Собрать, если готово (`TryHandleHarvest`); `true` — обработано, даже если отменено.
pub fn try_handle_harvest(
    world: &mut World,
    plant: Entity,
    user: Entity,
    used: Option<Entity>,
) -> bool {
    if !world
        .get::<PlantHolder>(plant)
        .is_some_and(|h| h.ready_for_harvest)
    {
        return false;
    }
    let mut attempt = PlantHarvestAttempt {
        user,
        target: plant,
        used,
        cancelled: false,
    };
    world.raise(plant, &mut attempt);
    if attempt.cancelled {
        return true;
    }
    if let Some(data) = world.get::<PlantData>(plant).cloned()
        && let Some(impact) = data.harvest_log_impact
    {
        let name = loc(world, &data.name, &[]);
        let text = format!(
            "{} harvested {name}",
            astrocore_loc::EntityNameWorldExt::entity_name(world, user)
        );
        crate::admin_logs::add_admin_log(
            world,
            crate::admin_logs::LogType::Botany,
            impact,
            &text,
            &[],
            &[],
        );
    }
    do_harvest(world, plant, user);
    true
}

/// Собрать урожай (`DoHarvest`): плоды под ногами собирающего.
pub fn do_harvest(world: &mut World, plant: Entity, user: Entity) {
    let (Some(holder), Some(core), Some(data), Some(harvest)) = (
        world.get::<PlantHolder>(plant).cloned(),
        world.get::<Plant>(plant).cloned(),
        world.get::<PlantData>(plant).cloned(),
        world.get::<PlantHarvest>(plant).cloned(),
    ) else {
        return;
    };
    if !holder.ready_for_harvest || data.product_prototypes.is_empty() || core.yield_ == 0 {
        return;
    }
    let name = loc(world, &data.name, &[]);
    let text = loc(
        world,
        "botany-harvest-success-message",
        &[("name", LocArg::from(name))],
    );
    world.popup_cursor(&text, user, PopupType::Medium);
    let mut total = 0;
    if core.yield_ >= 0 {
        total = if holder.yield_mod < 0 {
            core.yield_
        } else {
            core.yield_ * holder.yield_mod
        };
        total = total.max(1);
    }
    if let Some(at) = world.coordinates(user) {
        super::items::spawn_produce(world, plant, at, total);
    }
    if let Some(mut holder) = world.get_mut::<PlantHolder>(plant) {
        holder.ready_for_harvest = false;
        holder.last_harvest = holder.age;
    }
    update_visuals(world, plant);
    if harvest.harvest_repeat == HarvestType::NoRepeat {
        remove_plant(world, plant);
    }
    world.raise(
        plant,
        &mut PlantHarvested {
            user,
            target: plant,
        },
    );
}

/// Сбросить отсчёт урожая (`ResetHarvestProgress`).
pub fn reset_harvest_progress(world: &mut World, plant: Entity) {
    if let Some(mut holder) = world.get_mut::<PlantHolder>(plant) {
        holder.last_harvest = holder.age;
    }
}

/// Ускорить или замедлить рост (`AffectGrowth`).
pub fn affect_growth(world: &mut World, plant: Entity, amount: i32) {
    if amount == 0 {
        return;
    }
    let Some(core) = world.get::<Plant>(plant).cloned() else {
        return;
    };
    let Some(holder) = world.get::<PlantHolder>(plant).cloned() else {
        return;
    };
    let immature = (holder.age as f32) < core.maturation;
    let waiting = !holder.ready_for_harvest && core.yield_ <= 0;
    if amount > 0 {
        if immature {
            adjust_age(world, plant, amount);
        } else if waiting && let Some(mut holder) = world.get_mut::<PlantHolder>(plant) {
            holder.last_harvest -= amount;
        }
    } else if immature {
        adjust_skip_aging(world, plant, 1);
    } else if waiting && let Some(mut holder) = world.get_mut::<PlantHolder>(plant) {
        holder.last_harvest += amount;
    }
}

/// Следующий вид повтора урожая (`ChangeHarvestRepeat`).
pub fn change_harvest_repeat(world: &mut World, plant: Entity) {
    if let Some(mut harvest) = world.get_mut::<PlantHarvest>(plant) {
        harvest.harvest_repeat = match harvest.harvest_repeat {
            HarvestType::NoRepeat => HarvestType::Repeat,
            HarvestType::Repeat => HarvestType::SelfHarvest,
            other => other,
        };
    }
}

/// Предупреждения растения (`GetPlantWarningsMarkup`).
pub fn warnings_markup(world: &World, plant: Entity) -> String {
    let Some(holder) = world.get::<PlantHolder>(plant) else {
        return String::new();
    };
    let mut lines = Vec::new();
    if holder.improper_heat {
        lines.push(loc(world, "plant-component-improper-heat-warning", &[]));
    }
    if holder.improper_pressure {
        lines.push(loc(world, "plant-component-improper-pressure-warning", &[]));
    }
    if holder.missing_gas {
        lines.push(loc(world, "plant-component-missing-gas-warning", &[]));
    }
    if let Some(tray) = get_tray(world, plant).and_then(|t| world.get::<PlantTray>(t)) {
        if let Some(toxins) = world.get::<PlantToxins>(plant)
            && tray.toxin_level > toxins.toxins_tolerance
        {
            lines.push(loc(world, "plant-component-toxins-high-warning", &[]));
        }
        if let Some(weed_pest) = world.get::<PlantWeedPest>(plant) {
            if tray.weed_level > weed_pest.weed_tolerance {
                lines.push(loc(world, "plant-component-weeds-high-warning", &[]));
            }
            if tray.pest_level > weed_pest.pest_tolerance {
                lines.push(loc(world, "plant-component-pests-high-warning", &[]));
            }
        }
    }
    lines.join("\n")
}

/// Строки осмотра растущего (`GetPlantExamineMarkup`).
pub fn examine_markup(world: &World, plant: Entity) -> String {
    let (Some(core), Some(holder)) = (world.get::<Plant>(plant), world.get::<PlantHolder>(plant))
    else {
        return String::new();
    };
    let mut lines = Vec::new();
    if holder.dead {
        lines.push(loc(world, "plant-component-dead-plant-matter-message", &[]));
    }
    if health_threshold(world, plant) {
        let key = if holder.age as f32 > core.lifespan {
            "plant-component-plant-old-adjective"
        } else {
            "plant-component-plant-unhealthy-adjective"
        };
        let state = loc(world, key, &[]);
        lines.push(loc(
            world,
            "plant-component-something-already-growing-low-health-message",
            &[("healthState", state.into())],
        ));
    }
    lines.join("\n")
}

/// Урожайность и сила (`GetPlantStateMarkup`).
pub fn state_markup(world: &World, core: &Plant) -> String {
    [
        loc(
            world,
            "seed-component-plant-yield-text",
            &[("seedYield", LocArg::from(i64::from(core.yield_)))],
        ),
        loc(
            world,
            "seed-component-plant-potency-text",
            &[("seedPotency", LocArg::from(f64::from(core.potency)))],
        ),
    ]
    .join("\n")
}

fn on_examined(world: &mut World, plant: Entity, event: &mut Examined) {
    if !event.is_in_details_range {
        return;
    }
    let markup = examine_markup(world, plant);
    if !markup.is_empty() {
        event.push_markup(markup, 0);
    }
    for key in super::traits::trait_states(world, plant) {
        let text = loc(world, &key, &[]);
        event.push_markup(text, 0);
    }
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<Plant, MapInit>(|world, plant, _| planting_plant(world, plant, None));
    world.subscribe::<Plant, Examined>(on_examined);
    world.subscribe::<PlantHolder, CloningEvent>(|world, plant, event| {
        if !event.settings.event_components.contains("PlantHolder") {
            return;
        }
        if let Some(holder) = world.get::<PlantHolder>(plant).cloned() {
            world.entity_mut(event.clone).insert(holder);
        }
    });
    world.subscribe::<PlantHolder, DamageDealt>(|world, plant, event| {
        let total = event.damage.total().float();
        adjust_health(world, plant, -total);
    });
    // Порядок как у систем SS14: само растение, рост, урожай, сорняки, яды, воздух, газы.
    world.subscribe::<Plant, PlantGrow>(on_plant_grow);
    world.subscribe::<PlantGrowth, PlantGrow>(on_growth_grow);
    world.subscribe::<PlantHolder, PlantGrow>(on_harvest_grow);
    world.subscribe::<PlantWeedPest, PlantGrow>(on_weed_pest_grow);
    world.subscribe::<PlantToxins, PlantGrow>(on_toxins_grow);
    world.subscribe::<PlantAtmospheric, PlantGrow>(on_atmospheric_grow);
    world.subscribe::<PlantConsumeExudeGas, PlantGrow>(on_gas_grow);
    world.subscribe::<PlantHolder, InteractHand>(|world, plant, event| {
        if event.handled {
            return;
        }
        if is_dead(world, plant) {
            event.handled = true;
            remove_plant(world, plant);
            return;
        }
        if try_handle_harvest(world, plant, event.user, None) {
            event.handled = true;
        }
    });
    // Клик предметом по растению — клик по его лотку (`PlantHolderRelayedEvent`).
    world.subscribe::<PlantHolder, InteractUsing>(|world, plant, event| {
        if event.handled {
            return;
        }
        let Some(tray) = get_tray(world, plant) else {
            return;
        };
        event.handled = world.interact_using(event.user, event.used, tray, event.click);
    });
    world.add_game_systems(astrocore_ecs::Update, update);
}

/// Каждый кадр — растения, которым пора (`PlantSystem.Update`).
fn update(world: &mut World) {
    let plants: Vec<Entity> = world
        .query::<(Entity, &PlantHolder, &MetaData)>()
        .iter(world)
        .map(|(e, _, _)| e)
        .collect();
    for plant in plants {
        update_plant(world, plant, false);
    }
}
