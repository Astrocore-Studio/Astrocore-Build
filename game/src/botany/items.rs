//! Семена, плоды и инструменты ботаники. Гены растения переносит «снимок» — пустая сущность с
//! копиями компонентов растения (по настройкам клонирования `PlantClone`): семена и плоды
//! хранят снимок своего растения, без снимка берётся прототип. Семенами засевают лоток, плоды
//! компостируют в лоток или перерабатывают экстрактором в семена, мотыга полет сорняки, лопата
//! выкапывает растение. Образец — `BotanySystem` (`Seed`, `Produce`), `BotanySeedSystem`,
//! `BotanyProduceSystem`, `BotanyHoeSystem`, `BotanyShovelSystem`, `SeedExtractorSystem`,
//! `SeedComponent`, `ProduceComponent`, `BotanyHoeComponent`, `ShovelComponent`,
//! `SeedExtractorComponent` SS14 @ 2f4a2aad.

use astrocore_ecs::{
    ComponentShutdown, EventWorldExt, LifecycleWorldExt, MetaData, RegistryWorldExt, component_name,
};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::{EntityCoordinates, SpawnWorldExt, TransformWorldExt};
use astrocore_math::Vec2;
use astrocore_net::AppearanceWorldExt;
use astrocore_prototypes::Prototypes;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use super::plant::{self, Plant, PlantChemicals, PlantData};
use super::traits::PlantTraitSeedless;
use super::tray::{self, PlantTray};
use crate::admin_logs::{LogType, add_admin_log};
use crate::examine::{Examined, loc};
use crate::fixed_point::FixedPoint2;
use crate::hands::HandsWorldExt;
use crate::interaction::{AfterInteract, InteractUsing};
use crate::popups::{PopupType, PopupWorldExt};
use crate::solution::ReagentId;
use crate::solution_container as containers;

/// Настройки снимка генов и снимка вместе с жизнью растения.
pub const PLANT_CLONE: &str = "PlantClone";
pub const PLANT_LIFECYCLE_CLONE: &str = "PlantLifecycleClone";
/// Сила плода для вида (`ProduceVisuals.Potency`).
pub const POTENCY_VISUALS: &str = "enum.ProduceVisuals.Potency";

/// Пакет семян (`SeedComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Seed {
    #[serde(default, rename = "plantId")]
    pub plant_proto_id: String,
    #[serde(skip)]
    pub plant_data: Option<Entity>,
    #[serde(default)]
    pub health_override: Option<f32>,
}

fn food() -> String {
    "food".into()
}

fn divider() -> f32 {
    2.5
}

/// Плод (`ProduceComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Produce {
    #[serde(default, rename = "plantId")]
    pub plant_proto_id: Option<String>,
    #[serde(skip)]
    pub plant_data: Option<Entity>,
    #[serde(default = "food")]
    pub target_solution: String,
    #[serde(default = "divider")]
    pub nutrient_divider: f32,
}

impl Default for Produce {
    fn default() -> Self {
        Self {
            plant_proto_id: None,
            plant_data: None,
            target_solution: food(),
            nutrient_divider: divider(),
        }
    }
}

fn five() -> f32 {
    5.0
}

/// Мотыга (`BotanyHoeComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotanyHoe {
    #[serde(default = "five")]
    pub weed_amount: f32,
}

fn one() -> f32 {
    1.0
}

/// Лопата (`ShovelComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shovel {
    #[serde(default = "one")]
    pub speed_modifier: f32,
}

/// Сколько семян (`MinMax` с целыми).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SeedRange {
    pub min: i32,
    pub max: i32,
}

fn base_seeds() -> SeedRange {
    SeedRange { min: 1, max: 3 }
}

/// Экстрактор семян (`SeedExtractorComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeedExtractor {
    #[serde(default = "base_seeds")]
    pub base_seeds: SeedRange,
}

/// Засеять лоток (`PlantingSeedAttemptEvent`). На лотке.
#[derive(Debug, Clone, Copy)]
pub struct PlantingSeedAttempt {
    pub seed: Entity,
    pub user: Entity,
    pub cancelled: bool,
}

/// Компостировать плод (`CompostingProduceAttemptEvent`). На лотке.
#[derive(Debug, Clone, Copy)]
pub struct CompostingProduceAttempt {
    pub produce: Entity,
    pub user: Entity,
    pub cancelled: bool,
}

/// Прополоть (`TrayHoeAttemptEvent`). На лотке.
#[derive(Debug, Clone, Copy)]
pub struct TrayHoeAttempt {
    pub hoe: Entity,
    pub user: Entity,
    pub cancelled: bool,
}

/// Выкопать (`TrayShovelAttemptEvent`). На лотке.
#[derive(Debug, Clone, Copy)]
pub struct TrayShovelAttempt {
    pub shovel: Entity,
    pub user: Entity,
    pub cancelled: bool,
}

/// Плод появился (`PlantProduceSpawnedEvent`). На растении.
#[derive(Debug, Clone, Copy)]
pub struct PlantProduceSpawned {
    pub produce: Entity,
}

/// Компонент растения из снимка, иначе из прототипа (`TryGetPlantComponent`).
pub fn plant_component<T: Component + Clone>(
    world: &World,
    snapshot: Option<Entity>,
    proto: Option<&str>,
) -> Option<T> {
    if let Some(found) = snapshot.and_then(|s| world.get::<T>(s)) {
        return Some(found.clone());
    }
    let prototype = world.get_resource::<Prototypes>()?.entity(proto?)?;
    let parsed = prototype.component(component_name::<T>())?.parsed.clone()?;
    parsed.as_any().downcast_ref::<T>().cloned()
}

/// Снять снимок генов (`ClonePlantSnapshotData`).
pub fn clone_snapshot(world: &mut World, source: Entity, lifecycle: bool) -> Option<Entity> {
    let id = if lifecycle {
        PLANT_LIFECYCLE_CLONE
    } else {
        PLANT_CLONE
    };
    let settings = crate::cloning_settings::settings(world, id)?;
    let snapshot = world.spawn_empty().id();
    crate::cloning_settings::clone_components(world, source, snapshot, &settings);
    Some(snapshot)
}

/// Удалить снимок (`DeletePlantSnapshot`).
pub fn delete_snapshot(world: &mut World, snapshot: Option<Entity>) {
    if let Some(snapshot) = snapshot
        && world.get_entity(snapshot).is_ok()
    {
        world.despawn(snapshot);
    }
}

/// Перенести снимок на растение (`ApplyPlantSnapshotData`).
pub fn apply_snapshot(
    world: &mut World,
    snapshot: Option<Entity>,
    target: Entity,
    lifecycle: bool,
) {
    let Some(snapshot) = snapshot.filter(|s| world.get_entity(*s).is_ok()) else {
        return;
    };
    let id = if lifecycle {
        PLANT_LIFECYCLE_CLONE
    } else {
        PLANT_CLONE
    };
    crate::cloning_settings::clone_components_by_id(world, snapshot, target, id);
}

/// Пакет семян (`SpawnSeedPacket`): в руку тому, кто получил.
pub fn spawn_seed_packet(
    world: &mut World,
    data: &PlantData,
    plant_proto_id: &str,
    snapshot: Option<Entity>,
    at: EntityCoordinates,
    user: Entity,
    health_override: Option<f32>,
) -> Option<Entity> {
    let item = world.spawn_attached(&data.packet_prototype, at).ok()?;
    let plant_data = snapshot.and_then(|s| clone_snapshot(world, s, false));
    let seed = Seed {
        plant_proto_id: plant_proto_id.to_owned(),
        plant_data,
        health_override,
    };
    world.entity_mut(item).insert(seed);
    let name = loc(world, &data.name, &[]);
    let noun = loc(world, &data.noun, &[]);
    let title = loc(
        world,
        "botany-seed-packet-name",
        &[("seedName", name.into()), ("seedNoun", noun.into())],
    );
    if let Some(mut meta) = world.get_mut::<MetaData>(item) {
        meta.name = Some(title);
    }
    world.try_pickup_any_hand(user, item, true);
    Some(item)
}

/// Вернуть растение в пакет семян (`TryRevertPlantToSeed`).
pub fn try_revert_plant_to_seed(world: &mut World, plant_entity: Entity) -> bool {
    let Some(data) = world.get::<PlantData>(plant_entity).cloned() else {
        return false;
    };
    let Some(tray) = plant::get_tray(world, plant_entity) else {
        return false;
    };
    let Some(seed) = plant_component::<Seed>(world, None, Some(&data.packet_prototype)) else {
        return false;
    };
    let Some(at) = world.coordinates(tray) else {
        return false;
    };
    spawn_seed_packet(
        world,
        &data,
        &seed.plant_proto_id,
        Some(plant_entity),
        at,
        tray,
        None,
    );
    plant::remove_plant(world, plant_entity);
    true
}

/// Плод вырос (`ProduceGrown`): мутации и реагенты по силе растения.
fn produce_grown(world: &mut World, produce: Entity) {
    let Some(component) = world.get::<Produce>(produce).cloned() else {
        return;
    };
    let proto = component.plant_proto_id.as_deref();
    let (Some(core), Some(chems)) = (
        plant_component::<Plant>(world, component.plant_data, proto),
        plant_component::<PlantChemicals>(world, component.plant_data, proto),
    ) else {
        return;
    };
    for mutation in &core.mutations {
        if super::mutations::applies_to_produce(mutation) {
            super::mutations::apply_mutation_effect(world, produce, mutation);
        }
    }
    let Some((soln, _)) = containers::ensure_solution(world, produce, &component.target_solution)
    else {
        return;
    };
    containers::modify(world, soln, |solution, _| {
        solution.remove_all();
        for (chem, quantity) in &chems.chemicals {
            let mut amount = quantity.min;
            if quantity.potency_divisor > 0.0 && core.potency > 0.0 {
                amount += FixedPoint2::from_f32(core.potency / quantity.potency_divisor);
            }
            let amount = amount.clamp(quantity.min, quantity.max.max(quantity.min));
            solution.max_volume += amount;
            solution.add_reagent(ReagentId::new(chem.clone()), amount);
        }
    });
}

/// Плоды растения (`SpawnProduce`).
pub fn spawn_produce(world: &mut World, plant_entity: Entity, at: EntityCoordinates, amount: i32) {
    let (Some(core), Some(data)) = (
        world.get::<Plant>(plant_entity).cloned(),
        world.get::<PlantData>(plant_entity).cloned(),
    ) else {
        return;
    };
    let proto = world
        .get::<MetaData>(plant_entity)
        .and_then(|m| m.prototype.clone());
    for _ in 0..amount {
        let index = crate::random::random(world).range(0, data.product_prototypes.len() as i32);
        let Some(product) = data.product_prototypes.get(index as usize) else {
            continue;
        };
        let offset = {
            let mut rng = crate::random::random(world);
            Vec2::new(
                (rng.next_f32() * 2.0 - 1.0) * 0.25,
                (rng.next_f32() * 2.0 - 1.0) * 0.25,
            )
        };
        let place = EntityCoordinates::new(at.parent, at.position + offset);
        let Ok(entity) = world.spawn_attached(product, place) else {
            continue;
        };
        let plant_data = clone_snapshot(world, plant_entity, false);
        let mut produce = world.get::<Produce>(entity).cloned().unwrap_or_default();
        delete_snapshot(world, produce.plant_data);
        produce.plant_proto_id = proto.as_deref().map(str::to_owned);
        produce.plant_data = plant_data;
        world.entity_mut(entity).insert(produce);
        produce_grown(world, entity);
        world.set_appearance(entity, POTENCY_VISUALS, core.potency);
        world.raise(plant_entity, &mut PlantProduceSpawned { produce: entity });
    }
}

fn on_seed_examined(world: &mut World, seed: Entity, event: &mut Examined) {
    if !event.is_in_details_range {
        return;
    }
    let Some(component) = world.get::<Seed>(seed).cloned() else {
        return;
    };
    let proto = Some(component.plant_proto_id.as_str());
    let (Some(core), Some(data)) = (
        plant_component::<Plant>(world, component.plant_data, proto),
        plant_component::<PlantData>(world, component.plant_data, proto),
    ) else {
        return;
    };
    let name = loc(world, &data.name, &[]);
    let text = loc(
        world,
        "seed-component-description",
        &[("seedName", LocArg::from(name))],
    );
    event.push_markup(text, 1);
    event.push_markup(plant::state_markup(world, &core), 1);
}

fn on_produce_examined(world: &mut World, produce: Entity, event: &mut Examined) {
    let Some(component) = world.get::<Produce>(produce).cloned() else {
        return;
    };
    let Some(core) = plant_component::<Plant>(
        world,
        component.plant_data,
        component.plant_proto_id.as_deref(),
    ) else {
        return;
    };
    for mutation in &core.mutations {
        // Мутации без действия на плод (разумность) не видны.
        if !super::mutations::applies_to_produce(mutation) {
            continue;
        }
        if let Some(key) = super::mutations::description(mutation) {
            let text = loc(world, &key, &[]);
            event.push_markup(text, 0);
        }
    }
}

fn on_planting(world: &mut World, tray_entity: Entity, event: &mut PlantingSeedAttempt) {
    if event.cancelled {
        return;
    }
    let user = event.user;
    if tray::get_plant(world, tray_entity).is_some() {
        let name = world.entity_name(tray_entity);
        let text = loc(
            world,
            "plant-component-already-seeded-popup",
            &[("name", LocArg::from(name))],
        );
        world.popup_cursor(&text, user, PopupType::Medium);
        return;
    }
    let Some(seed) = world.get::<Seed>(event.seed).cloned() else {
        return;
    };
    let Some(at) = world.coordinates(tray_entity) else {
        return;
    };
    let Ok(plant_entity) = world.spawn_attached(&seed.plant_proto_id, at) else {
        return;
    };
    apply_snapshot(world, seed.plant_data, plant_entity, false);
    let Some(data) = world.get::<PlantData>(plant_entity).cloned() else {
        return;
    };
    let name = loc(world, &data.name, &[]);
    let noun = loc(world, &data.noun, &[]);
    let text = loc(
        world,
        "plant-component-plant-success-popup",
        &[("seedName", name.into()), ("seedNoun", noun.into())],
    );
    world.popup_cursor(&text, user, PopupType::Small);
    // Бумажная этикетка пакета — в руку.
    if world.get::<crate::labels::PaperLabel>(event.seed).is_some() {
        crate::item_slots::try_eject_to_hands(
            world,
            event.seed,
            crate::labels::PAPER_LABEL_SLOT,
            Some(user),
        );
    }
    tray::planting_plant_in_tray(world, tray_entity, plant_entity, seed.health_override);
    world.queue_delete(event.seed);
    if let Some(impact) = data.plant_log_impact {
        let seed_name = loc(world, &data.name, &[]);
        let text = format!("{} planted {seed_name}", world.entity_name(user));
        add_admin_log(world, LogType::Botany, impact, &text, &[], &[]);
    }
}

fn on_composting(world: &mut World, tray_entity: Entity, event: &mut CompostingProduceAttempt) {
    if event.cancelled {
        return;
    }
    let (user, produce) = (event.user, event.produce);
    let tray_arg = LocArg::from(world.entity_arg(tray_entity));
    let item_arg = LocArg::from(world.entity_arg(produce));
    let mine = loc(
        world,
        "plant-produce-component-compost-popup",
        &[("owner", tray_arg.clone()), ("usingItem", item_arg.clone())],
    );
    world.popup_cursor(&mine, user, PopupType::Medium);
    let user_arg = LocArg::from(world.entity_arg(user));
    let others = loc(
        world,
        "plant-produce-component-compost-others-popup",
        &[
            ("user", user_arg),
            ("usingItem", item_arg),
            ("owner", tray_arg),
        ],
    );
    world.popup_entity_split("", &others, tray_entity, user, PopupType::Small);
    let Some(component) = world.get::<Produce>(produce).cloned() else {
        return;
    };
    let soil = world
        .get::<PlantTray>(tray_entity)
        .map(|t| t.soil_solution_name.clone())
        .unwrap_or_default();
    if let Some((produce_soln, produce_solution)) =
        containers::solution_named(world, produce, &component.target_solution)
        && let Some((soil_soln, soil_solution)) =
            containers::solution_named(world, tray_entity, &soil)
    {
        // Сколько влезет: плод всё равно пропадёт.
        let fill = produce_solution
            .volume
            .min(soil_solution.available_volume());
        let split = containers::split_solution(world, produce_soln, fill);
        containers::try_add_solution(world, soil_soln, &split);
        if let Some(plant_entity) = tray::get_plant(world, tray_entity) {
            plant::force_update(world, plant_entity);
        }
    }
    if let Some(core) = plant_component::<Plant>(
        world,
        component.plant_data,
        component.plant_proto_id.as_deref(),
    ) {
        tray::adjust_nutrient(
            world,
            tray_entity,
            core.potency / component.nutrient_divider,
        );
    }
    world.queue_delete(produce);
}

fn on_hoe(world: &mut World, tray_entity: Entity, event: &mut TrayHoeAttempt) {
    if event.cancelled {
        return;
    }
    let user = event.user;
    let Some(weeds) = world.get::<PlantTray>(tray_entity).map(|t| t.weed_level) else {
        return;
    };
    if weeds <= 0.0 {
        let text = loc(world, "plant-hoe-component-no-weeds-popup", &[]);
        world.popup_cursor(&text, user, PopupType::Small);
        return;
    }
    let name = LocArg::from(world.entity_arg(tray_entity));
    let mine = loc(
        world,
        "plant-hoe-component-already-seeded-popup",
        &[("name", name)],
    );
    world.popup_cursor(&mine, user, PopupType::Medium);
    let other = LocArg::from(world.entity_arg(user));
    let others = loc(
        world,
        "plant-hoe-component-remove-weeds-others-popup",
        &[("otherName", other)],
    );
    world.popup_entity_split("", &others, tray_entity, user, PopupType::Small);
    let amount = world
        .get::<BotanyHoe>(event.hoe)
        .map_or(5.0, |h| h.weed_amount);
    tray::adjust_weed(world, tray_entity, -amount);
}

fn on_shovel(world: &mut World, tray_entity: Entity, event: &mut TrayShovelAttempt) {
    if event.cancelled {
        return;
    }
    let user = event.user;
    let name = LocArg::from(world.entity_arg(tray_entity));
    let Some(plant_entity) = tray::get_plant(world, tray_entity) else {
        let text = loc(
            world,
            "plant-shovel-component-no-plant-popup",
            &[("name", name)],
        );
        world.popup_cursor(&text, user, PopupType::Small);
        return;
    };
    let mine = loc(
        world,
        "plant-shovel-component-remove-plant-popup",
        &[("name", name)],
    );
    world.popup_cursor(&mine, user, PopupType::Medium);
    let other = LocArg::from(world.entity_arg(user));
    let others = loc(
        world,
        "plant-shovel-component-remove-plant-others-popup",
        &[("name", other)],
    );
    world.popup_entity_split("", &others, tray_entity, user, PopupType::Small);
    plant::remove_plant(world, plant_entity);
}

fn on_extractor(world: &mut World, extractor: Entity, event: &mut InteractUsing) {
    if !crate::power::is_powered(world, extractor) {
        return;
    }
    let Some(produce) = world.get::<Produce>(event.used).cloned() else {
        return;
    };
    let Some(proto) = produce.plant_proto_id.clone() else {
        return;
    };
    let user = event.user;
    let snapshot = produce.plant_data;
    let item_arg = LocArg::from(world.entity_arg(event.used));
    if plant_component::<PlantTraitSeedless>(world, snapshot, Some(&proto)).is_some() {
        let text = loc(
            world,
            "seed-extractor-component-no-seeds",
            &[("name", item_arg)],
        );
        world.popup_cursor(&text, user, PopupType::SmallCaution);
        return;
    }
    let text = loc(
        world,
        "seed-extractor-component-interact-message",
        &[("name", item_arg)],
    );
    world.popup_cursor(&text, user, PopupType::Small);
    event.handled = true;
    let range = world
        .get::<SeedExtractor>(extractor)
        .map_or(base_seeds(), |s| s.base_seeds);
    let amount = crate::random::random(world).range(range.min, range.max + 1);
    let Some(at) = world.coordinates(extractor) else {
        return;
    };
    for _ in 0..amount {
        if let Some(data) = plant_component::<PlantData>(world, snapshot, Some(&proto)) {
            spawn_seed_packet(world, &data, &proto, snapshot, at, user, None);
        }
    }
    world.queue_delete(event.used);
}

/// Клик предметом по лотку: событие лотку, обработано.
fn raise_on_tray<E: 'static>(world: &mut World, event: &mut AfterInteract, mut attempt: E) {
    let Some(target) = event.target else {
        return;
    };
    world.raise(target, &mut attempt);
    event.handled = true;
}

fn tray_target(world: &World, event: &AfterInteract) -> bool {
    !event.handled
        && event.can_reach
        && event
            .target
            .is_some_and(|t| world.get::<PlantTray>(t).is_some())
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<Seed, Examined>(on_seed_examined);
    world.subscribe::<Produce, Examined>(on_produce_examined);
    world.subscribe::<Seed, ComponentShutdown>(|world, seed, _| {
        let snapshot = world.get::<Seed>(seed).and_then(|s| s.plant_data);
        delete_snapshot(world, snapshot);
    });
    world.subscribe::<Produce, ComponentShutdown>(|world, produce, _| {
        let snapshot = world.get::<Produce>(produce).and_then(|p| p.plant_data);
        delete_snapshot(world, snapshot);
    });
    world.subscribe::<Seed, AfterInteract>(|world, seed, event| {
        if !tray_target(world, event) {
            return;
        }
        let user = event.user;
        raise_on_tray(
            world,
            event,
            PlantingSeedAttempt {
                seed,
                user,
                cancelled: false,
            },
        );
    });
    world.subscribe::<Produce, AfterInteract>(|world, produce, event| {
        if !tray_target(world, event) {
            return;
        }
        let user = event.user;
        raise_on_tray(
            world,
            event,
            CompostingProduceAttempt {
                produce,
                user,
                cancelled: false,
            },
        );
    });
    world.subscribe::<BotanyHoe, AfterInteract>(|world, hoe, event| {
        if !tray_target(world, event) {
            return;
        }
        let user = event.user;
        raise_on_tray(
            world,
            event,
            TrayHoeAttempt {
                hoe,
                user,
                cancelled: false,
            },
        );
    });
    world.subscribe::<Shovel, AfterInteract>(|world, shovel, event| {
        if !tray_target(world, event) {
            return;
        }
        let user = event.user;
        raise_on_tray(
            world,
            event,
            TrayShovelAttempt {
                shovel,
                user,
                cancelled: false,
            },
        );
    });
    world.subscribe::<PlantTray, PlantingSeedAttempt>(on_planting);
    world.subscribe::<PlantTray, CompostingProduceAttempt>(on_composting);
    world.subscribe::<PlantTray, TrayHoeAttempt>(on_hoe);
    world.subscribe::<PlantTray, TrayShovelAttempt>(on_shovel);
    world.subscribe::<SeedExtractor, InteractUsing>(on_extractor);
}

pub(super) fn register(world: &mut World) {
    world.register_data_component::<Seed>();
    world.register_data_component::<Produce>();
    world.register_data_component::<BotanyHoe>();
    world.register_data_component::<Shovel>();
    world.register_data_component::<SeedExtractor>();
}
