//! Оборудование аномалий. Сосуд: сканер с данными аномалии привязывает её (если она ещё ни
//! к чему не привязана), сосуд — клиент сервера исследований и с питанием даёт очки по
//! ценности аномалии × множитель; вид и свет по устойчивости, пищит чаще у края
//! устойчивости; аномалия завершилась — отвязка, при сверхкритичности сосуд взрывается.
//! Генератор: за плазму (1500) с питанием и без перезарядки (5 мин) через 8 с ставит
//! аномалию в случайную клетку крупнейшего грида станции (не космос, не перекрытая клетка,
//! не внутри твёрдого и не в зоне подавления), объявляет по радио; окно с зарядами и
//! перезарядкой. Ядра аномалий: за 10 минут распадаются, цена падает от 10000 до 200,
//! распавшееся ядро даёт метателю на ядрах 5 зарядов. Синхронизатор: по руке или глаголу
//! прикрепляет ближайшую аномалию (с питанием), ставит её в центр и вызывает импульс; шлёт
//! сигналы «импульс», «сверхкритичность», «распад», «стабильность», «рост»; отцепляется без
//! питания и на удалении. Образец — `AnomalySystem.Vessel`, `AnomalySystem.Generator`,
//! `AnomalyVesselComponent`, `AnomalyGeneratorComponent`,
//! `GeneratingAnomalyGeneratorComponent`, `AntiAnomalyZoneComponent`,
//! `SharedAnomalyCoreSystem`, `AnomalyCoreSystem`, `AnomalyCoreComponent`,
//! `CorePoweredThrowerComponent`, `AnomalySynchronizerSystem`,
//! `AnomalySynchronizerComponent`, `AnomalyGeneratorWindow` SS14 @ 2f4a2aad.
//!
//! Как в SS14: команда `supercriticalanomaly` не шлёт сигнал «сверхкритичность» (он
//! приходит только с ростом силы до единицы). Отличие: прикрепляется ближайшая аномалия,
//! центр которой в радиусе синхронизатора (в SS14 — первая, чьи границы задевают радиус). Нет пока: траты зарядов ядра
//! метателем при ударе (`AttemptMeleeThrowOnHit`) и раскачки аномалии ударом
//! (`MeleeThrowOnHitStart`, `Land`) — вместе с отбрасыванием ударом.

use astrocore_audio::{AmbientSound, AudioParams, AudioWorldExt, SoundSpecifier, SoundStream};
use astrocore_console::{CVarDef, CVarFlags, ConfigWorldExt};
use astrocore_ecs::{
    EventWorldExt, GameTime, GameWorldExt, LifeStage, MapInit, MetaData, RegistryWorldExt, Update,
};
use astrocore_light::PointLight;
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::{
    EntityCoordinates, MapGrid, SpawnWorldExt, TileCoord, Transform, TransformWorldExt,
};
use astrocore_math::Vec2;
use astrocore_physics::{BodyType, Physics};
use astrocore_ui::{BoundUiMessage, BoundUiOpened, UiWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::anomaly::{
    Anomaly, AnomalyPulse, AnomalyScanner, AnomalySeverityChanged, AnomalyShutdown,
    AnomalyStabilityChanged, AnomalyStabilityVisuals, anomaly_point_value, do_anomaly_pulse,
    stability_visual,
};
use crate::examine::{Examined, loc};
use crate::interaction::{InteractHand, InteractUsing};
use crate::materials::MaterialAmountChanged;
use crate::popups::{PopupType, PopupWorldExt};
use crate::power::PowerChanged;
use crate::pricing::PriceCalculation;
use crate::research::ResearchServerGetPointsPerSecond;
use crate::verbs::{GetVerbs, Verb, VerbKind};

/// Вид сосуда (`AnomalyVesselVisuals`).
pub const VESSEL_HAS_ANOMALY: &str = "enum.AnomalyVesselVisuals.HasAnomaly";
pub const VESSEL_SEVERITY: &str = "enum.AnomalyVesselVisuals.AnomalySeverity";
/// Вид генератора (`AnomalyGeneratorVisuals.Generating`).
pub const GENERATING_VISUALS: &str = "enum.AnomalyGeneratorVisuals.Generating";
/// Вид ядра (`AnomalyCoreVisuals.Decaying`).
pub const CORE_DECAYING_VISUALS: &str = "enum.AnomalyCoreVisuals.Decaying";
/// Ключ окна генератора (`AnomalyGeneratorUiKey.Key`).
pub const GENERATOR_UI_KEY: &str = "enum.AnomalyGeneratorUiKey.Key";

/// Доля грида, где генератор ищет клетку (`CCVars.AnomalyGenerationGridBoundsScale`).
pub const GENERATION_GRID_BOUNDS_SCALE: CVarDef<f32> = CVarDef::new(
    "anomaly.generation_grid_bounds_scale",
    0.6,
    CVarFlags::SERVERONLY,
    "Доля размеров грида, внутри которой генератор ставит аномалию.",
);

fn one() -> f32 {
    1.0
}
fn two_seconds() -> f64 {
    2.0
}
fn short_beep() -> f64 {
    0.75
}
fn vessel_beep() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Machines/vessel_warning.ogg")
}
fn five_minutes() -> f64 {
    300.0
}
fn eight_seconds() -> f64 {
    8.0
}
fn plasma() -> String {
    "Plasma".into()
}
fn fuel_per_anomaly() -> i32 {
    1500
}
fn random_spawner() -> String {
    "RandomAnomalySpawner".into()
}
fn science() -> String {
    "Science".into()
}
fn ten_minutes() -> f64 {
    600.0
}
fn start_price() -> f64 {
    10_000.0
}
fn end_price() -> f64 {
    200.0
}
fn five_charges() -> i32 {
    5
}
fn core_slot() -> String {
    "core_slot".into()
}
fn stability_per_throw() -> (f32, f32) {
    (0.1, 0.2)
}
fn yes() -> bool {
    true
}
fn attach_range() -> f32 {
    0.4
}
fn one_second() -> f64 {
    1.0
}
fn port(name: &'static str) -> impl Fn() -> String {
    move || name.to_owned()
}
fn decaying_port() -> String {
    port("Decaying")()
}
fn stabilize_port() -> String {
    port("Stabilize")()
}
fn growing_port() -> String {
    port("Growing")()
}
fn pulse_port() -> String {
    port("Pulse")()
}
fn supercrit_port() -> String {
    port("Supercritical")()
}
fn sync_sound() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Machines/anomaly_sync_connect.ogg")
}
fn ten() -> f32 {
    10.0
}

/// Сосуд аномалии (`AnomalyVesselComponent`). Секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnomalyVessel {
    #[serde(skip)]
    pub anomaly: Option<Entity>,
    #[serde(default = "one")]
    pub point_multiplier: f32,
    #[serde(
        default = "two_seconds",
        deserialize_with = "crate::signal_timer::seconds"
    )]
    pub max_beep_interval: f64,
    #[serde(
        default = "short_beep",
        deserialize_with = "crate::signal_timer::seconds"
    )]
    pub min_beep_interval: f64,
    #[serde(default)]
    pub next_beep: f64,
    #[serde(default = "vessel_beep")]
    pub beep_sound: SoundSpecifier,
}

/// Генератор аномалий (`AnomalyGeneratorComponent`). Секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnomalyGenerator {
    #[serde(default)]
    pub cooldown_end_time: f64,
    #[serde(
        default = "five_minutes",
        deserialize_with = "crate::signal_timer::seconds"
    )]
    pub cooldown_length: f64,
    #[serde(
        default = "eight_seconds",
        deserialize_with = "crate::signal_timer::seconds"
    )]
    pub generation_length: f64,
    #[serde(default = "plasma")]
    pub required_material: String,
    #[serde(default = "fuel_per_anomaly")]
    pub material_per_anomaly: i32,
    #[serde(default = "random_spawner")]
    pub spawner_prototype: String,
    #[serde(default = "science")]
    pub science_channel: String,
    #[serde(default)]
    pub generating_sound: Option<SoundSpecifier>,
    #[serde(default)]
    pub generating_finished_sound: Option<SoundSpecifier>,
}

/// Генератор работает (`GeneratingAnomalyGeneratorComponent`). Секунды.
#[derive(Component, Debug, Clone, PartialEq)]
pub struct GeneratingAnomalyGenerator {
    pub end_time: f64,
    pub audio_stream: Option<SoundStream>,
}

/// Зона, где генератор не ставит аномалии (`AntiAnomalyZoneComponent`).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AntiAnomalyZone {
    #[serde(default = "ten")]
    pub zone_radius: f32,
}

/// Ядро аномалии (`AnomalyCoreComponent`). Секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnomalyCore {
    #[serde(default = "ten_minutes")]
    pub time_to_decay: f64,
    #[serde(default)]
    pub decay_moment: f64,
    #[serde(default = "start_price")]
    pub start_price: f64,
    #[serde(default = "end_price")]
    pub end_price: f64,
    #[serde(default)]
    pub is_decayed: bool,
    #[serde(default = "five_charges")]
    pub charge: i32,
}

/// Метатель на ядрах (`CorePoweredThrowerComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CorePoweredThrower {
    #[serde(default = "core_slot")]
    pub core_slot_id: String,
    #[serde(default = "stability_per_throw", skip_serializing)]
    #[serde(deserialize_with = "pair_deserialize")]
    pub stability_per_throw: (f32, f32),
}

fn pair_deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<(f32, f32), D::Error> {
    let text = String::deserialize(d)?;
    let parse = |t: &str| t.trim().parse::<f32>().ok();
    text.split_once(',')
        .and_then(|(x, y)| Some((parse(x)?, parse(y)?)))
        .ok_or_else(|| serde::de::Error::custom(format!("не пара чисел: {text}")))
}

/// Синхронизатор аномалии (`AnomalySynchronizerComponent`). Секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnomalySynchronizer {
    #[serde(skip)]
    pub connected_anomaly: Option<Entity>,
    #[serde(default = "yes")]
    pub pulse_on_connect: bool,
    #[serde(default)]
    pub pulse_on_disconnect: bool,
    #[serde(default = "attach_range")]
    pub attach_range: f32,
    #[serde(
        default = "one_second",
        deserialize_with = "crate::signal_timer::seconds"
    )]
    pub check_frequency: f64,
    #[serde(default)]
    pub next_check_time: f64,
    #[serde(default = "decaying_port")]
    pub decaying_port: String,
    #[serde(default = "stabilize_port")]
    pub stabilize_port: String,
    #[serde(default = "growing_port")]
    pub growing_port: String,
    #[serde(default = "pulse_port")]
    pub pulse_port: String,
    #[serde(default = "supercrit_port")]
    pub supercrit_port: String,
    #[serde(default = "sync_sound")]
    pub connected_sound: SoundSpecifier,
    #[serde(default = "sync_sound")]
    pub disconnected_sound: SoundSpecifier,
}

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

fn set_ambience(world: &mut World, entity: Entity, enabled: bool) {
    if let Some(mut ambient) = world.get_mut::<AmbientSound>(entity)
        && ambient.enabled != enabled
    {
        ambient.enabled = enabled;
    }
}

fn set_radiation(world: &mut World, entity: Entity, enabled: bool) {
    if let Some(mut source) = world.get_mut::<crate::radiation::RadiationSource>(entity) {
        source.enabled = enabled;
    }
}

// Сосуд.

/// Вид сосуда (`UpdateVesselAppearance`).
pub fn update_vessel_appearance(world: &mut World, vessel: Entity) {
    let Some(anomaly) = world.get::<AnomalyVessel>(vessel).map(|v| v.anomaly) else {
        return;
    };
    let on = anomaly.is_some();
    if world.get::<astrocore_net::Appearance>(vessel).is_none() {
        return;
    }
    astrocore_net::AppearanceWorldExt::set_appearance(world, vessel, VESSEL_HAS_ANOMALY, on);
    if let Some(mut light) = world.get_mut::<PointLight>(vessel) {
        light.enabled = on;
    }
    let visual = anomaly
        .and_then(|a| world.get::<Anomaly>(a))
        .map_or(AnomalyStabilityVisuals::Stable, stability_visual);
    astrocore_net::AppearanceWorldExt::set_appearance(
        world,
        vessel,
        VESSEL_SEVERITY,
        visual.name(),
    );
    set_ambience(world, vessel, on);
}

/// Привязать аномалию сканером (`OnVesselInteractUsing`).
fn on_vessel_interact_using(world: &mut World, vessel: Entity, event: &mut InteractUsing) {
    if world
        .get::<AnomalyVessel>(vessel)
        .is_none_or(|v| v.anomaly.is_some())
    {
        return;
    }
    let Some(anomaly) = world
        .get::<AnomalyScanner>(event.used)
        .and_then(|s| s.scanned_anomaly)
    else {
        return;
    };
    if world
        .get::<Anomaly>(anomaly)
        .is_none_or(|a| a.connected_vessel.is_some())
    {
        return;
    }
    if let Some(mut v) = world.get_mut::<AnomalyVessel>(vessel) {
        v.anomaly = Some(anomaly);
    }
    if let Some(mut a) = world.get_mut::<Anomaly>(anomaly) {
        a.connected_vessel = Some(vessel);
    }
    set_radiation(world, vessel, true);
    update_vessel_appearance(world, vessel);
    let text = loc(world, "anomaly-vessel-component-anomaly-assigned", &[]);
    world.popup_entity(&text, vessel, PopupType::Small);
}

fn on_vessel_anomaly_shutdown(world: &mut World, event: &mut AnomalyShutdown) {
    let vessels: Vec<Entity> = world
        .query::<(Entity, &AnomalyVessel)>()
        .iter(world)
        .filter(|(_, v)| v.anomaly == Some(event.anomaly))
        .map(|(e, _)| e)
        .collect();
    for vessel in vessels {
        if let Some(mut v) = world.get_mut::<AnomalyVessel>(vessel) {
            v.anomaly = None;
        }
        update_vessel_appearance(world, vessel);
        set_radiation(world, vessel, false);
        if event.supercritical {
            crate::explosion::trigger_explosive(world, vessel, None);
        }
    }
}

/// Писк сосуда тем чаще, чем ближе устойчивость к краю (`UpdateVessels`).
fn update_vessels(world: &mut World, current: f64) {
    let vessels: Vec<(Entity, AnomalyVessel)> = world
        .query::<(Entity, &AnomalyVessel)>()
        .iter(world)
        .filter(|(_, v)| v.anomaly.is_some() && current >= v.next_beep)
        .map(|(e, v)| (e, v.clone()))
        .collect();
    for (entity, vessel) in vessels {
        let Some(anomaly) = vessel
            .anomaly
            .and_then(|a| world.get::<Anomaly>(a))
            .cloned()
        else {
            continue;
        };
        let percentage = if anomaly.stability <= anomaly.decay_threshold {
            (anomaly.decay_threshold - anomaly.stability) / anomaly.decay_threshold
        } else if anomaly.stability >= anomaly.growth_threshold {
            (anomaly.stability - anomaly.growth_threshold) / (1.0 - anomaly.growth_threshold)
        } else {
            continue;
        };
        world.play_entity(&vessel.beep_sound, entity, None);
        let interval = (vessel.max_beep_interval - vessel.min_beep_interval)
            * f64::from(1.0 - percentage)
            + vessel.min_beep_interval;
        if let Some(mut v) = world.get_mut::<AnomalyVessel>(entity) {
            v.next_beep = interval + current;
        }
    }
}

// Генератор.

/// Состояние окна генератора (`AnomalyGeneratorUserInterfaceState`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AnomalyGeneratorState {
    pub cooldown_end_time: f64,
    pub fuel_amount: i32,
    pub fuel_cost: i32,
}

/// Создать аномалию (`AnomalyGeneratorGenerateButtonPressedEvent`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AnomalyGeneratorGenerate;

/// Обновить окно генератора (`UpdateGeneratorUi`).
pub fn update_generator_ui(world: &mut World, generator: Entity) {
    let Some(component) = world.get::<AnomalyGenerator>(generator).cloned() else {
        return;
    };
    let fuel_amount =
        crate::materials::material_amount(world, generator, &component.required_material, false);
    let state = AnomalyGeneratorState {
        cooldown_end_time: component.cooldown_end_time,
        fuel_amount,
        fuel_cost: component.material_per_anomaly,
    };
    world.set_ui_state(generator, GENERATOR_UI_KEY, &state);
}

/// Запустить генерацию (`TryGeneratorCreateAnomaly`).
pub fn try_generator_create_anomaly(world: &mut World, generator: Entity) {
    let Some(component) = world.get::<AnomalyGenerator>(generator).cloned() else {
        return;
    };
    if !crate::power::is_powered(world, generator) {
        return;
    }
    let current = now(world);
    if current < component.cooldown_end_time {
        return;
    }
    if !crate::materials::try_change_material_amount(
        world,
        generator,
        &component.required_material,
        -component.material_per_anomaly,
        false,
    ) {
        return;
    }
    let stream = component.generating_sound.as_ref().and_then(|sound| {
        let params = AudioParams {
            looped: true,
            ..sound.params()
        };
        world.play_entity_stream(&sound.clone().with_params(params), generator, None)
    });
    world
        .entity_mut(generator)
        .insert(GeneratingAnomalyGenerator {
            end_time: current + component.generation_length,
            audio_stream: stream,
        });
    astrocore_net::AppearanceWorldExt::set_appearance(world, generator, GENERATING_VISUALS, true);
    if let Some(mut g) = world.get_mut::<AnomalyGenerator>(generator) {
        g.cooldown_end_time = current + component.cooldown_length;
    }
    update_generator_ui(world, generator);
}

/// Твёрдое ли закреплённое тело в клетке.
pub(crate) fn blocked_by_solid(world: &World, grid: Entity, cell: TileCoord) -> bool {
    let Some(map_grid) = world.get::<MapGrid>(grid) else {
        return false;
    };
    map_grid.anchored_at(cell).iter().any(|e| {
        world
            .get::<Physics>(*e)
            .is_some_and(|b| b.body_type == BodyType::Static)
            && world
                .get::<astrocore_physics::Fixtures>(*e)
                .is_some_and(|f| {
                    f.fixtures
                        .values()
                        .any(|x| x.hard && x.layer.0 & crate::content::groups::IMPASSABLE != 0)
                })
    })
}

/// Подходит ли клетка для аномалии (`SpawnOnRandomGridLocation`).
pub fn valid_anomaly_tile(world: &mut World, grid: Entity, cell: TileCoord) -> bool {
    // Ни космоса, ни перекрытого воздуха.
    if crate::atmos::is_tile_space(world, grid, cell)
        || world
            .get::<crate::atmos::GridAtmosphere>(grid)
            .and_then(|a| a.tile_at(cell))
            .is_some_and(|t| t.airtight.blocked_directions == crate::atmos::grid::ALL_DIRECTIONS)
    {
        return false;
    }
    if blocked_by_solid(world, grid, cell) {
        return false;
    }
    let center = Vec2::new(cell.x as f32 + 0.5, cell.y as f32 + 0.5);
    let Some(at) = world.to_map_coordinates(EntityCoordinates::new(grid, center)) else {
        return false;
    };
    let zones: Vec<(Entity, f32)> = world
        .query::<(Entity, &AntiAnomalyZone)>()
        .iter(world)
        .map(|(e, z)| (e, z.zone_radius))
        .collect();
    !zones.into_iter().any(|(zone, radius)| {
        world.map_coordinates(zone).is_some_and(|z| {
            z.map == at.map && (z.position - at.position).length_squared() < radius * radius
        })
    })
}

/// Поставить в случайную клетку грида (`SpawnOnRandomGridLocation`): 25 попыток, иначе —
/// в начало грида.
pub fn spawn_on_random_grid_location(world: &mut World, grid: Entity, prototype: &str) {
    let tiles = crate::docking::grid_tiles(world, grid);
    let mut target = EntityCoordinates::new(grid, Vec2::ZERO);
    if let (Some(min_x), Some(max_x), Some(min_y), Some(max_y)) = (
        tiles.iter().map(|t| t.x).min(),
        tiles.iter().map(|t| t.x + 1).max(),
        tiles.iter().map(|t| t.y).min(),
        tiles.iter().map(|t| t.y + 1).max(),
    ) {
        // Границы грида, сжатые к центру.
        let scale = world.cvar(&GENERATION_GRID_BOUNDS_SCALE);
        let (cx, cy) = ((min_x + max_x) as f32 / 2.0, (min_y + max_y) as f32 / 2.0);
        let (hw, hh) = (
            (max_x - min_x) as f32 / 2.0 * scale,
            (max_y - min_y) as f32 / 2.0 * scale,
        );
        let (left, right) = ((cx - hw) as i32, (cx + hw) as i32);
        let (bottom, top) = ((cy - hh) as i32, (cy + hh) as i32);
        for _ in 0..25 {
            let (x, y) = {
                let mut random = crate::random::random(world);
                let x = if right > left {
                    random.range(left, right)
                } else {
                    left
                };
                let y = if top > bottom {
                    random.range(bottom, top)
                } else {
                    bottom
                };
                (x, y)
            };
            let cell = TileCoord::new(x, y, 0);
            if !valid_anomaly_tile(world, grid, cell) {
                continue;
            }
            target = EntityCoordinates::new(grid, Vec2::new(x as f32 + 0.5, y as f32 + 0.5));
            break;
        }
    }
    let _ = world.spawn_attached(prototype, target);
}

/// Станция на карте (`GetStationInMap`).
fn station_in_map(world: &mut World, map: Entity) -> Option<Entity> {
    crate::stations::stations(world)
        .into_iter()
        .find(|station| {
            world
                .get::<crate::stations::StationData>(*station)
                .is_some_and(|d| {
                    d.grids.iter().any(|g| {
                        world
                            .get::<Transform>(*g)
                            .and_then(Transform::map)
                            .is_some_and(|m| m == map)
                    })
                })
        })
}

/// Генерация закончилась (`OnGeneratingFinished`).
fn on_generating_finished(world: &mut World, generator: Entity) {
    let Some(component) = world.get::<AnomalyGenerator>(generator).cloned() else {
        return;
    };
    let transform = world.get::<Transform>(generator);
    let map = transform.and_then(Transform::map);
    let own_grid = transform.and_then(Transform::grid);
    let grid = map
        .and_then(|m| station_in_map(world, m))
        .and_then(|s| crate::emergency_shuttle::largest_grid(world, s))
        .or(own_grid);
    let Some(grid) = grid else {
        return;
    };
    spawn_on_random_grid_location(world, grid, &component.spawner_prototype);
    world
        .entity_mut(generator)
        .remove::<GeneratingAnomalyGenerator>();
    astrocore_net::AppearanceWorldExt::set_appearance(world, generator, GENERATING_VISUALS, false);
    if let Some(sound) = &component.generating_finished_sound {
        world.play_entity(sound, generator, None);
    }
    let message = loc(world, "anomaly-generator-announcement", &[]);
    crate::radio::send_radio_message(
        world,
        generator,
        &message,
        &component.science_channel,
        generator,
        true,
    );
}

fn update_generators(world: &mut World, current: f64) {
    let done: Vec<(Entity, Option<SoundStream>)> = world
        .query::<(Entity, &GeneratingAnomalyGenerator, &AnomalyGenerator)>()
        .iter(world)
        .filter(|(_, g, _)| current >= g.end_time)
        .map(|(e, g, _)| (e, g.audio_stream))
        .collect();
    for (generator, stream) in done {
        if let Some(stream) = stream {
            world.stop_net_stream(stream);
        }
        on_generating_finished(world, generator);
    }
}

// Ядра.

/// Цена ядра (`OnGetPrice`): от начальной к конечной по мере распада.
pub fn core_price(core: &AnomalyCore, now: f64) -> f64 {
    let lerp = ((core.decay_moment - now) / core.time_to_decay).clamp(0.0, 1.0);
    core.end_price + (core.start_price - core.end_price) * lerp
}

fn update_cores(world: &mut World, current: f64) {
    let decayed: Vec<Entity> = world
        .query::<(Entity, &AnomalyCore)>()
        .iter(world)
        .filter(|(_, c)| !c.is_decayed && c.decay_moment < current)
        .map(|(e, _)| e)
        .collect();
    for core in decayed {
        astrocore_net::AppearanceWorldExt::set_appearance(
            world,
            core,
            CORE_DECAYING_VISUALS,
            false,
        );
        if let Some(mut c) = world.get_mut::<AnomalyCore>(core) {
            c.is_decayed = true;
        }
    }
}

/// Строка осмотра метателя (`OnCorePoweredExamined`).
pub fn thrower_examine(world: &World, thrower: Entity) -> String {
    let Some(component) = world.get::<CorePoweredThrower>(thrower) else {
        return String::new();
    };
    let core = crate::item_slots::slot_item(world, thrower, &component.core_slot_id)
        .and_then(|item| world.get::<AnomalyCore>(item));
    match core {
        None => loc(world, "anomaly-gorilla-charge-none", &[]),
        Some(core) if core.is_decayed => loc(
            world,
            "anomaly-gorilla-charge-limit",
            &[("count", LocArg::from(core.charge))],
        ),
        Some(_) => loc(world, "anomaly-gorilla-charge-infinite", &[]),
    }
}

// Синхронизатор.

/// Прикрепить ближайшую аномалию (`TryAttachNearbyAnomaly`).
pub fn try_attach_nearby_anomaly(world: &mut World, sync: Entity, user: Option<Entity>) -> bool {
    let Some(component) = world.get::<AnomalySynchronizer>(sync).cloned() else {
        return false;
    };
    let popup = |world: &mut World, text: String| match user {
        Some(user) => world.popup_entity_for(&text, sync, user, PopupType::Small),
        None => world.popup_entity(&text, sync, PopupType::Small),
    };
    if !crate::power::is_powered(world, sync) {
        let machine = LocArg::from(world.entity_arg(sync));
        let text = loc(
            world,
            "base-computer-ui-component-not-powered",
            &[("machine", machine)],
        );
        popup(world, text);
        return false;
    }
    let Some(at) = world.map_coordinates(sync) else {
        return false;
    };
    // Аномалий немного — перебираем все.
    let anomalies: Vec<Entity> = world
        .query_filtered::<Entity, bevy_ecs::query::With<Anomaly>>()
        .iter(world)
        .collect();
    let mut near: Vec<(f32, Entity)> = anomalies
        .into_iter()
        .filter_map(|e| {
            let p = world.map_coordinates(e)?;
            let distance = (p.position - at.position).length();
            (p.map == at.map && distance <= component.attach_range).then_some((distance, e))
        })
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    let Some(&(_, anomaly)) = near.first() else {
        let text = loc(world, "anomaly-sync-no-anomaly", &[]);
        popup(world, text);
        return false;
    };
    connect_to_anomaly(world, sync, anomaly, user);
    true
}

/// Прикрепить (`ConnectToAnomaly`): аномалия — в центр, импульс.
fn connect_to_anomaly(world: &mut World, sync: Entity, anomaly: Entity, _user: Option<Entity>) {
    let Some(component) = world.get::<AnomalySynchronizer>(sync).cloned() else {
        return;
    };
    if component.connected_anomaly == Some(anomaly) {
        return;
    }
    if let Some(mut s) = world.get_mut::<AnomalySynchronizer>(sync) {
        s.connected_anomaly = Some(anomaly);
    }
    if let Some(position) = world.map_coordinates(sync).map(|c| c.position) {
        let _ = world.set_world_position(anomaly, position);
    }
    if component.pulse_on_connect {
        do_anomaly_pulse(world, anomaly);
    }
    let text = loc(world, "anomaly-sync-connected", &[]);
    world.popup_entity(&text, sync, PopupType::Medium);
    world.play_entity(&component.connected_sound, sync, None);
}

/// Отцепить (`DisconnectFromAnomaly`).
pub fn disconnect_from_anomaly(world: &mut World, sync: Entity) {
    let Some(component) = world.get::<AnomalySynchronizer>(sync).cloned() else {
        return;
    };
    let Some(anomaly) = component.connected_anomaly else {
        return;
    };
    if component.pulse_on_disconnect && world.get::<Anomaly>(anomaly).is_some() {
        do_anomaly_pulse(world, anomaly);
    }
    let text = loc(world, "anomaly-sync-disconnected", &[]);
    world.popup_entity(&text, sync, PopupType::Large);
    world.play_entity(&component.disconnected_sound, sync, None);
    if let Some(mut s) = world.get_mut::<AnomalySynchronizer>(sync) {
        s.connected_anomaly = None;
    }
}

fn synchronizers_of(world: &mut World, anomaly: Entity) -> Vec<(Entity, AnomalySynchronizer)> {
    world
        .query::<(Entity, &AnomalySynchronizer)>()
        .iter(world)
        .filter(|(_, s)| s.connected_anomaly == Some(anomaly))
        .map(|(e, s)| (e, s.clone()))
        .collect()
}

fn update_synchronizers(world: &mut World, current: f64) {
    let due: Vec<(Entity, AnomalySynchronizer)> = world
        .query::<(Entity, &AnomalySynchronizer)>()
        .iter(world)
        .filter(|(_, s)| s.connected_anomaly.is_some() && current >= s.next_check_time)
        .map(|(e, s)| (e, s.clone()))
        .collect();
    for (sync, component) in due {
        if let Some(mut s) = world.get_mut::<AnomalySynchronizer>(sync) {
            s.next_check_time += component.check_frequency;
        }
        let anomaly = component.connected_anomaly.expect("отобрано");
        if world
            .get::<MetaData>(anomaly)
            .is_none_or(|m| m.stage >= LifeStage::Terminating)
        {
            disconnect_from_anomaly(world, sync);
            continue;
        }
        let (Some(a), Some(s)) = (world.map_coordinates(anomaly), world.map_coordinates(sync))
        else {
            continue;
        };
        if a.map != s.map || (a.position - s.position).length() > component.attach_range {
            disconnect_from_anomaly(world, sync);
        }
    }
}

fn update(world: &mut World) {
    let current = now(world);
    update_generators(world, current);
    update_vessels(world, current);
    update_cores(world, current);
    update_synchronizers(world, current);
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<AnomalyVessel>();
    world.register_data_component::<AnomalyGenerator>();
    world.register_data_component::<AntiAnomalyZone>();
    world.register_data_component::<AnomalyCore>();
    world.register_data_component::<CorePoweredThrower>();
    world.register_data_component::<AnomalySynchronizer>();
    world.register_ui_message::<AnomalyGeneratorGenerate>();
    world.subscribe::<CorePoweredThrower, Examined>(|world, thrower, event| {
        if event.is_in_details_range {
            let text = thrower_examine(world, thrower);
            event.push_markup(text, 0);
        }
    });
    world.subscribe::<AnomalySynchronizer, Examined>(|world, sync, event| {
        let key = if world
            .get::<AnomalySynchronizer>(sync)
            .is_some_and(|s| s.connected_anomaly.is_some())
        {
            "anomaly-sync-examine-connected"
        } else {
            "anomaly-sync-examine-not-connected"
        };
        let text = loc(world, key, &[]);
        event.push_markup(text, 0);
    });
    if !side.is_server() {
        return;
    }
    world.register_cvar(&GENERATION_GRID_BOUNDS_SCALE);
    // Сосуд.
    world.subscribe::<AnomalyVessel, astrocore_ecs::ComponentShutdown>(|world, vessel, _| {
        if let Some(anomaly) = world.get::<AnomalyVessel>(vessel).and_then(|v| v.anomaly)
            && let Some(mut a) = world.get_mut::<Anomaly>(anomaly)
        {
            a.connected_vessel = None;
        }
    });
    world.subscribe::<AnomalyVessel, MapInit>(|world, vessel, _| {
        update_vessel_appearance(world, vessel)
    });
    world.subscribe::<AnomalyVessel, InteractUsing>(on_vessel_interact_using);
    world.subscribe::<AnomalyVessel, Examined>(|world, vessel, event| {
        if !event.is_in_details_range {
            return;
        }
        let key = if world
            .get::<AnomalyVessel>(vessel)
            .is_some_and(|v| v.anomaly.is_some())
        {
            "anomaly-vessel-component-assigned"
        } else {
            "anomaly-vessel-component-not-assigned"
        };
        let text = loc(world, key, &[]);
        event.push_markup(text, 0);
    });
    world.subscribe::<AnomalyVessel, ResearchServerGetPointsPerSecond>(|world, vessel, event| {
        let Some(component) = world.get::<AnomalyVessel>(vessel).cloned() else {
            return;
        };
        if !crate::power::is_powered(world, vessel) {
            return;
        }
        let Some(anomaly) = component.anomaly.and_then(|a| world.get::<Anomaly>(a)) else {
            return;
        };
        event.points +=
            (anomaly_point_value(world, anomaly) as f32 * component.point_multiplier) as i32;
    });
    world.subscribe_broadcast::<AnomalyShutdown>(on_vessel_anomaly_shutdown);
    world.subscribe_broadcast::<AnomalyStabilityChanged>(|world, event| {
        let vessels: Vec<Entity> = world
            .query::<(Entity, &AnomalyVessel)>()
            .iter(world)
            .filter(|(_, v)| v.anomaly == Some(event.anomaly))
            .map(|(e, _)| e)
            .collect();
        for vessel in vessels {
            update_vessel_appearance(world, vessel);
        }
    });
    // Генератор.
    world.subscribe::<AnomalyGenerator, PowerChanged>(|world, generator, event| {
        let powered = event.powered;
        set_ambience(world, generator, powered);
    });
    world.subscribe::<AnomalyGenerator, BoundUiOpened>(|world, generator, _| {
        update_generator_ui(world, generator)
    });
    world.subscribe::<AnomalyGenerator, MaterialAmountChanged>(|world, generator, _| {
        update_generator_ui(world, generator)
    });
    world.subscribe::<AnomalyGenerator, BoundUiMessage<AnomalyGeneratorGenerate>>(
        |world, generator, _| try_generator_create_anomaly(world, generator),
    );
    // Ядра.
    world.subscribe::<AnomalyCore, MapInit>(|world, core, _| {
        let current = now(world);
        if let Some(mut c) = world.get_mut::<AnomalyCore>(core) {
            c.decay_moment = current + c.time_to_decay;
        }
    });
    world.subscribe::<AnomalyCore, PriceCalculation>(|world, core, event| {
        let current = now(world);
        if let Some(c) = world.get::<AnomalyCore>(core) {
            event.price = core_price(c, current);
        }
    });
    // Синхронизатор.
    world.subscribe::<AnomalySynchronizer, InteractHand>(|world, sync, event| {
        let user = event.user;
        try_attach_nearby_anomaly(world, sync, Some(user));
    });
    world.subscribe::<AnomalySynchronizer, PowerChanged>(|world, sync, event| {
        if !event.powered {
            disconnect_from_anomaly(world, sync);
        }
    });
    world.subscribe::<AnomalySynchronizer, GetVerbs>(|world, sync, event| {
        if event.kind != VerbKind::Interaction
            || !event.can_access
            || !event.can_interact
            || world.get::<crate::hands::Hands>(event.user).is_none()
        {
            return;
        }
        let user = event.user;
        let connected = world
            .get::<AnomalySynchronizer>(sync)
            .is_some_and(|s| s.connected_anomaly.is_some());
        let key = if connected {
            "anomaly-sync-disconnect-verb-text"
        } else {
            "anomaly-sync-connect-verb-text"
        };
        let text = loc(world, key, &[]);
        let verb = Verb::new(VerbKind::Interaction, text, move |world| {
            if connected {
                disconnect_from_anomaly(world, sync);
            } else {
                try_attach_nearby_anomaly(world, sync, Some(user));
            }
        });
        event.verbs.push(verb);
    });
    world.subscribe_broadcast::<AnomalyPulse>(|world, event| {
        for (sync, component) in synchronizers_of(world, event.anomaly) {
            if crate::power::is_powered(world, sync) {
                crate::device_linking::invoke_port(world, sync, &component.pulse_port);
            }
        }
    });
    world.subscribe_broadcast::<AnomalySeverityChanged>(|world, event| {
        let severity = event.severity;
        for (sync, component) in synchronizers_of(world, event.anomaly) {
            // Сигнал — в начале роста, а не по событию сверхкритичности.
            if crate::power::is_powered(world, sync) && severity >= 1.0 {
                crate::device_linking::invoke_port(world, sync, &component.supercrit_port);
            }
        }
    });
    world.subscribe_broadcast::<AnomalyStabilityChanged>(|world, event| {
        let Some(anomaly) = world.get::<Anomaly>(event.anomaly).cloned() else {
            return;
        };
        let stability = event.stability;
        for (sync, component) in synchronizers_of(world, event.anomaly) {
            if !crate::power::is_powered(world, sync) {
                continue;
            }
            let port = if stability < anomaly.decay_threshold {
                &component.decaying_port
            } else if stability > anomaly.growth_threshold {
                &component.growing_port
            } else {
                &component.stabilize_port
            };
            crate::device_linking::invoke_port(world, sync, port);
        }
    });
    world.add_game_systems(Update, update);
}

#[cfg(test)]
mod tests;
