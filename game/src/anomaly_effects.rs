//! Эффекты аномалий (первая часть): взрыв при сверхкритичности; перетасовка частиц при
//! импульсе или попадании; нагрев или охлаждение воздуха своей клетки и поджог её выше
//! порога силы; лужи из своего раствора при импульсе (брызгами) и весь раствор при
//! сверхкритичности; поджог горючего вокруг; выброс газа в свою и случайные соседние
//! клетки; порождение сущностей и плиток в кольце вокруг (по импульсу, сверхкритичности,
//! завершению, смене устойчивости или силы); впрыск своего раствора всем, кому можно
//! вводить, с искрой-эффектом. Образец — `ExplosionAnomalySystem`,
//! `ShuffleParticlesAnomalySystem`, `TempAffectingAnomalySystem`,
//! `PuddleCreateAnomalySystem`, `PyroclasticAnomalySystem`, `GasProducerAnomalySystem`,
//! `EntityAnomalySystem`, `TileAnomalySystem`, `InjectionAnomalySystem` и их компоненты
//! SS14 @ 2f4a2aad.
//!
//! Отличие: «рядом» — центр сущности в радиусе (в SS14 — границы задевают радиус).

use astrocore_ecs::{EventWorldExt, GameTime, GameWorldExt, RegistryWorldExt, Update};
use astrocore_map::{EntityCoordinates, SpawnWorldExt, TileCoord, Transform, TransformWorldExt};
use astrocore_math::Vec2;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::anomaly::{
    Anomaly, AnomalyAffectedByParticle, AnomalyPulse, AnomalySeverityChanged, AnomalyShutdown,
    AnomalySpawnSettings, AnomalyStabilityChanged, AnomalySupercriticalEvent, shuffle_particles,
    spawning_points,
};
use crate::fixed_point::FixedPoint2;
use crate::solution_container as containers;

fn hundred() -> f32 {
    100.0
}
fn ten() -> f32 {
    10.0
}
fn half() -> f32 {
    0.5
}
fn hotspot_threshold() -> f32 {
    0.6
}
fn fifty() -> f32 {
    50.0
}
fn thousand() -> f32 {
    1000.0
}
fn default_solution() -> String {
    "default".into()
}
fn five() -> f32 {
    5.0
}
fn moles() -> f32 {
    150.0
}
fn one() -> f32 {
    1.0
}
fn three() -> f32 {
    3.0
}
fn one_tile() -> i32 {
    1
}
fn fifteen() -> f32 {
    15.0
}
fn sparkle() -> String {
    "PuddleSparkle".into()
}

/// Взрыв при сверхкритичности (`ExplosionAnomalyComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExplosionAnomaly {
    #[serde(rename = "supercriticalExplosion")]
    pub explosion_prototype: String,
    #[serde(default = "hundred", rename = "explosionTotalIntensity")]
    pub total_intensity: f32,
    #[serde(default = "ten", rename = "explosionDropoff")]
    pub dropoff: f32,
    #[serde(default = "ten", rename = "explosionMaxTileIntensity")]
    pub max_tile_intensity: f32,
}

/// Перетасовка частиц (`ShuffleParticlesAnomalyComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShuffleParticlesAnomaly {
    #[serde(default)]
    pub shuffle_on_pulse: bool,
    #[serde(default)]
    pub shuffle_on_particle_hit: bool,
    #[serde(default = "half")]
    pub prob: f32,
}

/// Температура вокруг (`TempAffectingAnomalyComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TempAffectingAnomaly {
    #[serde(default)]
    pub temp_change_per_second: f32,
    #[serde(default = "hotspot_threshold", rename = "anomalyHotSpotThreshold")]
    pub anomaly_hot_spot_threshold: f32,
    #[serde(default)]
    pub hotspot_expose_temperature: f32,
    #[serde(default = "fifty")]
    pub hotspot_expose_volume: f32,
}

/// Лужи (`PuddleCreateAnomalyComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PuddleCreateAnomaly {
    #[serde(default = "hundred")]
    pub max_puddle_size: f32,
    #[serde(default = "thousand")]
    pub super_critical_puddle_size: f32,
    #[serde(default = "default_solution")]
    pub solution: String,
}

/// Поджог вокруг (`PyroclasticAnomalyComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PyroclasticAnomaly {
    #[serde(default = "five")]
    pub maximum_ignition_radius: f32,
}

/// Выброс газа (`GasProducerAnomalyComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GasProducerAnomaly {
    #[serde(default)]
    pub release_on_max_severity: bool,
    #[serde(default)]
    pub release_passively: bool,
    /// Номер газа или имя прототипа.
    pub released_gas: String,
    #[serde(default = "moles", rename = "criticalMoleAmount")]
    pub super_critical_mole_amount: f32,
    #[serde(default = "one")]
    pub passive_mole_amount: f32,
    #[serde(default = "three")]
    pub spawn_radius: f32,
    #[serde(default = "one_tile")]
    pub tile_count: i32,
    #[serde(default)]
    pub temp_change: f32,
}

/// Порождение сущностей: список и правила (`EntitySpawnSettingsEntry`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntitySpawnSettingsEntry {
    #[serde(default)]
    pub spawns: Vec<String>,
    #[serde(default)]
    pub settings: AnomalySpawnSettings,
}

/// Порождение сущностей (`EntitySpawnAnomalyComponent`).
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct EntitySpawnAnomaly {
    #[serde(default)]
    pub entries: Vec<EntitySpawnSettingsEntry>,
}

/// Порождение плиток: пол и правила (`TileSpawnSettingsEntry`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TileSpawnSettingsEntry {
    #[serde(default)]
    pub floor: String,
    #[serde(default)]
    pub settings: AnomalySpawnSettings,
}

/// Порождение плиток (`TileSpawnAnomalyComponent`).
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct TileSpawnAnomaly {
    #[serde(default)]
    pub entries: Vec<TileSpawnSettingsEntry>,
}

/// Впрыск раствора (`InjectionAnomalyComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InjectionAnomaly {
    #[serde(default = "fifteen")]
    pub max_solution_injection: f32,
    #[serde(default = "fifty")]
    pub super_critical_solution_injection: f32,
    #[serde(default = "three")]
    pub inject_radius: f32,
    #[serde(default = "fifteen")]
    pub super_critical_inject_radius: f32,
    #[serde(default = "sparkle")]
    pub visual_effect_prototype: String,
    #[serde(default = "default_solution")]
    pub solution: String,
}

/// Сущности с компонентом `C`, чей центр в радиусе от точки.
pub(crate) fn in_range<C: Component>(
    world: &mut World,
    center: Entity,
    radius: f32,
) -> Vec<Entity> {
    let Some(at) = world.map_coordinates(center) else {
        return Vec::new();
    };
    let candidates: Vec<Entity> = world
        .query_filtered::<Entity, bevy_ecs::query::With<C>>()
        .iter(world)
        .collect();
    candidates
        .into_iter()
        .filter(|e| {
            world
                .map_coordinates(*e)
                .is_some_and(|p| p.map == at.map && (p.position - at.position).length() <= radius)
        })
        .collect()
}

fn cell_of(world: &World, entity: Entity) -> Option<(Entity, TileCoord)> {
    let transform = world.get::<Transform>(entity)?;
    let grid = transform.grid()?;
    Some((
        grid,
        TileCoord::containing(transform.local_position(), transform.level()),
    ))
}

// Взрыв, частицы.

fn on_explosion_supercritical(
    world: &mut World,
    entity: Entity,
    _: &mut AnomalySupercriticalEvent,
) {
    let Some(component) = world.get::<ExplosionAnomaly>(entity).cloned() else {
        return;
    };
    let Some(at) = world.map_coordinates(entity) else {
        return;
    };
    crate::explosion::queue_explosion(
        world,
        at,
        &component.explosion_prototype,
        component.total_intensity,
        component.dropoff,
        component.max_tile_intensity,
        Some(entity),
        1.0,
        i32::MAX,
        true,
    );
}

fn maybe_shuffle(world: &mut World, entity: Entity, on_pulse: bool) {
    let Some(component) = world.get::<ShuffleParticlesAnomaly>(entity).cloned() else {
        return;
    };
    let enabled = if on_pulse {
        component.shuffle_on_pulse
    } else {
        component.shuffle_on_particle_hit
    };
    if world.get::<Anomaly>(entity).is_some()
        && enabled
        && crate::random::random(world).prob(component.prob)
    {
        shuffle_particles(world, entity);
    }
}

// Температура.

fn update_temperature(world: &mut World) {
    let dt = world.resource::<GameTime>().tick_period().as_secs_f32();
    let list: Vec<(Entity, TempAffectingAnomaly, f32)> = world
        .query::<(Entity, &TempAffectingAnomaly, &Anomaly)>()
        .iter(world)
        .map(|(e, t, a)| (e, t.clone(), a.severity))
        .collect();
    for (entity, component, severity) in list {
        let Some((grid, cell)) = cell_of(world, entity) else {
            continue;
        };
        let change = component.temp_change_per_second * severity * dt;
        crate::atmos::modify_tile_mixture(world, grid, cell, true, |mixture| {
            mixture.set_temperature(mixture.temperature() + change)
        });
        if severity > component.anomaly_hot_spot_threshold {
            crate::atmos::hotspot_expose_at(
                world,
                grid,
                cell,
                component.hotspot_expose_temperature,
                component.hotspot_expose_volume,
                true,
            );
        }
    }
}

// Лужи и впрыск.

fn on_puddle_pulse(world: &mut World, entity: Entity, event: &mut AnomalyPulse) {
    let Some(component) = world.get::<PuddleCreateAnomaly>(entity).cloned() else {
        return;
    };
    let Some(solution) = containers::try_get_solution(world, entity, &component.solution) else {
        return;
    };
    let amount =
        FixedPoint2::from_f32(component.max_puddle_size * event.severity * event.power_modifier);
    let mut puddle = containers::split_solution(world, solution, amount);
    let Some(at) = world.map_coordinates(entity) else {
        return;
    };
    crate::puddle::try_splash_spill_at(world, entity, at, &mut puddle, true, None);
}

fn on_puddle_supercritical(world: &mut World, entity: Entity, _: &mut AnomalySupercriticalEvent) {
    let Some(component) = world.get::<PuddleCreateAnomaly>(entity).cloned() else {
        return;
    };
    let Some(solution) = containers::try_get_solution(world, entity, &component.solution)
        .and_then(|s| containers::solution(world, s).cloned())
    else {
        return;
    };
    let Some(at) = world.map_coordinates(entity) else {
        return;
    };
    crate::puddle::try_spill_at(world, at, &solution, true);
}

/// Впрыск раствора всем вокруг (`PulseScalableEffect`).
fn inject_nearby(world: &mut World, entity: Entity, radius: f32, max_inject: f32) {
    let Some(component) = world.get::<InjectionAnomaly>(entity).cloned() else {
        return;
    };
    let Some(own) = containers::try_get_solution(world, entity, &component.solution) else {
        return;
    };
    for target in in_range::<containers::InjectableSolution>(world, entity, radius) {
        let Some(injectable) = containers::injectable_solution(world, target) else {
            continue;
        };
        let Some(mut source) = containers::solution(world, own).cloned() else {
            return;
        };
        containers::try_transfer_solution(
            world,
            injectable,
            &mut source,
            FixedPoint2::from_f32(max_inject),
        );
        if let Some(mut c) = world.get_mut::<containers::SolutionComponent>(own) {
            c.solution = source;
        }
        if let Some(at) = world.coordinates(target) {
            let _ = world.spawn_attached(&component.visual_effect_prototype, at);
        }
    }
}

// Поджог.

/// Поджечь горючее вокруг (`IgniteNearby`).
pub fn ignite_nearby(world: &mut World, entity: Entity, severity: f32, radius: f32) {
    for target in in_range::<crate::flammable::Flammable>(world, entity, radius) {
        let stacks = 1 + (severity / 0.15) as i32;
        crate::flammable::adjust_fire_stacks(world, target, stacks as f32, false);
        crate::flammable::ignite(world, target);
    }
}

// Газ.

fn gas_of(name: &str) -> Option<usize> {
    name.trim()
        .parse::<usize>()
        .ok()
        .filter(|i| *i < crate::atmos::gas::GAS_COUNT)
        .or_else(|| crate::atmos::gas::gas_index(name))
}

/// Выпустить газ (`ReleaseGas`): своя клетка и `count` случайных в квадрате радиуса.
pub fn release_gas(
    world: &mut World,
    entity: Entity,
    gas: usize,
    moles: f32,
    radius: f32,
    count: i32,
    temp: f32,
) {
    let Some(transform) = world.get::<Transform>(entity) else {
        return;
    };
    let Some(grid) = transform.grid() else {
        return;
    };
    let local = transform.local_position();
    let level = transform.level();
    let Some(map_grid) = world.get::<astrocore_map::MapGrid>(grid) else {
        return;
    };
    let mut tiles: Vec<TileCoord> = Vec::new();
    let min = local - Vec2::splat(radius);
    let max = local + Vec2::splat(radius);
    for x in min.x.floor() as i32..max.x.ceil().max(min.x.floor() + 1.0) as i32 {
        for y in min.y.floor() as i32..max.y.ceil().max(min.y.floor() + 1.0) as i32 {
            let cell = TileCoord::new(x, y, level);
            if !map_grid.tile(cell).is_empty() {
                tiles.push(cell);
            }
        }
    }
    if tiles.is_empty() {
        return;
    }
    let adjust = |mixture: &mut crate::atmos::GasMixture| {
        mixture.adjust_moles(gas, moles);
        mixture.set_temperature(mixture.temperature() + temp);
    };
    let own = TileCoord::containing(local, level);
    crate::atmos::modify_tile_mixture(world, grid, own, true, adjust);
    if count == 0 {
        return;
    }
    crate::random::shuffle(world, &mut tiles);
    let mut counter = 0;
    for cell in tiles {
        counter += 1;
        if crate::atmos::modify_tile_mixture(world, grid, cell, true, adjust).is_none() {
            continue;
        }
        if counter >= count {
            return;
        }
    }
}

fn update_gas(world: &mut World) {
    let dt = world.resource::<GameTime>().tick_period().as_secs_f32();
    let list: Vec<(Entity, GasProducerAnomaly)> = world
        .query::<(Entity, &GasProducerAnomaly)>()
        .iter(world)
        .filter(|(_, g)| g.release_passively)
        .map(|(e, g)| (e, g.clone()))
        .collect();
    for (entity, component) in list {
        if let Some(gas) = gas_of(&component.released_gas) {
            release_gas(
                world,
                entity,
                gas,
                component.passive_mole_amount * dt,
                component.spawn_radius,
                component.tile_count,
                component.temp_change,
            );
        }
    }
}

// Порождения.

#[derive(Clone, Copy, PartialEq, Eq)]
enum Trigger {
    Pulse,
    Supercritical,
    Shutdown,
    Stability,
    Severity,
}

fn triggered(settings: &AnomalySpawnSettings, trigger: Trigger) -> bool {
    match trigger {
        Trigger::Pulse => settings.spawn_on_pulse,
        Trigger::Supercritical => settings.spawn_on_super_critical,
        Trigger::Shutdown => settings.spawn_on_shutdown,
        Trigger::Stability => settings.spawn_on_stability_changed,
        Trigger::Severity => settings.spawn_on_severity_changed,
    }
}

/// Сущности по правилам (`EntityAnomalySystem`).
fn spawn_entities(
    world: &mut World,
    entity: Entity,
    trigger: Trigger,
    stability: f32,
    severity: f32,
    power: f32,
) {
    let Some(component) = world.get::<EntitySpawnAnomaly>(entity).cloned() else {
        return;
    };
    for entry in &component.entries {
        if !triggered(&entry.settings, trigger) || entry.spawns.is_empty() {
            continue;
        }
        let Some((grid, tiles)) =
            spawning_points(world, entity, stability, severity, &entry.settings, power)
        else {
            continue;
        };
        for cell in tiles {
            let index = crate::random::random(world).range(0, entry.spawns.len() as i32) as usize;
            let center = Vec2::new(cell.x as f32 + 0.5, cell.y as f32 + 0.5);
            let _ =
                world.spawn_attached(&entry.spawns[index], EntityCoordinates::new(grid, center));
        }
    }
}

/// Плитки по правилам (`TileAnomalySystem`).
fn spawn_tiles(
    world: &mut World,
    entity: Entity,
    trigger: Trigger,
    stability: f32,
    severity: f32,
    power: f32,
) {
    let Some(component) = world.get::<TileSpawnAnomaly>(entity).cloned() else {
        return;
    };
    for entry in &component.entries {
        if !triggered(&entry.settings, trigger) {
            continue;
        }
        let Some((grid, tiles)) =
            spawning_points(world, entity, stability, severity, &entry.settings, power)
        else {
            continue;
        };
        let Some(floor) = crate::floor_tile::tile_def(world, &entry.floor) else {
            continue;
        };
        for cell in tiles {
            crate::floor_tile::replace_tile(world, grid, cell, &floor);
        }
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<ExplosionAnomaly>();
    world.register_data_component::<ShuffleParticlesAnomaly>();
    world.register_data_component::<TempAffectingAnomaly>();
    world.register_data_component::<PuddleCreateAnomaly>();
    world.register_data_component::<PyroclasticAnomaly>();
    world.register_data_component::<GasProducerAnomaly>();
    world.register_data_component::<EntitySpawnAnomaly>();
    world.register_data_component::<TileSpawnAnomaly>();
    world.register_data_component::<InjectionAnomaly>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<ExplosionAnomaly, AnomalySupercriticalEvent>(on_explosion_supercritical);
    world.subscribe::<ShuffleParticlesAnomaly, AnomalyPulse>(|world, entity, _| {
        maybe_shuffle(world, entity, true)
    });
    world.subscribe::<ShuffleParticlesAnomaly, AnomalyAffectedByParticle>(|world, entity, _| {
        maybe_shuffle(world, entity, false)
    });
    world.subscribe::<PuddleCreateAnomaly, AnomalyPulse>(on_puddle_pulse);
    // Лужа сверхкритичности — до впрыска.
    world.subscribe::<PuddleCreateAnomaly, AnomalySupercriticalEvent>(on_puddle_supercritical);
    world.subscribe::<InjectionAnomaly, AnomalyPulse>(|world, entity, event| {
        let Some(c) = world.get::<InjectionAnomaly>(entity).cloned() else {
            return;
        };
        let power = event.power_modifier;
        inject_nearby(
            world,
            entity,
            c.inject_radius * power,
            c.max_solution_injection * event.severity * power,
        );
    });
    world.subscribe::<InjectionAnomaly, AnomalySupercriticalEvent>(|world, entity, event| {
        let Some(c) = world.get::<InjectionAnomaly>(entity).cloned() else {
            return;
        };
        let power = event.power_modifier;
        inject_nearby(
            world,
            entity,
            c.super_critical_inject_radius * power,
            c.super_critical_solution_injection * power,
        );
    });
    world.subscribe::<PyroclasticAnomaly, AnomalyPulse>(|world, entity, event| {
        let Some(c) = world.get::<PyroclasticAnomaly>(entity).cloned() else {
            return;
        };
        let radius = c.maximum_ignition_radius * event.stability * event.power_modifier;
        ignite_nearby(world, entity, event.severity, radius);
    });
    world.subscribe::<PyroclasticAnomaly, AnomalySupercriticalEvent>(|world, entity, event| {
        let Some(c) = world.get::<PyroclasticAnomaly>(entity).cloned() else {
            return;
        };
        ignite_nearby(
            world,
            entity,
            1.0,
            c.maximum_ignition_radius * 2.0 * event.power_modifier,
        );
    });
    world.subscribe::<GasProducerAnomaly, AnomalySupercriticalEvent>(|world, entity, _| {
        let Some(c) = world.get::<GasProducerAnomaly>(entity).cloned() else {
            return;
        };
        if !c.release_on_max_severity {
            return;
        }
        if let Some(gas) = gas_of(&c.released_gas) {
            release_gas(
                world,
                entity,
                gas,
                c.super_critical_mole_amount,
                c.spawn_radius,
                c.tile_count,
                c.temp_change,
            );
        }
    });
    for_spawners(world);
    world.add_game_systems(Update, |world: &mut World| {
        update_temperature(world);
        update_gas(world);
    });
}

/// Подписки порождений: на сущностях и плитках одинаковые.
fn for_spawners(world: &mut World) {
    macro_rules! spawner {
        ($component:ty) => {
            world.subscribe::<$component, AnomalyPulse>(|world, entity, event| {
                let (st, sv, p) = (event.stability, event.severity, event.power_modifier);
                spawn_one::<$component>(world, entity, Trigger::Pulse, st, sv, p);
            });
            world.subscribe::<$component, AnomalySupercriticalEvent>(|world, entity, event| {
                let p = event.power_modifier;
                spawn_one::<$component>(world, entity, Trigger::Supercritical, 1.0, 1.0, p);
            });
            world.subscribe::<$component, AnomalyShutdown>(|world, entity, event| {
                if !event.supercritical {
                    spawn_one::<$component>(world, entity, Trigger::Shutdown, 1.0, 1.0, 1.0);
                }
            });
            world.subscribe::<$component, AnomalyStabilityChanged>(|world, entity, event| {
                let (st, sv) = (event.stability, event.severity);
                spawn_one::<$component>(world, entity, Trigger::Stability, st, sv, 1.0);
            });
            world.subscribe::<$component, AnomalySeverityChanged>(|world, entity, event| {
                let (st, sv) = (event.stability, event.severity);
                spawn_one::<$component>(world, entity, Trigger::Severity, st, sv, 1.0);
            });
        };
    }
    spawner!(EntitySpawnAnomaly);
    spawner!(TileSpawnAnomaly);
}

fn spawn_one<C: Component>(
    world: &mut World,
    entity: Entity,
    trigger: Trigger,
    stability: f32,
    severity: f32,
    power: f32,
) {
    if std::any::TypeId::of::<C>() == std::any::TypeId::of::<EntitySpawnAnomaly>() {
        spawn_entities(world, entity, trigger, stability, severity, power);
    } else {
        spawn_tiles(world, entity, trigger, stability, severity, power);
    }
}

#[cfg(test)]
mod tests;
