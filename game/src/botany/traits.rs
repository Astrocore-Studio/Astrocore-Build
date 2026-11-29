//! Признаки растений — компоненты: кудзу (разрастается сорняками и превращается в кудзу),
//! древесное (собирать только пилой), кричащее (кричит при сборе), бесплодное (без семян),
//! нежизнеспособное (болеет и не растёт), «образец взят». Образец — `PlantTraitsComponent` и
//! наследники, `PlantTraitKudzuSystem`, `PlantTraitLigneousSystem`, `PlantTraitScreamSystem`,
//! `PlantTraitUnviableSystem`, `PlantTraitSampledSystem` SS14 @ 2f4a2aad.

use astrocore_audio::{AudioParams, AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{EventWorldExt, RegistryWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use super::plant::{self, PlantGrow, PlantHarvestAttempt, PlantHarvested, PlantHolder};
use super::tray::{self, PlantTray};
use crate::examine::loc;
use crate::interaction::InteractUsing;
use crate::popups::{PopupType, PopupWorldExt};
use crate::tools::ToolWorldExt;

fn weak_kudzu() -> String {
    "WeakKudzu".into()
}

fn ten() -> f32 {
    10.0
}

fn one() -> f32 {
    1.0
}

fn sawing() -> String {
    "Sawing".into()
}

fn scream() -> SoundSpecifier {
    SoundSpecifier::collection("PlantScreams").with_params(AudioParams {
        volume: -10.0,
        ..AudioParams::default()
    })
}

fn six() -> f32 {
    6.0
}

fn state_of(key: &str) -> Option<String> {
    Some(format!("mutation-plant-description-{key}"))
}

fn noun_of(key: &str) -> Option<String> {
    Some(format!("mutation-plant-noun-{key}"))
}

/// Кудзу (`PlantTraitKudzuComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlantTraitKudzu {
    #[serde(default)]
    pub pollination_protected: bool,
    #[serde(default = "kudzu_state")]
    pub trait_state: Option<String>,
    #[serde(default = "kudzu_noun")]
    pub trait_name: Option<String>,
    #[serde(default = "weak_kudzu")]
    pub kudzu_prototype: String,
    #[serde(default = "ten")]
    pub weed_level_threshold: f32,
    #[serde(default = "one")]
    pub weed_growth_amount: f32,
}

fn kudzu_state() -> Option<String> {
    state_of("kudzu")
}

fn kudzu_noun() -> Option<String> {
    noun_of("kudzu")
}

/// Древесное (`PlantTraitLigneousComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlantTraitLigneous {
    #[serde(default)]
    pub pollination_protected: bool,
    #[serde(default = "ligneous_state")]
    pub trait_state: Option<String>,
    #[serde(default = "ligneous_noun")]
    pub trait_name: Option<String>,
    #[serde(default = "sawing")]
    pub harvest_tool_quality: String,
}

fn ligneous_state() -> Option<String> {
    state_of("ligneous")
}

fn ligneous_noun() -> Option<String> {
    noun_of("ligneous")
}

/// Образец уже взят (`PlantTraitSampledComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlantTraitSampled {
    #[serde(default)]
    pub pollination_protected: bool,
    #[serde(default = "sampled_state")]
    pub trait_state: Option<String>,
    #[serde(default = "sampled_noun")]
    pub trait_name: Option<String>,
}

fn sampled_state() -> Option<String> {
    state_of("sampled")
}

fn sampled_noun() -> Option<String> {
    noun_of("sampled")
}

/// Кричит (`PlantTraitScreamComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlantTraitScream {
    #[serde(default)]
    pub pollination_protected: bool,
    #[serde(default = "scream_state")]
    pub trait_state: Option<String>,
    #[serde(default = "scream_noun")]
    pub trait_name: Option<String>,
    #[serde(default = "scream")]
    pub scream_sound: SoundSpecifier,
}

fn scream_state() -> Option<String> {
    state_of("scream")
}

fn scream_noun() -> Option<String> {
    noun_of("scream")
}

/// Без семян (`PlantTraitSeedlessComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlantTraitSeedless {
    #[serde(default)]
    pub pollination_protected: bool,
    #[serde(default = "seedless_state")]
    pub trait_state: Option<String>,
    #[serde(default = "seedless_noun")]
    pub trait_name: Option<String>,
}

fn seedless_state() -> Option<String> {
    state_of("seedless")
}

fn seedless_noun() -> Option<String> {
    noun_of("seedless")
}

/// Нежизнеспособное (`PlantTraitUnviableComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlantTraitUnviable {
    #[serde(default)]
    pub pollination_protected: bool,
    #[serde(default = "unviable_state")]
    pub trait_state: Option<String>,
    #[serde(default = "unviable_noun")]
    pub trait_name: Option<String>,
    #[serde(default = "six")]
    pub unviable_damage: f32,
}

fn unviable_state() -> Option<String> {
    state_of("unviable")
}

fn unviable_noun() -> Option<String> {
    noun_of("unviable")
}

/// Имена компонентов признаков в порядке полного имени типа SS14 (для осмотра).
pub const TRAITS: [&str; 6] = [
    "PlantTraitKudzu",
    "PlantTraitLigneous",
    "PlantTraitSampled",
    "PlantTraitScream",
    "PlantTraitSeedless",
    "PlantTraitUnviable",
];

/// Данные признака сущности по имени компонента: (строка осмотра, название, защищён).
pub fn trait_info(
    world: &World,
    entity: Entity,
    name: &str,
) -> Option<(Option<String>, Option<String>, bool)> {
    macro_rules! info {
        ($t:ty) => {
            world.get::<$t>(entity).map(|c| {
                (
                    c.trait_state.clone(),
                    c.trait_name.clone(),
                    c.pollination_protected,
                )
            })
        };
    }
    match name {
        "PlantTraitKudzu" => info!(PlantTraitKudzu),
        "PlantTraitLigneous" => info!(PlantTraitLigneous),
        "PlantTraitSampled" => info!(PlantTraitSampled),
        "PlantTraitScream" => info!(PlantTraitScream),
        "PlantTraitSeedless" => info!(PlantTraitSeedless),
        "PlantTraitUnviable" => info!(PlantTraitUnviable),
        _ => None,
    }
}

/// Строки осмотра признаков (`GetPlantMutationDescriptions`).
pub fn trait_states(world: &World, entity: Entity) -> Vec<String> {
    TRAITS
        .iter()
        .filter_map(|name| trait_info(world, entity, name)?.0)
        .collect()
}

/// Признак по имени со значениями по умолчанию (`IComponentFactory.GetComponent`).
pub fn insert_default(world: &mut World, entity: Entity, name: &str) -> bool {
    let empty = astrocore_data::parse_yaml("{}").expect("пустой узел");
    let Some(info) = world
        .get_resource::<astrocore_ecs::ComponentRegistry>()
        .and_then(|r| r.get(name))
        .cloned()
    else {
        return false;
    };
    let Ok(parsed) = info.parse(&empty) else {
        return false;
    };
    parsed.component.insert_clone(world, entity);
    true
}

fn on_kudzu_grow(world: &mut World, plant_entity: Entity, event: &mut PlantGrow) {
    let Some(kudzu) = world.get::<PlantTraitKudzu>(plant_entity).cloned() else {
        return;
    };
    let Some(tray_entity) = event.tray else {
        return;
    };
    if world.get::<PlantTray>(tray_entity).is_none() {
        return;
    }
    if !event.force_update {
        plant::adjust_age(world, plant_entity, 1);
    }
    let Some(soil) = world.get::<PlantTray>(tray_entity).cloned() else {
        return;
    };
    if soil.water_level > 10.0 && soil.nutrition_level > 5.0 {
        tray::adjust_weed(world, tray_entity, kudzu.weed_growth_amount);
    }
    let weeds = world
        .get::<PlantTray>(tray_entity)
        .map_or(0.0, |t| t.weed_level);
    // Превращается в кудзу.
    if weeds >= kudzu.weed_level_threshold {
        if let Some(at) = astrocore_map::TransformWorldExt::map_coordinates(world, plant_entity)
            && let Some(place) = astrocore_map::MapWorldExt::snap_to_grid_or_map(world, at)
        {
            let _ =
                astrocore_map::SpawnWorldExt::spawn_attached(world, &kudzu.kudzu_prototype, place);
        }
        world.entity_mut(plant_entity).remove::<PlantTraitKudzu>();
        plant::kill_plant(world, plant_entity);
    }
}

fn on_ligneous_interact(world: &mut World, plant_entity: Entity, event: &mut InteractUsing) {
    if event.handled {
        return;
    }
    let Some(quality) = world
        .get::<PlantTraitLigneous>(plant_entity)
        .map(|l| l.harvest_tool_quality.clone())
    else {
        return;
    };
    if !world
        .get::<PlantHolder>(plant_entity)
        .is_some_and(|h| h.ready_for_harvest)
        || plant::is_dead(world, plant_entity)
    {
        return;
    }
    // Древесное режут пилой.
    if !world.has_quality(event.used, &quality) {
        return;
    }
    plant::try_handle_harvest(world, plant_entity, event.user, Some(event.used));
    event.handled = true;
}

fn on_ligneous_harvest(world: &mut World, plant_entity: Entity, event: &mut PlantHarvestAttempt) {
    let Some(quality) = world
        .get::<PlantTraitLigneous>(plant_entity)
        .map(|l| l.harvest_tool_quality.clone())
    else {
        return;
    };
    if event
        .used
        .is_some_and(|used| world.has_quality(used, &quality))
    {
        return;
    }
    let text = loc(world, "plant-component-ligneous-cant-harvest-message", &[]);
    world.popup_cursor(&text, event.user, PopupType::Small);
    event.cancelled = true;
}

pub(super) fn register(world: &mut World) {
    world.register_data_component::<PlantTraitKudzu>();
    world.register_data_component::<PlantTraitLigneous>();
    world.register_data_component::<PlantTraitSampled>();
    world.register_data_component::<PlantTraitScream>();
    world.register_data_component::<PlantTraitSeedless>();
    world.register_data_component::<PlantTraitUnviable>();
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<PlantTraitKudzu, PlantGrow>(on_kudzu_grow);
    world.subscribe::<PlantTraitUnviable, PlantGrow>(|world, plant_entity, _| {
        let damage = world
            .get::<PlantTraitUnviable>(plant_entity)
            .map_or(6.0, |u| u.unviable_damage);
        plant::affect_growth(world, plant_entity, -1);
        plant::adjust_health(world, plant_entity, -damage);
    });
    world.subscribe::<PlantTraitScream, PlantHarvested>(|world, plant_entity, _| {
        if let Some(sound) = world
            .get::<PlantTraitScream>(plant_entity)
            .map(|s| s.scream_sound.clone())
        {
            world.play_entity(&sound, plant_entity, None);
        }
    });
    world.subscribe::<PlantTraitLigneous, InteractUsing>(on_ligneous_interact);
    // Раньше системы урожая (`before: PlantHarvestSystem`).
    world.subscribe::<PlantTraitLigneous, PlantHarvestAttempt>(on_ligneous_harvest);
}
