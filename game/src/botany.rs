//! Ботаника: лотки и грядки, растения как сущности со свойствами-компонентами, рост и урожай,
//! семена и плоды с генами растения, мутации, эффекты реагентов на растения, инструменты.
//! Образец — `Content.Shared/Botany`, `Content.Server/Botany` SS14 @ 2f4a2aad; подробности —
//! в подмодулях.
//!

use astrocore_ecs::RegistryWorldExt;
use bevy_ecs::component::Component;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;

pub mod analyzer;
pub mod effects;
pub mod items;
pub mod mutations;
pub mod plant;
pub mod pollination;
pub mod traits;
pub mod tray;

fn one() -> f32 {
    1.0
}

fn two() -> f32 {
    2.0
}

/// Масштаб плода по силе (`PotencyVisualsComponent`): от наименьшего при силе 0 до
/// наибольшего при 100.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PotencyVisuals {
    #[serde(default = "one")]
    pub minimum_scale: f32,
    #[serde(default = "two")]
    pub maximum_scale: f32,
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<plant::Plant>();
    world.register_data_component::<plant::PlantData>();
    world.register_data_component::<plant::PlantHolder>();
    world.register_data_component::<plant::PlantGrowth>();
    world.register_data_component::<plant::PlantToxins>();
    world.register_data_component::<plant::PlantWeedPest>();
    world.register_data_component::<plant::PlantChemicals>();
    world.register_data_component::<plant::PlantAtmospheric>();
    world.register_data_component::<plant::PlantConsumeExudeGas>();
    world.register_data_component::<plant::PlantHarvest>();
    world.register_data_component::<tray::PlantTray>();
    traits::register(world);
    items::register(world);
    pollination::register(world);
    analyzer::register(world);
    world.register_data_component::<PotencyVisuals>();
    effects::install(world);
    if !side.is_server() {
        return;
    }
    // Признаки — раньше растения: древесное перехватывает клик пилой до передачи лотку.
    traits::install(world);
    plant::install(world);
    tray::install(world);
    items::install(world);
    pollination::install(world);
    analyzer::install(world);
}

#[cfg(test)]
mod tests;
