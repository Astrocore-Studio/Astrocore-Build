//! Лоток (гидропонный или грядка): держит воду, удобрения, сорняки, вредителей и яды. Раз в
//! 3 с реагенты почвы (`soil`) действуют на лоток и растение по своим «растительным»
//! эффектам и убывают на единицу каждый; при воде и удобрениях иногда растут сорняки.
//! Образец — `PlantTraySystem`, `PlantTrayComponent`, клиентский `PlantTrayVisualizerSystem`
//! SS14 @ 2f4a2aad.
//!
//! Отличие от SS14: лампочки лотка вычисляет сервер и шлёт внешним видом — у нас клиент не
//! знает состояния растения.

use std::time::Duration;

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{EventWorldExt, GameTime, GameWorldExt, Update};
use astrocore_loc::LocArg;
use astrocore_net::AppearanceWorldExt;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use super::plant::{self, PlantData, PlantHolder};
use crate::examine::{Examined, loc};
use crate::fixed_point::FixedPoint2;
use crate::solution_container::{self as containers, SolutionChanged};
use crate::solution_transfer::SolutionTransferred;

/// Лампочки лотка (`PlantTrayVisuals`).
pub const HEALTH_LIGHT: &str = "enum.PlantTrayVisuals.HealthLight";
pub const WATER_LIGHT: &str = "enum.PlantTrayVisuals.WaterLight";
pub const NUTRITION_LIGHT: &str = "enum.PlantTrayVisuals.NutritionLight";
pub const ALERT_LIGHT: &str = "enum.PlantTrayVisuals.AlertLight";
pub const HARVEST_LIGHT: &str = "enum.PlantTrayVisuals.HarvestLight";

fn hundred() -> f32 {
    100.0
}

fn ten() -> f32 {
    10.0
}

fn hundredth() -> f32 {
    0.01
}

fn half() -> f32 {
    0.5
}

fn one() -> f32 {
    1.0
}

fn two() -> f32 {
    2.0
}

fn three() -> f32 {
    3.0
}

fn soil() -> String {
    "soil".into()
}

/// Лоток (`PlantTrayComponent`). Время — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlantTray {
    #[serde(default = "hundred")]
    pub water_level: f32,
    #[serde(default = "hundred")]
    pub max_water_level: f32,
    #[serde(default = "hundred")]
    pub nutrition_level: f32,
    #[serde(default = "hundred")]
    pub max_nutrition_level: f32,
    #[serde(default)]
    pub weed_level: f32,
    #[serde(default = "ten")]
    pub max_weed_level: f32,
    #[serde(default)]
    pub pest_level: f32,
    #[serde(default = "ten")]
    pub max_pest_level: f32,
    #[serde(default)]
    pub toxin_level: f32,
    #[serde(default = "hundred")]
    pub max_toxin_level: f32,
    #[serde(default = "hundredth")]
    pub weed_growth_chance: f32,
    #[serde(default = "half")]
    pub weed_growth_amount: f32,
    #[serde(default = "one")]
    pub weed_coefficient: f32,
    #[serde(default = "two")]
    pub tray_consumption_multiplier: f32,
    #[serde(skip)]
    pub plant_entity: Option<Entity>,
    #[serde(default)]
    pub draw_warnings: bool,
    #[serde(default)]
    pub watering_sound: Option<SoundSpecifier>,
    #[serde(skip, default = "soil")]
    pub soil_solution_name: String,
    #[serde(skip)]
    pub next_update: Duration,
    #[serde(default = "three")]
    pub update_delay: f32,
}

/// Лоток обновился (`TrayUpdateEvent`). На лотке.
#[derive(Debug, Clone, Copy)]
pub struct TrayUpdate;

fn now(world: &World) -> Duration {
    world.resource::<GameTime>().cur_time()
}

/// Растение лотка (`TryGetPlant`).
pub fn get_plant(world: &World, tray: Entity) -> Option<Entity> {
    let plant = world.get::<PlantTray>(tray)?.plant_entity?;
    world.get::<plant::Plant>(plant).map(|_| plant)
}

/// Живое растение лотка (`TryGetAlivePlant`).
pub fn get_alive_plant(world: &World, tray: Entity) -> Option<Entity> {
    get_plant(world, tray).filter(|p| !plant::is_dead(world, *p))
}

fn change(world: &mut World, tray: Entity, f: impl FnOnce(&mut PlantTray)) {
    if let Some(mut component) = world.get_mut::<PlantTray>(tray) {
        f(&mut component);
    }
    update_visuals(world, tray);
}

/// Удобрения (`AdjustNutrient`).
pub fn adjust_nutrient(world: &mut World, tray: Entity, amount: f32) {
    change(world, tray, |t| {
        t.nutrition_level = (t.nutrition_level + amount).clamp(0.0, t.max_nutrition_level);
    });
}

/// Вода (`AdjustWater`): вода разбавляет яды.
pub fn adjust_water(world: &mut World, tray: Entity, amount: f32) {
    change(world, tray, |t| {
        t.water_level = (t.water_level + amount).clamp(0.0, t.max_water_level);
    });
    if amount > 0.0 {
        adjust_toxin(world, tray, -amount * 4.0);
    }
}

/// Вредители (`AdjustPest`).
pub fn adjust_pest(world: &mut World, tray: Entity, amount: f32) {
    change(world, tray, |t| {
        t.pest_level = (t.pest_level + amount).clamp(0.0, t.max_pest_level);
    });
}

/// Яды (`AdjustToxin`).
pub fn adjust_toxin(world: &mut World, tray: Entity, amount: f32) {
    change(world, tray, |t| {
        t.toxin_level = (t.toxin_level + amount).clamp(0.0, t.max_toxin_level);
    });
}

/// Сорняки (`AdjustWeed`).
pub fn adjust_weed(world: &mut World, tray: Entity, amount: f32) {
    change(world, tray, |t| {
        t.weed_level = (t.weed_level + amount * t.weed_coefficient).clamp(0.0, t.max_weed_level);
    });
}

/// Пороги предупреждений (`GetWeedThreshold` и соседи).
pub fn weed_threshold(tray: &PlantTray) -> bool {
    tray.weed_level >= tray.max_weed_level * 0.5
}

pub fn pest_threshold(tray: &PlantTray) -> bool {
    tray.pest_level >= tray.max_pest_level * 0.5
}

pub fn toxin_threshold(tray: &PlantTray) -> bool {
    tray.toxin_level >= tray.max_toxin_level * 0.5
}

pub fn water_threshold(tray: &PlantTray) -> bool {
    tray.water_level <= tray.max_water_level * 0.1
}

pub fn nutrient_threshold(tray: &PlantTray) -> bool {
    tray.nutrition_level <= tray.max_nutrition_level * 0.1
}

/// Посадить в лоток (`PlantingPlantInTray`): растение становится дочерним лотку.
pub fn planting_plant_in_tray(
    world: &mut World,
    tray: Entity,
    plant_entity: Entity,
    health_override: Option<f32>,
) {
    if world.get::<PlantTray>(tray).is_none() {
        return;
    }
    plant::planting_plant(world, plant_entity, health_override);
    let _ = astrocore_map::TransformWorldExt::set_coordinates(
        world,
        plant_entity,
        astrocore_map::EntityCoordinates::new(tray, astrocore_math::Vec2::ZERO),
        None,
    );
    if let Some(mut component) = world.get_mut::<PlantTray>(tray) {
        component.plant_entity = Some(plant_entity);
    }
    plant::update_visuals(world, plant_entity);
}

/// Реагенты почвы действуют и убывают (`UpdateReagents`).
pub fn update_reagents(world: &mut World, tray: Entity) {
    let Some(name) = world
        .get::<PlantTray>(tray)
        .map(|t| t.soil_solution_name.clone())
    else {
        return;
    };
    let Some((soln, solution)) = containers::solution_named(world, tray, &name) else {
        return;
    };
    if solution.volume <= FixedPoint2::ZERO {
        return;
    }
    let plant_entity = get_plant(world, tray);
    for (reagent, quantity) in solution.contents {
        if quantity.float() < 1.0 {
            continue;
        }
        let effects = crate::metabolism::reagent_metabolisms(world, &reagent.prototype)
            .plant
            .clone();
        crate::entity_effects::apply_effects(world, tray, &effects, quantity.float(), None);
        if let Some(plant_entity) = plant_entity
            && world.get_entity(plant_entity).is_ok()
        {
            crate::entity_effects::apply_effects(
                world,
                plant_entity,
                &effects,
                quantity.float(),
                None,
            );
        }
    }
    containers::remove_each_reagent(world, soln, FixedPoint2::new(1));
}

fn growth_weeds(world: &mut World, tray: Entity) {
    let Some(component) = world.get::<PlantTray>(tray).cloned() else {
        return;
    };
    if component.water_level <= 10.0 || component.nutrition_level <= 5.0 {
        return;
    }
    if crate::random::random(world).prob(component.weed_growth_chance) {
        adjust_weed(world, tray, component.weed_growth_amount);
    }
}

fn update(world: &mut World) {
    let time = now(world);
    let due: Vec<(Entity, f32)> = world
        .query::<(Entity, &PlantTray)>()
        .iter(world)
        .filter(|(_, t)| t.next_update <= time)
        .map(|(e, t)| (e, t.update_delay))
        .collect();
    for (tray, delay) in due {
        if let Some(mut component) = world.get_mut::<PlantTray>(tray) {
            component.next_update = time + Duration::from_secs_f32(delay);
        }
        update_reagents(world, tray);
        growth_weeds(world, tray);
        world.raise(tray, &mut TrayUpdate);
    }
}

/// Лампочки лотка (`PlantTrayVisualizerSystem.UpdateTrayWarnings`).
pub fn update_visuals(world: &mut World, tray: Entity) {
    super::analyzer::update_tray_ui(world, tray);
    let Some(component) = world.get::<PlantTray>(tray).cloned() else {
        return;
    };
    if !component.draw_warnings {
        return;
    }
    let water = water_threshold(&component);
    let nutrition = nutrient_threshold(&component);
    let mut alert =
        weed_threshold(&component) || toxin_threshold(&component) || pest_threshold(&component);
    let mut health = false;
    let mut harvest = false;
    if let Some(plant_entity) = get_plant(world, tray)
        && let Some(holder) = world.get::<PlantHolder>(plant_entity).cloned()
    {
        alert |= holder.improper_heat || holder.improper_pressure || holder.missing_gas;
        health = plant::health_threshold(world, plant_entity);
        harvest = holder.ready_for_harvest && !holder.dead;
    }
    world.set_appearance(tray, HEALTH_LIGHT, health);
    world.set_appearance(tray, WATER_LIGHT, water);
    world.set_appearance(tray, NUTRITION_LIGHT, nutrition);
    world.set_appearance(tray, ALERT_LIGHT, alert);
    world.set_appearance(tray, HARVEST_LIGHT, harvest);
}

/// Предупреждения лотка (`GetTrayWarningsMarkup`).
pub fn warnings_markup(world: &World, tray: Entity) -> String {
    let Some(component) = world.get::<PlantTray>(tray) else {
        return String::new();
    };
    let mut lines = Vec::new();
    let mut push = |cond: bool, key: &str| {
        if cond {
            lines.push(loc(world, key, &[]));
        }
    };
    push(
        weed_threshold(component),
        "tray-component-weed-high-level-warning",
    );
    push(
        water_threshold(component),
        "tray-component-water-low-warning",
    );
    push(
        nutrient_threshold(component),
        "tray-component-nutrient-low-warning",
    );
    push(
        toxin_threshold(component),
        "tray-component-toxin-high-level-warning",
    );
    push(
        pest_threshold(component),
        "tray-component-pest-high-level-warning",
    );
    if component.draw_warnings
        && let Some(plant_entity) = get_plant(world, tray)
        && let Some(holder) = world.get::<PlantHolder>(plant_entity)
    {
        push(
            holder.improper_heat,
            "tray-component-plant-improper-heat-warning",
        );
        push(
            holder.improper_pressure,
            "tray-component-plant-improper-pressure-warning",
        );
        push(
            holder.missing_gas,
            "tray-component-plant-missing-gas-warning",
        );
        push(
            plant::health_threshold(world, plant_entity),
            "tray-component-plant-health-warning",
        );
    }
    lines.join("\n")
}

fn on_examined(world: &mut World, tray: Entity, event: &mut Examined) {
    if !event.is_in_details_range {
        return;
    }
    let Some(component) = world.get::<PlantTray>(tray).cloned() else {
        return;
    };
    match get_plant(world, tray) {
        None => {
            let text = loc(world, "tray-component-nothing-planted-message", &[]);
            event.push_markup(text, 0);
        }
        Some(plant_entity) => {
            if let Some(data) = world.get::<PlantData>(plant_entity).cloned() {
                let name = loc(world, &data.name, &[]);
                let text = loc(
                    world,
                    "plant-component-something-already-growing-message",
                    &[("seedName", LocArg::from(name))],
                );
                event.push_markup(text, 0);
            }
        }
    }
    let water = loc(
        world,
        "tray-component-water-level-message",
        &[("waterLevel", LocArg::from(component.water_level as i64))],
    );
    event.push_markup(water, 0);
    let nutrition = loc(
        world,
        "tray-component-nutrient-level-message",
        &[(
            "nutritionLevel",
            LocArg::from(component.nutrition_level as i64),
        )],
    );
    event.push_markup(nutrition, 0);
    let warnings = warnings_markup(world, tray);
    if !warnings.is_empty() {
        event.push_markup(warnings, 0);
    }
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<PlantTray, Examined>(on_examined);
    world.subscribe::<PlantTray, SolutionTransferred>(|world, tray, _| {
        if let Some(sound) = world
            .get::<PlantTray>(tray)
            .and_then(|t| t.watering_sound.clone())
        {
            world.play_entity(&sound, tray, None);
        }
    });
    world.subscribe::<PlantTray, SolutionChanged>(|world, tray, _| update_visuals(world, tray));
    world.add_game_systems(Update, update);
}
