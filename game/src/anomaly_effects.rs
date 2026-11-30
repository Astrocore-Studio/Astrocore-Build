//! Эффекты аномалий (первая часть): взрыв при сверхкритичности; перетасовка частиц при
//! импульсе или попадании; нагрев или охлаждение воздуха своей клетки и поджог её выше
//! порога силы; лужи из своего раствора при импульсе (брызгами) и весь раствор при
//! сверхкритичности; поджог горючего вокруг; выброс газа в свою и случайные соседние
//! клетки; порождение сущностей и плиток в кольце вокруг (по импульсу, сверхкритичности,
//! завершению, смене устойчивости или силы); впрыск своего раствора всем, кому можно
//! вводить, с искрой-эффектом. Вторая часть: гравитация — отбрасывает незакреплённое от
//! себя, при сверхкритичности выбивает пол в круге, сила задаёт излучение, ускорения колодца
//! и скорость блуждания, устойчивость — радиус колодца; электричество — раз в секунду бьёт
//! током живых вокруг (шанс от устойчивости), при сверхкритичности — ЭМИ; блюспейс —
//! перемешивает живых вокруг (вместе с собой), при сверхкритичности разбрасывает их в
//! квадрате; снаряды — стреляет в живых (сперва) или в незакреплённое вокруг; техника —
//! сигналы импульса и таймера, случайные связи с устройствами вокруг при смене
//! устойчивости и между чужими устройствами при сверхкритичности (с шансом взламывая их
//! событием взлома напрямую — без отметки `Emagged`, как в SS14); реагенты — растит в своём
//! растворе выбранный по весам реагент (опасный, забавный, полезный), при импульсе может
//! сменить его, свет — цветом раствора. Образец — `ExplosionAnomalySystem`,
//! `ShuffleParticlesAnomalySystem`, `TempAffectingAnomalySystem`,
//! `PuddleCreateAnomalySystem`, `PyroclasticAnomalySystem`, `GasProducerAnomalySystem`,
//! `EntityAnomalySystem`, `TileAnomalySystem`, `InjectionAnomalySystem`,
//! `SharedGravityAnomalySystem`, `GravityAnomalySystem`, `ElectricityAnomalySystem`,
//! `BluespaceAnomalySystem`, `ProjectileAnomalySystem`, `TechAnomalySystem`,
//! `ReagentProducerAnomalySystem` и их компоненты SS14 @ 2f4a2aad.
//!
//! Отличие: «рядом» — центр сущности в радиусе (в SS14 — границы задевают радиус). Нет
//! пока: молний электрической аномалии (`ShootRandomLightnings`) — вместе с молниями (7.7);
//! радиуса порталов блюспейса (`PortalComponent`) — вместе с порталами (7.11); лучей связей
//! техники (`BeamSystem`) — с визуальными эффектами (7.9); перекраски спрайта реагентами
//! (`RandomSpriteComponent`) — со случайными спрайтами (7.9).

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
use crate::emag::{EmagType, GotEmagged};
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

// Вторая часть.

fn five_f() -> f32 {
    5.0
}
fn ten_f() -> f32 {
    10.0
}
fn three_f() -> f32 {
    3.0
}
fn tenth() -> f32 {
    0.1
}
fn one_f() -> f32 {
    1.0
}
fn two_bolts() -> i32 {
    2
}
fn five_bolts() -> i32 {
    5
}
fn seven() -> f32 {
    7.0
}
fn twenty() -> f32 {
    20.0
}
fn eight_seconds() -> f64 {
    8.0
}
fn five_percent() -> f32 {
    0.05
}
fn emp_energy() -> f32 {
    100_000.0
}
fn sixty_seconds() -> f64 {
    60.0
}
fn twenty_five() -> f32 {
    25.0
}
fn fifty_f() -> f32 {
    50.0
}
fn teleport_sound() -> astrocore_audio::SoundSpecifier {
    astrocore_audio::SoundSpecifier::path("/Audio/Effects/teleport_arrival.ogg")
}
fn thirty() -> f32 {
    30.0
}
fn two_projectiles() -> i32 {
    2
}
fn nine() -> i32 {
    9
}
fn link_radius() -> (f32, f32) {
    (5.0, 10.0)
}
fn link_count() -> (f32, f32) {
    (2.0, 8.0)
}
fn thirty_links() -> i32 {
    30
}
fn pulse_port() -> String {
    "Pulse".into()
}
fn timer_port() -> String {
    "Timer".into()
}
fn emag_prob() -> f32 {
    0.4
}
fn beam_proto() -> String {
    "AnomalyTechBeam".into()
}
fn three_s() -> f32 {
    3.0
}
fn dangerous() -> (f32, f32) {
    (5.0, 9.0)
}
fn fun() -> (f32, f32) {
    (3.0, 0.0)
}
fn useful() -> (f32, f32) {
    (1.0, 1.0)
}
fn swirl() -> astrocore_audio::SoundSpecifier {
    astrocore_audio::SoundSpecifier::path("/Audio/Effects/waterswirl.ogg")
}
fn one_and_half() -> f32 {
    1.5
}
fn hundred_f() -> f32 {
    100.0
}
fn water() -> String {
    FALLBACK_REAGENT.into()
}

/// Реагент, если ни одна категория не выпала (`FallbackReagent`).
pub const FALLBACK_REAGENT: &str = "Water";

/// Пара чисел из `"a, b"` (`Vector2`).
mod pair {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<(f32, f32), D::Error> {
        let text = String::deserialize(deserializer)?;
        let parse = |t: &str| t.trim().parse::<f32>().ok();
        text.split_once(',')
            .and_then(|(x, y)| Some((parse(x)?, parse(y)?)))
            .ok_or_else(|| serde::de::Error::custom(format!("не пара чисел: {text}")))
    }

    pub fn serialize<S: Serializer>(value: &(f32, f32), serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&format!("{}, {}", value.0, value.1))
    }
}

/// Пределы `{min, max}` (`MinMax`).
mod min_max {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Serialize, Deserialize)]
    struct MinMax {
        min: f32,
        max: f32,
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<(f32, f32), D::Error> {
        let value = MinMax::deserialize(deserializer)?;
        Ok((value.min, value.max))
    }

    pub fn serialize<S: Serializer>(value: &(f32, f32), serializer: S) -> Result<S::Ok, S::Error> {
        MinMax {
            min: value.0,
            max: value.1,
        }
        .serialize(serializer)
    }
}

/// Гравитация (`GravityAnomalyComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GravityAnomaly {
    #[serde(default = "ten_f")]
    pub max_gravity_well_range: f32,
    #[serde(default = "five_f")]
    pub max_throw_range: f32,
    #[serde(default = "ten_f")]
    pub max_throw_strength: f32,
    #[serde(default = "three_f")]
    pub max_radiation_intensity: f32,
    #[serde(default)]
    pub min_accel: f32,
    #[serde(default = "five_f")]
    pub max_accel: f32,
    #[serde(default)]
    pub min_radial_accel: f32,
    #[serde(default = "five_f")]
    pub max_radial_accel: f32,
    #[serde(default = "tenth")]
    pub min_speed: f32,
    #[serde(default = "one_f")]
    pub max_speed: f32,
    #[serde(default = "tenth")]
    pub speed_variation: f32,
    #[serde(default = "three_f")]
    pub space_range: f32,
}

/// Электричество (`ElectricityAnomalyComponent`). Секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ElectricityAnomaly {
    #[serde(default = "two_bolts")]
    pub min_bolt_count: i32,
    #[serde(default = "five_bolts")]
    pub max_bolt_count: i32,
    #[serde(default = "seven")]
    pub max_electrocute_range: f32,
    #[serde(default = "twenty")]
    pub max_electrocute_damage: f32,
    #[serde(
        default = "eight_seconds",
        deserialize_with = "crate::signal_timer::seconds"
    )]
    pub max_electrocute_duration: f64,
    #[serde(default = "five_percent")]
    pub passive_electrocution_chance: f32,
    #[serde(default)]
    pub next_second: f64,
    #[serde(default = "emp_energy")]
    pub emp_energy_consumption: f32,
    #[serde(
        default = "sixty_seconds",
        deserialize_with = "crate::signal_timer::seconds"
    )]
    pub emp_disabled_duration: f64,
}

/// Блюспейс (`BluespaceAnomalyComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BluespaceAnomaly {
    #[serde(default = "ten_f")]
    pub max_shuffle_radius: f32,
    #[serde(default = "twenty_five")]
    pub max_portal_radius: f32,
    #[serde(default = "ten_f")]
    pub min_portal_radius: f32,
    #[serde(default = "fifty_f", rename = "superCriticalTeleportRadius")]
    pub supercritical_teleport_radius: f32,
    #[serde(default = "teleport_sound")]
    pub teleport_sound: astrocore_audio::SoundSpecifier,
}

/// Снаряды (`ProjectileAnomalyComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectileAnomaly {
    pub projectile_prototype: String,
    #[serde(default = "thirty")]
    pub projectile_speed: f32,
    #[serde(default = "two_projectiles")]
    pub min_projectiles: i32,
    #[serde(default = "nine")]
    pub max_projectiles: i32,
    #[serde(default = "fifty_f")]
    pub projectile_range: f32,
}

/// Техника (`TechAnomalyComponent`). Секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TechAnomaly {
    #[serde(default = "link_radius", with = "min_max")]
    pub link_radius: (f32, f32),
    #[serde(default = "link_count", with = "min_max")]
    pub link_count_per_pulse: (f32, f32),
    #[serde(default = "thirty_links")]
    pub link_count_supercritical: i32,
    #[serde(default = "pulse_port")]
    pub pulse_port: String,
    #[serde(default = "timer_port")]
    pub timer_port: String,
    #[serde(default = "emag_prob")]
    pub emag_supercrit_probability: f32,
    #[serde(default = "beam_proto")]
    pub link_beam_proto: String,
    #[serde(default)]
    pub next_timer: f64,
    #[serde(default = "three_s")]
    pub timer_frequency: f32,
}

/// Реагенты (`ReagentProducerAnomalyComponent`). Секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReagentProducerAnomaly {
    /// Первое пополнение — сразу (не данные).
    #[serde(skip, default = "three_s")]
    pub accumulated_frametime: f32,
    #[serde(default = "three_s")]
    pub update_interval: f32,
    #[serde(default = "dangerous", with = "pair")]
    pub weight_spread_dangerous: (f32, f32),
    #[serde(default = "fun", with = "pair")]
    pub weight_spread_fun: (f32, f32),
    #[serde(default = "useful", with = "pair")]
    pub weight_spread_useful: (f32, f32),
    #[serde(default)]
    pub dangerous_chemicals: Vec<String>,
    #[serde(default)]
    pub useful_chemicals: Vec<String>,
    #[serde(default)]
    pub fun_chemicals: Vec<String>,
    #[serde(default = "swirl")]
    pub change_sound: astrocore_audio::SoundSpecifier,
    #[serde(default)]
    pub need_recolor: bool,
    #[serde(default = "one_and_half")]
    pub max_reagent_producing: f32,
    #[serde(default = "hundred_f")]
    pub supercritical_reagent_producing_modifier: f32,
    #[serde(default = "water")]
    pub producing_reagent: String,
    #[serde(default = "default_solution", rename = "solution")]
    pub solution_name: String,
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

// Гравитация.

/// Маска столкновений всех фикстур (`CollisionMask`).
fn collision_mask(world: &World, entity: Entity) -> i32 {
    world
        .get::<astrocore_physics::Fixtures>(entity)
        .map_or(0, |f| f.fixtures.values().fold(0, |m, x| m | x.mask.0))
}

/// Отбросить незакреплённое вокруг от аномалии.
fn throw_away(world: &mut World, entity: Entity, range: f32, strength: f32, scale: f32) {
    let Some(at) = world.map_coordinates(entity) else {
        return;
    };
    for target in crate::entity_storage::entities_near(world, at, range) {
        if target == entity || collision_mask(world, target) & crate::content::groups::GHOST != 0 {
            continue;
        }
        let Some(position) = world.map_coordinates(target).map(|c| c.position) else {
            continue;
        };
        let direction = (position - at.position) * scale;
        crate::throwing::try_throw(world, target, direction, strength, Some(entity), false);
    }
}

fn on_gravity_supercritical(
    world: &mut World,
    entity: Entity,
    event: &mut AnomalySupercriticalEvent,
) {
    let Some(component) = world.get::<GravityAnomaly>(entity).cloned() else {
        return;
    };
    let Some(grid) = world.get::<Transform>(entity).and_then(Transform::grid) else {
        return;
    };
    // Пол в круге — в космос.
    if let (Some(at), Some(placement)) =
        (world.map_coordinates(entity), world.world_transform(grid))
        && let Some(map_grid) = world.get::<astrocore_map::MapGrid>(grid)
    {
        let center = placement.to_local(at.position);
        let range = component.space_range;
        let mut cells = Vec::new();
        for x in (center.x - range).floor() as i32..=(center.x + range).ceil() as i32 {
            for y in (center.y - range).floor() as i32..=(center.y + range).ceil() as i32 {
                let cell = TileCoord::new(x, y, 0);
                let closest = Vec2::new(
                    center.x.clamp(x as f32, x as f32 + 1.0),
                    center.y.clamp(y as f32, y as f32 + 1.0),
                );
                if !map_grid.tile(cell).is_empty() && (closest - center).length() <= range {
                    cells.push((cell, astrocore_map::Tile::EMPTY));
                }
            }
        }
        astrocore_map::MapWorldExt::set_tiles(world, grid, cells);
    }
    let power = event.power_modifier;
    throw_away(
        world,
        entity,
        component.max_throw_range * 2.0 * power,
        component.max_throw_strength * 2.0 * power,
        5.0,
    );
}

fn on_gravity_severity(world: &mut World, entity: Entity, severity: f32) {
    let Some(component) = world.get::<GravityAnomaly>(entity).cloned() else {
        return;
    };
    crate::radiation::set_intensity(world, entity, component.max_radiation_intensity * severity);
    if let Some(mut well) = world.get_mut::<crate::singularity::GravityWell>(entity) {
        well.base_radial_acceleration = lerp(component.min_accel, component.max_accel, severity);
        well.base_tangential_acceleration = lerp(
            component.min_radial_accel,
            component.max_radial_accel,
            severity,
        );
    }
    if let Some(mut walk) = world.get_mut::<crate::singularity::RandomWalk>(entity) {
        let speed = lerp(component.min_speed, component.max_speed, severity);
        walk.min_speed = speed - component.speed_variation;
        walk.max_speed = speed + component.speed_variation;
    }
}

// Электричество.

fn update_electricity(world: &mut World, current: f64) {
    let due: Vec<(Entity, ElectricityAnomaly, f32, f32)> = world
        .query::<(Entity, &ElectricityAnomaly, &Anomaly)>()
        .iter(world)
        .filter(|(_, e, _)| current >= e.next_second)
        .map(|(id, e, a)| (id, e.clone(), a.stability, a.severity))
        .collect();
    for (entity, component, stability, severity) in due {
        if let Some(mut e) = world.get_mut::<ElectricityAnomaly>(entity) {
            e.next_second = current + 1.0;
        }
        if !crate::random::random(world).prob(component.passive_electrocution_chance * stability) {
            continue;
        }
        let range = component.max_electrocute_range * stability;
        let damage = (component.max_electrocute_damage * severity) as i32;
        let duration = std::time::Duration::from_secs_f64(
            component.max_electrocute_duration * f64::from(severity),
        );
        for target in in_range::<crate::status_effects::StatusEffects>(world, entity, range) {
            crate::electrocution::try_do_electrocution(
                world,
                target,
                Some(entity),
                damage,
                duration,
                true,
                1.0,
                true,
            );
        }
    }
}

// Блюспейс.

/// Живые вокруг, не в контейнерах.
fn mobs_near(world: &mut World, entity: Entity, radius: f32) -> Vec<Entity> {
    use astrocore_map::ContainerWorldExt;
    in_range::<crate::mobs::MobStateComponent>(world, entity, radius)
        .into_iter()
        .filter(|e| world.containing_container(*e).is_none())
        .collect()
}

fn log_teleport(world: &mut World, text: &str) {
    crate::admin_logs::add_admin_log(
        world,
        crate::admin_logs::LogType::Teleport,
        crate::admin_logs::LogImpact::Medium,
        text,
        &[],
        &[],
    );
}

fn on_bluespace_pulse(world: &mut World, entity: Entity, event: &mut AnomalyPulse) {
    let Some(component) = world.get::<BluespaceAnomaly>(entity).cloned() else {
        return;
    };
    let range = component.max_shuffle_radius * event.severity * event.power_modifier;
    let mut all = mobs_near(world, entity, range);
    all.push(entity);
    let mut positions: Vec<Vec2> = all
        .iter()
        .filter_map(|e| world.map_coordinates(*e).map(|c| c.position))
        .collect();
    crate::random::shuffle(world, &mut positions);
    for (target, position) in all.into_iter().zip(positions) {
        let text = format!(
            "{} has been shuffled to {position:?} by the {}",
            astrocore_loc::EntityNameWorldExt::entity_name(world, target),
            astrocore_loc::EntityNameWorldExt::entity_name(world, entity)
        );
        log_teleport(world, &text);
        let _ = world.set_world_position(target, position);
    }
}

fn on_bluespace_supercritical(
    world: &mut World,
    entity: Entity,
    event: &mut AnomalySupercriticalEvent,
) {
    let Some(component) = world.get::<BluespaceAnomaly>(entity).cloned() else {
        return;
    };
    let Some(center) = world.map_coordinates(entity).map(|c| c.position) else {
        return;
    };
    let radius = component.supercritical_teleport_radius * event.power_modifier;
    for target in mobs_near(world, entity, component.max_shuffle_radius) {
        let position = {
            let mut random = crate::random::random(world);
            Vec2::new(
                random.next_f32_range(center.x - radius, center.x + radius),
                random.next_f32_range(center.y - radius, center.y + radius),
            )
        };
        let text = format!(
            "{} has been teleported to {position:?} by the supercritical {}",
            astrocore_loc::EntityNameWorldExt::entity_name(world, target),
            astrocore_loc::EntityNameWorldExt::entity_name(world, entity)
        );
        log_teleport(world, &text);
        let _ = world.set_world_position(target, position);
        astrocore_audio::AudioWorldExt::play_entity(world, &component.teleport_sound, target, None);
    }
}

// Снаряды.

/// Стрелять во всё вокруг (`ShootProjectilesAtEntities`): сперва в живых.
fn shoot_projectiles(world: &mut World, entity: Entity, severity: f32) {
    let Some(component) = world.get::<ProjectileAnomaly>(entity).cloned() else {
        return;
    };
    let mut count = lerp(
        component.min_projectiles as f32,
        component.max_projectiles as f32,
        severity,
    )
    .round() as i32;
    let Some(at) = world.map_coordinates(entity) else {
        return;
    };
    let in_range: Vec<Entity> =
        crate::entity_storage::entities_near(world, at, component.projectile_range * severity)
            .into_iter()
            .filter(|e| *e != entity)
            .collect();
    if in_range.is_empty() {
        return;
    }
    let mut priority: Vec<Entity> = in_range
        .iter()
        .copied()
        .filter(|e| world.get::<crate::mobs::MobStateComponent>(*e).is_some())
        .collect();
    while count > 0 {
        let target = {
            let mut random = crate::random::random(world);
            if priority.is_empty() {
                in_range[random.range(0, in_range.len() as i32) as usize]
            } else {
                priority.remove(random.range(0, priority.len() as i32) as usize)
            }
        };
        let (dx, dy) = crate::random::random(world).next_vector2(0.0, 0.5);
        if let Some(target_at) = world.map_coordinates(target) {
            let aim = target_at.position + Vec2::new(dx, dy);
            shoot_projectile(world, entity, &component, aim - at.position, severity);
        }
        count -= 1;
    }
}

fn shoot_projectile(
    world: &mut World,
    entity: Entity,
    component: &ProjectileAnomaly,
    direction: Vec2,
    severity: f32,
) {
    let Some(at) = world.map_coordinates(entity) else {
        return;
    };
    let Ok(projectile) = world.spawn_on_map(&component.projectile_prototype, at) else {
        return;
    };
    let Some(mut p) = world.get_mut::<crate::projectiles::Projectile>(projectile) else {
        return;
    };
    p.damage = p.damage.scale(severity);
    crate::projectiles::shoot_projectile(
        world,
        projectile,
        direction,
        Vec2::ZERO,
        Some(entity),
        Some(entity),
        component.projectile_speed,
    );
}

// Техника.

/// Связать источник с приёмником случайными портами (`CreateNewLink`).
fn create_new_link(world: &mut World, source: Entity, sink: Entity) {
    use crate::device_linking::{DeviceLink, DeviceLinkSink, DeviceLinkSource};
    let (Some(source_ports), Some(sink_ports)) = (
        world
            .get::<DeviceLinkSource>(source)
            .map(|s| s.ports.iter().cloned().collect::<Vec<_>>()),
        world
            .get::<DeviceLinkSink>(sink)
            .map(|s| s.ports.iter().cloned().collect::<Vec<_>>()),
    ) else {
        return;
    };
    if source_ports.is_empty() || sink_ports.is_empty() {
        return;
    }
    let (a, b) = {
        let mut random = crate::random::random(world);
        (
            random.range(0, source_ports.len() as i32) as usize,
            random.range(0, sink_ports.len() as i32) as usize,
        )
    };
    let link = DeviceLink {
        source: source_ports[a].clone(),
        sink: sink_ports[b].clone(),
    };
    crate::device_linking::save_links(world, None, source, sink, &[link]);
}

fn on_tech_stability(world: &mut World, entity: Entity, severity: f32) {
    let Some(component) = world.get::<TechAnomaly>(entity).cloned() else {
        return;
    };
    let links = lerp(
        component.link_count_per_pulse.0,
        component.link_count_per_pulse.1,
        severity,
    ) as i32;
    let Some(anomaly_severity) = world.get::<Anomaly>(entity).map(|a| a.severity) else {
        return;
    };
    if world
        .get::<crate::device_linking::DeviceLinkSource>(entity)
        .is_none()
    {
        return;
    }
    let range = lerp(
        component.link_radius.0,
        component.link_radius.1,
        anomaly_severity,
    );
    let devices = in_range::<crate::device_linking::DeviceLinkSink>(world, entity, range);
    if devices.is_empty() {
        return;
    }
    for _ in 0..links {
        let index = crate::random::random(world).range(0, devices.len() as i32) as usize;
        create_new_link(world, entity, devices[index]);
    }
}

fn on_tech_supercritical(world: &mut World, entity: Entity) {
    let Some(component) = world.get::<TechAnomaly>(entity).cloned() else {
        return;
    };
    // Чтобы аномалия не связывала себя перед исчезновением.
    world
        .entity_mut(entity)
        .remove::<crate::device_linking::DeviceLinkSource>();
    let mut sources =
        in_range::<crate::device_linking::DeviceLinkSource>(world, entity, component.link_radius.1);
    let mut sinks =
        in_range::<crate::device_linking::DeviceLinkSink>(world, entity, component.link_radius.1);
    for _ in 0..component.link_count_supercritical {
        if sources.is_empty() || sinks.is_empty() {
            return;
        }
        let (a, b) = {
            let mut random = crate::random::random(world);
            (
                random.range(0, sources.len() as i32) as usize,
                random.range(0, sinks.len() as i32) as usize,
            )
        };
        let source = sources.remove(a);
        let sink = sinks.remove(b);
        // Событие взлома приходит прямо, без отметки `Emagged` и заряда.
        if crate::random::random(world).prob(component.emag_supercrit_probability) {
            let kind = EmagType::ACCESS | EmagType::INTERACTION;
            world.raise(source, &mut GotEmagged::new(entity, kind));
            world.raise(sink, &mut GotEmagged::new(entity, kind));
        }
        create_new_link(world, source, sink);
    }
}

fn update_tech(world: &mut World, current: f64) {
    let due: Vec<(Entity, TechAnomaly)> = world
        .query::<(Entity, &TechAnomaly, &Anomaly)>()
        .iter(world)
        .filter(|(_, t, _)| current >= t.next_timer)
        .map(|(e, t, _)| (e, t.clone()))
        .collect();
    for (entity, component) in due {
        if let Some(mut t) = world.get_mut::<TechAnomaly>(entity) {
            t.next_timer += f64::from(component.timer_frequency);
        }
        crate::device_linking::invoke_port(world, entity, &component.timer_port);
    }
}

// Реагенты.

/// Случайный реагент по весам категорий (`GetRandomReagentType`).
pub fn random_reagent(
    world: &mut World,
    component: &ReagentProducerAnomaly,
    severity: f32,
) -> String {
    let dangerous = lerp(
        component.weight_spread_dangerous.0,
        component.weight_spread_dangerous.1,
        severity,
    );
    let fun = lerp(
        component.weight_spread_fun.0,
        component.weight_spread_fun.1,
        severity,
    );
    let useful = lerp(
        component.weight_spread_useful.0,
        component.weight_spread_useful.1,
        severity,
    );
    let mut random = crate::random::random(world);
    let mut rnd = random.next_f32_range(0.0, dangerous + fun + useful);
    let pick = |list: &[String], random: &mut crate::random::GameRandom| {
        list[random.range(0, list.len() as i32) as usize].clone()
    };
    if rnd <= dangerous && !component.dangerous_chemicals.is_empty() {
        return pick(&component.dangerous_chemicals, &mut random);
    }
    rnd -= dangerous;
    if rnd <= fun && !component.fun_chemicals.is_empty() {
        return pick(&component.fun_chemicals, &mut random);
    }
    rnd -= fun;
    if rnd <= useful && !component.useful_chemicals.is_empty() {
        return pick(&component.useful_chemicals, &mut random);
    }
    FALLBACK_REAGENT.into()
}

fn change_reagent(world: &mut World, entity: Entity, severity: f32) {
    let Some(component) = world.get::<ReagentProducerAnomaly>(entity).cloned() else {
        return;
    };
    let reagent = random_reagent(world, &component, severity);
    if let Some(mut c) = world.get_mut::<ReagentProducerAnomaly>(entity) {
        c.producing_reagent = reagent;
    }
    astrocore_audio::AudioWorldExt::play_entity(world, &component.change_sound, entity, None);
}

fn update_reagents(world: &mut World, dt: f32) {
    let list: Vec<(Entity, f32, f32)> = world
        .query::<(Entity, &ReagentProducerAnomaly, &Anomaly)>()
        .iter(world)
        .map(|(e, _, a)| (e, a.stability, a.severity))
        .collect();
    for (entity, stability, severity) in list {
        let Some(mut component) = world.get_mut::<ReagentProducerAnomaly>(entity) else {
            continue;
        };
        component.accumulated_frametime += dt;
        if component.accumulated_frametime < component.update_interval {
            continue;
        }
        let component = component.clone();
        let Some(solution) = containers::try_get_solution(world, entity, &component.solution_name)
        else {
            continue;
        };
        let mut amount =
            stability * component.max_reagent_producing * component.accumulated_frametime;
        if severity >= 0.97 {
            amount *= component.supercritical_reagent_producing_modifier;
        }
        let new = crate::solution::Solution::of(
            &component.producing_reagent,
            FixedPoint2::from_f32(amount),
        );
        containers::try_add_solution(world, solution, &new);
        if let Some(mut c) = world.get_mut::<ReagentProducerAnomaly>(entity) {
            c.accumulated_frametime = 0.0;
        }
        if component.need_recolor {
            let catalog = crate::solution::reagents(world);
            if let Some(color) = containers::solution(world, solution).map(|s| s.color(&catalog))
                && let Some(mut light) = world.get_mut::<astrocore_light::PointLight>(entity)
            {
                light.color = color;
            }
        }
    }
}

fn update_more(world: &mut World) {
    let current = world.resource::<GameTime>().cur_time().as_secs_f64();
    let dt = world.resource::<GameTime>().tick_period().as_secs_f32();
    update_electricity(world, current);
    update_tech(world, current);
    update_reagents(world, dt);
}

fn install_more(world: &mut World) {
    world.subscribe::<GravityAnomaly, AnomalyPulse>(|world, entity, event| {
        let Some(c) = world.get::<GravityAnomaly>(entity).cloned() else {
            return;
        };
        let power = event.power_modifier;
        throw_away(
            world,
            entity,
            c.max_throw_range * event.severity * power,
            c.max_throw_strength * event.severity * power,
            10.0,
        );
    });
    world.subscribe::<GravityAnomaly, AnomalySupercriticalEvent>(on_gravity_supercritical);
    world.subscribe::<GravityAnomaly, AnomalySeverityChanged>(|world, entity, event| {
        let severity = event.severity;
        on_gravity_severity(world, entity, severity);
    });
    world.subscribe::<GravityAnomaly, AnomalyStabilityChanged>(|world, entity, event| {
        let Some(range) = world
            .get::<GravityAnomaly>(entity)
            .map(|c| c.max_gravity_well_range * event.stability)
        else {
            return;
        };
        if let Some(mut well) = world.get_mut::<crate::singularity::GravityWell>(entity) {
            well.max_range = range;
        }
    });
    world.subscribe::<ElectricityAnomaly, AnomalySupercriticalEvent>(|world, entity, event| {
        let Some(c) = world.get::<ElectricityAnomaly>(entity).cloned() else {
            return;
        };
        let range = c.max_electrocute_range * 3.0 * event.power_modifier;
        if let Some(at) = world.map_coordinates(entity) {
            crate::emp::emp_pulse(
                world,
                at,
                range,
                c.emp_energy_consumption,
                std::time::Duration::from_secs_f64(c.emp_disabled_duration),
                None,
            );
        }
    });
    world.subscribe::<BluespaceAnomaly, AnomalyPulse>(on_bluespace_pulse);
    world.subscribe::<BluespaceAnomaly, AnomalySupercriticalEvent>(on_bluespace_supercritical);
    world.subscribe::<ProjectileAnomaly, AnomalyPulse>(|world, entity, event| {
        let severity = event.severity * event.power_modifier;
        shoot_projectiles(world, entity, severity);
    });
    world.subscribe::<ProjectileAnomaly, AnomalySupercriticalEvent>(|world, entity, event| {
        let power = event.power_modifier;
        shoot_projectiles(world, entity, power);
    });
    world.subscribe::<TechAnomaly, astrocore_ecs::MapInit>(|world, entity, _| {
        let current = world.resource::<GameTime>().cur_time().as_secs_f64();
        if let Some(mut t) = world.get_mut::<TechAnomaly>(entity) {
            t.next_timer = current;
        }
    });
    world.subscribe::<TechAnomaly, AnomalyPulse>(|world, entity, _| {
        if let Some(port) = world
            .get::<TechAnomaly>(entity)
            .map(|t| t.pulse_port.clone())
        {
            crate::device_linking::invoke_port(world, entity, &port);
        }
    });
    world.subscribe::<TechAnomaly, AnomalyStabilityChanged>(|world, entity, event| {
        let severity = event.severity;
        on_tech_stability(world, entity, severity);
    });
    world.subscribe::<TechAnomaly, AnomalySupercriticalEvent>(|world, entity, _| {
        on_tech_supercritical(world, entity)
    });
    world.subscribe::<ReagentProducerAnomaly, AnomalyPulse>(|world, entity, event| {
        let (stability, severity) = (event.stability, event.severity);
        if crate::random::random(world).next_f32_range(0.0, 1.0) > stability {
            change_reagent(world, entity, severity);
        }
    });
    // Реагент при появлении — с силой 0,1.
    world.subscribe::<ReagentProducerAnomaly, astrocore_ecs::MapInit>(|world, entity, _| {
        change_reagent(world, entity, 0.1)
    });
    world.add_game_systems(Update, update_more);
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<GravityAnomaly>();
    world.register_data_component::<ElectricityAnomaly>();
    world.register_data_component::<BluespaceAnomaly>();
    world.register_data_component::<ProjectileAnomaly>();
    world.register_data_component::<TechAnomaly>();
    world.register_data_component::<ReagentProducerAnomaly>();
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
    install_more(world);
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
