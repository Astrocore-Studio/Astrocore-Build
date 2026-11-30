//! Эффекты узлов ксеноартефакта (XAE): компоненты узла-эффекта отвечают на срабатывание
//! узла (`XenoArtifactNodeActivatedEvent`). Перенесены: добавить артефакту компоненты
//! (свет, рация, хранилище, раствор, спавнеры по таблице, гравитация, радиация и др.), урон
//! вокруг, «стук» (открыть двери и замки), отключить твёрдость артефакта, зарядить батареи,
//! выпустить газ, лужа из выбранных реагентов, ЭМИ, пена, поджечь, мигание ламп,
//! телепорт артефакта, перемешать существ, мысленные сообщения, сдвиг температуры,
//! раскидать вещи и вскрыть пол, взорваться. Образец — `BaseXAESystem`, `XAE*System` и
//! `XAE*Component` (Shared и Server) SS14 @ 2f4a2aad.
//!
//! Как в SS14: добавленные компоненты при повторе снимаются и ставятся заново (если так
//! задано); раствор лужи у узла копится между срабатываниями (реагенты добавляются сверх
//! объёма), поэтому лужи растут; реагенты лужи и пены выбираются при появлении узла и
//! меняют его описание; газ делится поровну между клеткой и её соседями, соседи не
//! «будятся»; температура меняется не больше чем на шаг; вещи летят от артефакта, кроме
//! непроходимых для призраков; лампы мигают как от «Бу!» призрака; телепорт вынимает
//! артефакт из контейнера и отпускает тягу. Отличие: компонент, ещё не перенесённый в
//! Astrocore, при добавлении пропускается (ADR-0005, п. 7). Нет пока: превращения
//! (`XAEPolymorph`) и порталов (`XAEPortal`) — компоненты читаются, эффекта нет.

use astrocore_audio::SoundSpecifier;
use astrocore_data::DataNode;
use astrocore_ecs::{
    ComponentRegistry, EventWorldExt, LifecycleWorldExt, MapInit, MetaData, RegistryWorldExt,
};
use astrocore_loc::LocArg;
use astrocore_map::{
    ContainerWorldExt, EntityCoordinates, MapCoordinates, MapGrid, MapWorldExt, SpawnWorldExt,
    TileCoord, Transform, TransformWorldExt,
};
use astrocore_math::Vec2;
use astrocore_net::Actor;
use astrocore_physics::{Fixtures, PhysicsWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::atmos::gas::{GasMixture, T0C, gas_index};
use crate::damage::{DamageSpecifier, DamageableWorldExt};
use crate::destructible::MinMax;
use crate::examine::loc;
use crate::fixed_point::FixedPoint2;
use crate::popups::{PopupType, PopupWorldExt};
use crate::pulling::PullingWorldExt;
use crate::random::random;
use crate::singularity::entities_in_range_at;
use crate::solution::{ReagentId, Solution};
use crate::whitelist::EntityWhitelist;
use crate::xeno_artifact::{XenoArtifactNodeActivated, next};

fn yes() -> bool {
    true
}
fn three() -> f32 {
    3.0
}
fn one() -> f32 {
    1.0
}
fn four() -> f32 {
    4.0
}
fn fifteen() -> f32 {
    15.0
}
fn one_to_three() -> MinMax {
    MinMax { min: 1.0, max: 3.0 }
}
fn million() -> f32 {
    1_000_000.0
}
fn sixty() -> f64 {
    60.0
}
fn ten() -> f32 {
    10.0
}
fn hundred() -> f32 {
    100.0
}
fn foam_min() -> i32 {
    15
}
fn foam_max() -> i32 {
    20
}
fn two() -> f32 {
    2.0
}
fn two_to_five() -> MinMax {
    MinMax { min: 2.0, max: 5.0 }
}
fn flicker_chance() -> f32 {
    0.75
}
fn artifact_monkey() -> String {
    "ArtifactMonkey".into()
}
fn staff_sound() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Weapons/Guns/Gunshots/Magic/staff_animation.ogg")
}
fn portal_artifact() -> String {
    "PortalArtifact".into()
}
fn six() -> f32 {
    6.0
}
fn seven_and_half() -> f32 {
    7.5
}
fn fifth() -> f32 {
    0.2
}
fn zero_celsius() -> f32 {
    T0C
}
fn half() -> f32 {
    0.5
}
fn five() -> f32 {
    5.0
}

/// Добавить артефакту компоненты (`XAEApplyComponentsComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XaeApplyComponents {
    /// Записи `- type: …` (`ComponentRegistry`).
    #[serde(default)]
    pub components: Vec<DataNode>,
    #[serde(default)]
    pub apply_if_already_have: bool,
    #[serde(default)]
    pub refresh_on_reactivate: bool,
}

/// Урон вокруг (`XAEDamageInAreaComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XaeDamageInArea {
    #[serde(default = "three")]
    pub radius: f32,
    #[serde(default)]
    pub whitelist: Option<EntityWhitelist>,
    #[serde(default)]
    pub damage: DamageSpecifier,
    #[serde(default = "one")]
    pub damage_chance: f32,
    #[serde(default)]
    pub ignore_resistances: bool,
}

/// Открыть двери и замки вокруг (`XAEKnockComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XaeKnock {
    #[serde(default = "four")]
    pub knock_range: f32,
}

/// Артефакт перестаёт быть твёрдым (`XAERemoveCollisionComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct XaeRemoveCollision {}

/// Зарядить батареи вокруг (`XAEChargeBatteryComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XaeChargeBattery {
    #[serde(default = "fifteen")]
    pub radius: f32,
}

/// Выпустить газы (`XAECreateGasComponent`): газ → моли.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XaeCreateGas {
    #[serde(default)]
    pub gases: std::collections::BTreeMap<String, f32>,
}

/// Лужа из реагентов (`XAECreatePuddleComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XaeCreatePuddle {
    #[serde(default)]
    pub chemical_solution: Solution,
    #[serde(default)]
    pub possible_chemicals: Vec<String>,
    #[serde(default = "one_to_three")]
    pub chem_amount: MinMax,
    #[serde(default)]
    pub selected_chemicals: Option<Vec<String>>,
    #[serde(default)]
    pub replace_description: bool,
}

/// ЭМИ вокруг (`XAEEmpInAreaComponent`). Длительность — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XaeEmpInArea {
    #[serde(default = "four")]
    pub range: f32,
    #[serde(default = "million")]
    pub energy_consumption: f32,
    #[serde(default = "sixty")]
    pub disable_duration: f64,
}

/// Пена из выбранного реагента (`XAEFoamComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XaeFoam {
    #[serde(default)]
    pub reagents: Vec<String>,
    #[serde(default)]
    pub selected_reagent: Option<String>,
    #[serde(default = "ten")]
    pub duration: f32,
    #[serde(default = "hundred")]
    pub reagent_amount: f32,
    #[serde(default = "foam_min")]
    pub min_foam_amount: i32,
    #[serde(default = "foam_max")]
    pub max_foam_amount: i32,
    #[serde(default)]
    pub replace_description: bool,
}

/// Поджечь горючее вокруг (`XAEIgniteComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XaeIgnite {
    #[serde(default = "two")]
    pub range: f32,
    #[serde(default = "two_to_five")]
    pub fire_stack: MinMax,
}

/// Мигание ламп (`XAELightFlickerComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XaeLightFlicker {
    #[serde(default = "four")]
    pub radius: f32,
    #[serde(default = "flicker_chance")]
    pub flicker_chance: f32,
}

/// Превратить гуманоидов рядом (`XAEPolymorphComponent`). Эффекта пока нет.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XaePolymorph {
    #[serde(default = "artifact_monkey")]
    pub polymorph_prototype_name: String,
    #[serde(default = "two")]
    pub range: f32,
    #[serde(default = "staff_sound")]
    pub poly_sound: SoundSpecifier,
}

/// Портал к случайному существу (`XAEPortalComponent`). Эффекта пока нет.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XaePortal {
    #[serde(default = "portal_artifact")]
    pub portal_proto: String,
}

/// Артефакт прыгает в случайную сторону (`XAERandomTeleportInvokerComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XaeRandomTeleportInvoker {
    #[serde(default = "fifteen")]
    pub max_range: f32,
    #[serde(default = "six")]
    pub min_range: f32,
}

/// Перемешать существ вокруг (`XAEShuffleComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XaeShuffle {
    #[serde(default = "seven_and_half")]
    pub radius: f32,
}

/// Мысленные сообщения игрокам вокруг (`XAETelepathicComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct XaeTelepathic {
    #[serde(default)]
    pub messages: Vec<String>,
    #[serde(default, rename = "drastic")]
    pub drastic_messages: Option<Vec<String>>,
    #[serde(default = "fifth", rename = "drasticProb")]
    pub drastic_message_prob: f32,
    #[serde(default = "ten")]
    pub range: f32,
}

/// Сдвиг температуры воздуха (`XAETemperatureComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct XaeTemperature {
    #[serde(default = "zero_celsius", rename = "targetTemp")]
    pub target_temperature: f32,
    #[serde(default = "hundred", rename = "spawnTemp")]
    pub spawn_temperature: f32,
    #[serde(default = "yes", rename = "affectAdjacent")]
    pub affect_adjacent_tiles: bool,
}

/// Раскидать вещи и вскрыть пол (`XAEThrowThingsAroundComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XaeThrowThingsAround {
    #[serde(default = "two")]
    pub range: f32,
    #[serde(default = "half")]
    pub tile_pry_chance: f32,
    #[serde(default = "five")]
    pub throw_strength: f32,
}

/// Взорвать взрывчатку узла (`XAETriggerExplosivesComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct XaeTriggerExplosives {}

fn component<C: Component + Clone>(world: &World, node: Entity) -> Option<C> {
    world.get::<C>(node).cloned()
}

/// Подписка эффекта на срабатывание узла (`BaseXAESystem.OnActivated`).
fn on_activated<C: Component>(
    world: &mut World,
    handler: fn(&mut World, Entity, &XenoArtifactNodeActivated),
) {
    world.subscribe::<C, XenoArtifactNodeActivated>(move |world, node, event| {
        handler(world, node, event);
    });
}

/// Сущности вокруг узла (`GetEntitiesInRange(uid, …)`), без самого узла.
fn around(world: &World, node: Entity, range: f32) -> Vec<Entity> {
    world
        .map_coordinates(node)
        .map(|at| entities_in_range_at(world, at, range, Some(node)))
        .unwrap_or_default()
}

/// Сущности вокруг точки срабатывания (`GetEntitiesInRange(coordinates, …)`).
fn around_coordinates(world: &World, at: EntityCoordinates, range: f32) -> Vec<Entity> {
    world
        .to_map_coordinates(at)
        .map(|at| entities_in_range_at(world, at, range, None))
        .unwrap_or_default()
}

// Компоненты.

fn apply_components(world: &mut World, node: Entity, event: &XenoArtifactNodeActivated) {
    let Some(c) = component::<XaeApplyComponents>(world, node) else {
        return;
    };
    let artifact = event.artifact;
    for entry in &c.components {
        let Some(name) = entry.get("type").and_then(DataNode::as_str) else {
            continue;
        };
        let Some(info) = world.resource::<ComponentRegistry>().get(name).cloned() else {
            continue;
        };
        let has = world.entity(artifact).contains_id(info.id);
        if !c.apply_if_already_have && has {
            continue;
        }
        if has {
            if !c.refresh_on_reactivate {
                continue;
            }
            world.remove_comp_id(artifact, info.id);
        }
        match info.parse(entry) {
            Ok(parsed) => {
                parsed.component.insert_clone(world, artifact);
                world.notify_comp_added(artifact, info.id);
            }
            Err(error) => eprintln!("эффект артефакта: {name}: {error}"),
        }
    }
}

// Урон, стук, твёрдость, батареи.

fn damage_in_area(world: &mut World, node: Entity, _: &XenoArtifactNodeActivated) {
    let Some(c) = component::<XaeDamageInArea>(world, node) else {
        return;
    };
    for target in around(world, node, c.radius) {
        if c.whitelist
            .as_ref()
            .is_some_and(|w| !w.is_valid(world, target))
        {
            continue;
        }
        if !random(world).prob(c.damage_chance) {
            continue;
        }
        world.change_damage(target, &c.damage, c.ignore_resistances, true, None);
    }
}

/// Открыть двери и замки вокруг (`SharedMagicSystem.Knock`).
pub fn knock(world: &mut World, performer: Entity, range: f32) {
    let Some(at) = world.map_coordinates(performer) else {
        return;
    };
    for target in entities_in_range_at(world, at, range, None) {
        if !crate::examine::entities_in_range_unoccluded(world, performer, target, 0.0) {
            continue;
        }
        if world
            .get::<crate::doors::DoorBolt>(target)
            .is_some_and(|b| b.bolts_down)
        {
            crate::doors::set_bolts_down(world, target, false);
        }
        if world
            .get::<crate::doors::Door>(target)
            .is_some_and(|d| d.state != crate::doors::DoorState::Open)
        {
            crate::doors::start_opening(world, target);
        }
        if world
            .get::<crate::lock::Lock>(target)
            .is_some_and(|l| l.locked && l.break_on_access_breaker)
        {
            crate::lock::unlock(world, target, Some(performer));
        }
    }
}

fn on_knock(world: &mut World, node: Entity, event: &XenoArtifactNodeActivated) {
    if let Some(c) = component::<XaeKnock>(world, node) {
        knock(world, event.artifact, c.knock_range);
    }
}

fn remove_collision(world: &mut World, _: Entity, event: &XenoArtifactNodeActivated) {
    let artifact = event.artifact;
    let Some(mut fixtures) = world.get_mut::<Fixtures>(artifact) else {
        return;
    };
    for fixture in fixtures.fixtures.values_mut() {
        fixture.hard = false;
    }
    world.refresh_fixtures(artifact);
}

fn charge_battery(world: &mut World, node: Entity, event: &XenoArtifactNodeActivated) {
    let Some(c) = component::<XaeChargeBattery>(world, node) else {
        return;
    };
    for target in around_coordinates(world, event.coordinates, c.radius) {
        if let Some(max) = world
            .get::<crate::power::Battery>(target)
            .map(|b| b.max_charge)
        {
            crate::battery::set_charge(world, target, max);
        }
    }
}

// Газ, лужа, пена, огонь.

fn create_gas(world: &mut World, node: Entity, event: &XenoArtifactNodeActivated) {
    let Some(c) = component::<XaeCreateGas>(world, node) else {
        return;
    };
    let Some(tile) = world
        .to_map_coordinates(event.coordinates)
        .and_then(|at| world.tile_at(at))
    else {
        return;
    };
    let (grid, center) = (tile.grid, tile.coord);
    let mut cells = Vec::new();
    if crate::atmos::tile_mixture(world, grid, center).is_some() {
        cells.push((center, true));
    }
    cells.extend(
        crate::atmos::adjacent_tiles(world, grid, center)
            .into_iter()
            .map(|cell| (cell, false)),
    );
    for (gas, moles) in &c.gases {
        let Some(index) = gas_index(gas) else {
            continue;
        };
        let per_mixture = moles / cells.len() as f32;
        for (cell, excite) in &cells {
            crate::atmos::modify_tile_mixture(world, grid, *cell, *excite, |air| {
                air.adjust_moles(index, per_mixture);
            });
        }
    }
}

fn set_description(world: &mut World, entity: Entity, text: String) {
    if let Some(mut meta) = world.get_mut::<MetaData>(entity) {
        meta.description = Some(text);
    }
}

fn reagent_name(world: &mut World, reagent: &str) -> String {
    let key = crate::solution::reagents(world)
        .get(reagent)
        .map(|r| r.name.clone())
        .unwrap_or_else(|| reagent.to_owned());
    loc(world, &key, &[])
}

fn puddle_init(world: &mut World, node: Entity) {
    let Some(c) = component::<XaeCreatePuddle>(world, node) else {
        return;
    };
    if c.possible_chemicals.is_empty() {
        return;
    }
    let selected = match c.selected_chemicals.clone() {
        Some(selected) => selected,
        None => {
            let amount = next(c.chem_amount, world);
            let mut list = Vec::new();
            for _ in 0..amount {
                let i = random(world).range(0, c.possible_chemicals.len() as i32) as usize;
                list.push(c.possible_chemicals[i].clone());
            }
            if let Some(mut c) = world.get_mut::<XaeCreatePuddle>(node) {
                c.selected_chemicals = Some(list.clone());
            }
            list
        }
    };
    if c.replace_description {
        let mut names: Vec<String> = Vec::new();
        for reagent in &selected {
            let name = reagent_name(world, reagent);
            if !names.contains(&name) {
                names.push(name);
            }
        }
        let text = loc(
            world,
            "xenoarch-effect-puddle",
            &[("reagent", LocArg::from(names.join(", ")))],
        );
        set_description(world, node, text);
    }
}

fn create_puddle(world: &mut World, node: Entity, _: &XenoArtifactNodeActivated) {
    let solution = {
        let Some(mut c) = world.get_mut::<XaeCreatePuddle>(node) else {
            return;
        };
        let Some(selected) = c.selected_chemicals.clone() else {
            return;
        };
        if selected.is_empty() {
            return;
        }
        let per_chem =
            FixedPoint2::from_cents(c.chemical_solution.max_volume.0 / selected.len() as i32);
        for reagent in selected {
            c.chemical_solution
                .add_reagent(ReagentId::new(reagent), per_chem);
        }
        c.chemical_solution.clone()
    };
    crate::puddle::try_spill_at_entity(world, node, &solution, true);
}

fn emp_in_area(world: &mut World, node: Entity, event: &XenoArtifactNodeActivated) {
    let Some(c) = component::<XaeEmpInArea>(world, node) else {
        return;
    };
    let Some(at) = world.to_map_coordinates(event.coordinates) else {
        return;
    };
    crate::emp::emp_pulse(
        world,
        at,
        c.range,
        c.energy_consumption,
        std::time::Duration::from_secs_f64(c.disable_duration),
        None,
    );
}

fn foam_init(world: &mut World, node: Entity) {
    let Some(c) = component::<XaeFoam>(world, node) else {
        return;
    };
    if c.selected_reagent.is_some() || c.reagents.is_empty() {
        return;
    }
    let i = random(world).range(0, c.reagents.len() as i32) as usize;
    let reagent = c.reagents[i].clone();
    if let Some(mut c) = world.get_mut::<XaeFoam>(node) {
        c.selected_reagent = Some(reagent.clone());
    }
    if c.replace_description {
        let name = reagent_name(world, &reagent);
        let text = loc(
            world,
            "xenoarch-effect-foam",
            &[("reagent", LocArg::from(name))],
        );
        set_description(world, node, text);
    }
}

/// Сущность пены (`ChemicalReactionSystem.FoamReaction`).
const FOAM: &str = "Foam";

fn foam(world: &mut World, node: Entity, event: &XenoArtifactNodeActivated) {
    let Some(c) = component::<XaeFoam>(world, node) else {
        return;
    };
    let Some(reagent) = c.selected_reagent.clone() else {
        return;
    };
    let t = random(world).next_f32_range(0.0, 1.0);
    let range = (c.min_foam_amount as f32 + (c.max_foam_amount - c.min_foam_amount) as f32 * t)
        .round() as i32;
    let mut solution = Solution::default();
    solution.add_reagent(
        ReagentId::new(reagent),
        FixedPoint2::from_f32(c.reagent_amount),
    );
    let Ok(foam) = world.spawn_attached(FOAM, event.coordinates) else {
        return;
    };
    crate::smoke::start_smoke(world, foam, &mut solution, c.duration, range * 4);
}

fn ignite(world: &mut World, node: Entity, _: &XenoArtifactNodeActivated) {
    let Some(c) = component::<XaeIgnite>(world, node) else {
        return;
    };
    for target in around(world, node, c.range) {
        if world.get::<crate::flammable::Flammable>(target).is_none() {
            continue;
        }
        let stacks = next(c.fire_stack, world) as f32;
        if let Some(mut f) = world.get_mut::<crate::flammable::Flammable>(target) {
            f.fire_stacks += stacks;
        }
        crate::flammable::ignite(world, target);
    }
}

fn light_flicker(world: &mut World, node: Entity, _: &XenoArtifactNodeActivated) {
    let Some(c) = component::<XaeLightFlicker>(world, node) else {
        return;
    };
    for light in around(world, node, c.radius) {
        if world.get::<crate::lights::PoweredLight>(light).is_none() {
            continue;
        }
        if !random(world).prob(c.flicker_chance) {
            continue;
        }
        let mut boo = crate::ghost::GhostBoo {
            allowed: crate::ghost::GhostBooIntensity::Normal,
            response: crate::ghost::GhostBooIntensity::None,
            handled: false,
        };
        world.raise(light, &mut boo);
    }
}

// Перемещения.

/// Перенести на грид или карту под сущностью (`AttachToGridOrMap`): из контейнера —
/// вынуть.
fn attach_to_grid_or_map(world: &mut World, entity: Entity) {
    if world.containing_container(entity).is_some() {
        let _ = world.remove_from_container(entity, None);
        return;
    }
    if let Some(at) = world
        .map_coordinates(entity)
        .and_then(|at| world.snap_to_grid_or_map(at))
    {
        let _ = world.set_coordinates(entity, at, None);
    }
}

fn random_teleport(world: &mut World, node: Entity, event: &XenoArtifactNodeActivated) {
    let Some(c) = component::<XaeRandomTeleportInvoker>(world, node) else {
        return;
    };
    let artifact = event.artifact;
    if let Some(at) = world.map_coordinates(artifact) {
        let text = loc(world, "blink-artifact-popup", &[]);
        world.popup_coordinates(&text, at, PopupType::Medium);
    }
    let (x, y) = random(world).next_vector2(c.min_range, c.max_range);
    attach_to_grid_or_map(world, artifact);
    world.try_stop_pull(artifact, None);
    if let Some(mut at) = world.coordinates(artifact) {
        at.position += Vec2::new(x, y);
        let _ = world.set_coordinates(artifact, at, None);
    }
}

/// Поменять местами (`SwapPositions`): родителя и положение.
fn swap_positions(world: &mut World, a: Entity, b: Entity) {
    let (Some(at_a), Some(at_b)) = (world.coordinates(a), world.coordinates(b)) else {
        return;
    };
    let _ = world.set_coordinates(a, at_b, None);
    let _ = world.set_coordinates(b, at_a, None);
}

fn shuffle(world: &mut World, node: Entity, _: &XenoArtifactNodeActivated) {
    let Some(c) = component::<XaeShuffle>(world, node) else {
        return;
    };
    let mut mobs: Vec<Entity> = around(world, node, c.radius)
        .into_iter()
        .filter(|e| world.get::<crate::mobs::MobStateComponent>(*e).is_some())
        .collect();
    crate::random::shuffle(world, &mut mobs);
    while mobs.len() > 1 {
        let i = random(world).range(0, mobs.len() as i32) as usize;
        let first = mobs.swap_remove(i);
        let j = random(world).range(0, mobs.len() as i32) as usize;
        let second = mobs.swap_remove(j);
        swap_positions(world, first, second);
    }
}

fn telepathic(world: &mut World, node: Entity, _: &XenoArtifactNodeActivated) {
    let Some(c) = component::<XaeTelepathic>(world, node) else {
        return;
    };
    for victim in around(world, node, c.range) {
        if world.get::<Actor>(victim).is_none() {
            continue;
        }
        let drastic = random(world).next_f32() <= c.drastic_message_prob;
        let list = match (&c.drastic_messages, drastic) {
            (Some(list), true) => list,
            _ => &c.messages,
        };
        if list.is_empty() {
            continue;
        }
        let i = random(world).range(0, list.len() as i32) as usize;
        let text = loc(world, &list[i], &[]);
        world.popup_entity_for(&text, victim, victim, PopupType::Small);
    }
}

// Температура и разброс.

/// Клетка под сущностью (`GetGridOrMapTilePosition`).
fn tile_of(world: &World, entity: Entity) -> Option<(Entity, TileCoord)> {
    let transform = world.get::<Transform>(entity)?;
    let grid = transform.grid()?;
    let level = transform.level();
    let position = world.world_transform(entity)?.position;
    let local = world.world_transform(grid)?.to_local(position);
    Some((grid, TileCoord::containing(local, level)))
}

fn shift_temperature(c: &XaeTemperature, air: &mut GasMixture) {
    let difference = c.target_temperature - air.temperature();
    let step = difference.abs().min(c.spawn_temperature);
    let current = air.temperature();
    air.set_temperature(if difference > 0.0 {
        current + step
    } else {
        current - step
    });
}

fn temperature(world: &mut World, node: Entity, _: &XenoArtifactNodeActivated) {
    let Some(c) = component::<XaeTemperature>(world, node) else {
        return;
    };
    if crate::barotrauma::with_containing_mixture(world, node, true, |air| {
        shift_temperature(&c, air)
    })
    .is_none()
    {
        return;
    }
    if !c.affect_adjacent_tiles {
        return;
    }
    let Some((grid, cell)) = tile_of(world, node) else {
        return;
    };
    for adjacent in crate::atmos::adjacent_tiles(world, grid, cell) {
        crate::atmos::modify_tile_mixture(world, grid, adjacent, false, |air| {
            shift_temperature(&c, air)
        });
    }
}

/// Клетки грида, чей квадрат задевает круг (`GetTilesIntersecting(Circle, ignoreEmpty)`).
fn tiles_in_circle(
    world: &World,
    grid: Entity,
    center: MapCoordinates,
    radius: f32,
) -> Vec<TileCoord> {
    let (Some(placement), Some(map_grid)) =
        (world.world_transform(grid), world.get::<MapGrid>(grid))
    else {
        return Vec::new();
    };
    let local = placement.to_local(center.position);
    let level = center.z - placement.level;
    let (low, high) = (
        (local - Vec2::splat(radius)).floor(),
        (local + Vec2::splat(radius)).ceil(),
    );
    let mut cells = Vec::new();
    for x in low.x as i32..high.x as i32 {
        for y in low.y as i32..high.y as i32 {
            let nearest = Vec2::new(
                local.x.clamp(x as f32, x as f32 + 1.0),
                local.y.clamp(y as f32, y as f32 + 1.0),
            );
            let cell = TileCoord::new(x, y, level);
            if (nearest - local).length() <= radius && !map_grid.tile(cell).is_empty() {
                cells.push(cell);
            }
        }
    }
    cells
}

fn throw_things_around(world: &mut World, node: Entity, _: &XenoArtifactNodeActivated) {
    let Some(c) = component::<XaeThrowThingsAround>(world, node) else {
        return;
    };
    let Some(at) = world.map_coordinates(node) else {
        return;
    };
    if let Some(grid) = world.get::<Transform>(node).and_then(Transform::grid) {
        for cell in tiles_in_circle(world, grid, at, c.range) {
            if random(world).prob(c.tile_pry_chance) {
                crate::floor_tile::pry_tile(world, grid, cell);
            }
        }
    }
    let ghost = crate::content::groups::GHOST;
    for target in around(world, node, c.range) {
        let mask = world
            .get::<Fixtures>(target)
            .map_or(0, |f| f.fixtures.values().fold(0, |m, f| m | f.mask.0));
        if world.get::<astrocore_physics::Physics>(target).is_some() && mask & ghost != 0 {
            continue;
        }
        let Some(position) = world.map_coordinates(target).map(|p| p.position) else {
            continue;
        };
        let direction = (position - at.position) * 2.0;
        crate::throwing::try_throw_with(
            world,
            target,
            direction,
            c.throw_strength,
            Some(node),
            0.0,
            false,
        );
    }
}

fn trigger_explosives(world: &mut World, node: Entity, _: &XenoArtifactNodeActivated) {
    if world.get::<crate::explosion::Explosive>(node).is_some() {
        crate::explosion::trigger_explosive(world, node, None);
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component_as::<XaeApplyComponents>("XAEApplyComponents");
    world.register_data_component_as::<XaeDamageInArea>("XAEDamageInArea");
    world.register_data_component_as::<XaeKnock>("XAEKnock");
    world.register_data_component_as::<XaeRemoveCollision>("XAERemoveCollision");
    world.register_data_component_as::<XaeChargeBattery>("XAEChargeBattery");
    world.register_data_component_as::<XaeCreateGas>("XAECreateGas");
    world.register_data_component_as::<XaeCreatePuddle>("XAECreatePuddle");
    world.register_data_component_as::<XaeEmpInArea>("XAEEmpInArea");
    world.register_data_component_as::<XaeFoam>("XAEFoam");
    world.register_data_component_as::<XaeIgnite>("XAEIgnite");
    world.register_data_component_as::<XaeLightFlicker>("XAELightFlicker");
    world.register_data_component_as::<XaePolymorph>("XAEPolymorph");
    world.register_data_component_as::<XaePortal>("XAEPortal");
    world.register_data_component_as::<XaeRandomTeleportInvoker>("XAERandomTeleportInvoker");
    world.register_data_component_as::<XaeShuffle>("XAEShuffle");
    world.register_data_component_as::<XaeTelepathic>("XAETelepathic");
    world.register_data_component_as::<XaeTemperature>("XAETemperature");
    world.register_data_component_as::<XaeThrowThingsAround>("XAEThrowThingsAround");
    world.register_data_component_as::<XaeTriggerExplosives>("XAETriggerExplosives");
    if !side.is_server() {
        return;
    }
    on_activated::<XaeApplyComponents>(world, apply_components);
    on_activated::<XaeDamageInArea>(world, damage_in_area);
    on_activated::<XaeKnock>(world, on_knock);
    on_activated::<XaeRemoveCollision>(world, remove_collision);
    on_activated::<XaeChargeBattery>(world, charge_battery);
    on_activated::<XaeCreateGas>(world, create_gas);
    world.subscribe::<XaeCreatePuddle, MapInit>(|world, node, _| puddle_init(world, node));
    on_activated::<XaeCreatePuddle>(world, create_puddle);
    on_activated::<XaeEmpInArea>(world, emp_in_area);
    world.subscribe::<XaeFoam, MapInit>(|world, node, _| foam_init(world, node));
    on_activated::<XaeFoam>(world, foam);
    on_activated::<XaeIgnite>(world, ignite);
    on_activated::<XaeLightFlicker>(world, light_flicker);
    on_activated::<XaeRandomTeleportInvoker>(world, random_teleport);
    on_activated::<XaeShuffle>(world, shuffle);
    on_activated::<XaeTelepathic>(world, telepathic);
    on_activated::<XaeTemperature>(world, temperature);
    on_activated::<XaeThrowThingsAround>(world, throw_things_around);
    on_activated::<XaeTriggerExplosives>(world, trigger_explosives);
}

#[cfg(test)]
mod tests;
