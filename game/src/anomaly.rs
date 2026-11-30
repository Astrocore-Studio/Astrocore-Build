//! Аномалии: устойчивость, сила и здоровье в пределах 0–1. При появлении — случайные
//! устойчивость и сила, перетасовка частиц (опасная, дестабилизирующая, ослабляющая,
//! превращающая — по одной из δ, ε, ζ, σ), непрерывность и поведение по весам
//! `AnomalyBehaviorList` (поведение меняет частоту и силу импульсов, чувствительность к
//! частицам, выработку очков и добавляет свои компоненты). Импульс — по таймеру (длиннее при
//! высокой устойчивости, первый втрое длиннее): выше порога роста сила растёт, устойчивость
//! случайно меняется на долю силы, звук и вид «импульс» на 5 с, событие импульса для
//! эффектов. Сила 1 — сверхкритичность: через 10 с событие сверхкритичности, ядро и
//! исчезновение; ниже порога распада здоровье тает, на нуле аномалия распадается в инертное
//! ядро. Частицы при попадании меняют параметры по своему типу (с разбросом 0,8–1,2 и
//! чувствительностью), превращающая может сменить поведение. Сканер аномалий за 5 с снимает
//! данные: сила, устойчивость, выработка очков, частицы, поведение (тайные — скрыты), время до
//! импульса; вид сканера следует за аномалией. Команды `pulseanomaly`, `supercriticalanomaly`.
//! Образец — `SharedAnomalySystem`, `AnomalySystem` (сервер, `Commands`, клиент),
//! `AnomalyComponent`, `AnomalyPulsingComponent`, `AnomalySupercriticalComponent`,
//! `AnomalousParticleComponent`, `AnomalyBehaviorPrototype`, `SharedAnomaly`,
//! `SharedAnomalyScannerSystem`, `AnomalyScannerSystem`, `AnomalyScannerComponent`,
//! `SecretDataAnomalySystem`, `SecretDataAnomalyComponent` SS14 @ 2f4a2aad.
//!
//! Как в SS14: при сверхкритичности и удалении событие завершения поднимается дважды (при
//! завершении и при снятии компонента); порог распада читается из поля `decayhreshold` (с
//! опечаткой). Нет пока: оборудования (сосуды, генератор, ядра, синхронизатор) и эффектов
//! импульсов — следующими шагами; парения спрайта (`FloatingVisualizer`) и экрана сканера на
//! клиенте — с визуальными эффектами (7.9).

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_console::{ConsoleCommand, ConsoleShell, ConsoleWorldExt};
use astrocore_data::DataNode;
use astrocore_ecs::{
    ComponentShutdown, EventWorldExt, GameTime, GameWorldExt, LifeStage, LifecycleWorldExt,
    MapInit, MetaData, RegistryWorldExt, Update,
};
use astrocore_loc::LocArg;
use astrocore_map::{MapGrid, TileCoord, Transform, TransformWorldExt};
use astrocore_math::Vec2;
use astrocore_net::{AppearanceWorldExt, NetEntities, NetEntity, NetRegistryWorldExt};
use astrocore_physics::StartCollide;
use astrocore_prototypes::Prototypes;
use astrocore_ui::{BoundUiOpened, UiWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::do_after::{DoAfterArgs, DoAfterDone, DoAfterWorldExt};
use crate::examine::loc;
use crate::interaction::AfterInteract;
use crate::popups::{PopupType, PopupWorldExt};

/// Вид: импульс (`AnomalyVisuals.IsPulsing`).
pub const IS_PULSING_VISUALS: &str = "enum.AnomalyVisuals.IsPulsing";
/// Вид: сверхкритичность (`AnomalyVisuals.Supercritical`).
pub const SUPERCRITICAL_VISUALS: &str = "enum.AnomalyVisuals.Supercritical";
/// Слои аномалии (`AnomalyVisualLayers`).
pub const BASE_LAYER: &str = "enum.AnomalyVisualLayers.Base";
pub const ANIMATED_LAYER: &str = "enum.AnomalyVisualLayers.Animated";
/// Ключ окна сканера (`AnomalyScannerUiKey.Key`).
pub const SCANNER_UI_KEY: &str = "enum.AnomalyScannerUiKey.Key";
/// Вид сканера (`AnomalyScannerVisuals`).
pub const SCANNER_HAS_ANOMALY: &str = "enum.AnomalyScannerVisuals.HasAnomaly";
pub const SCANNER_STABILITY: &str = "enum.AnomalyScannerVisuals.AnomalyStability";
pub const SCANNER_SEVERITY: &str = "enum.AnomalyScannerVisuals.AnomalySeverity";
pub const SCANNER_NEXT_PULSE: &str = "enum.AnomalyScannerVisuals.AnomalyNextPulse";
pub const SCANNER_SUPERCRITICAL: &str = "enum.AnomalyScannerVisuals.AnomalyIsSupercritical";
/// Разброс действия частиц (`MinParticleVariation`, `MaxParticleVariation`).
pub const MIN_PARTICLE_VARIATION: f32 = 0.8;
pub const MAX_PARTICLE_VARIATION: f32 = 1.2;
/// Веса поведений (`WeightListProto`).
const BEHAVIOR_WEIGHTS: &str = "AnomalyBehaviorList";
const BEHAVIOR_KIND: &str = "anomalyBehavior";

/// Тип частиц (`AnomalousParticleType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AnomalousParticleType {
    #[default]
    Delta,
    Epsilon,
    Zeta,
    Sigma,
    Default,
}

impl AnomalousParticleType {
    /// Название (`GetParticleLocale`).
    pub fn locale(self) -> &'static str {
        match self {
            Self::Delta => "anomaly-particles-delta",
            Self::Epsilon => "anomaly-particles-epsilon",
            Self::Zeta => "anomaly-particles-zeta",
            Self::Sigma | Self::Default => "anomaly-particles-sigma",
        }
    }
}

/// Вид устойчивости (`AnomalyStabilityVisuals`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnomalyStabilityVisuals {
    Stable,
    Decaying,
    Growing,
}

impl AnomalyStabilityVisuals {
    pub fn name(self) -> &'static str {
        match self {
            Self::Stable => "Stable",
            Self::Decaying => "Decaying",
            Self::Growing => "Growing",
        }
    }
}

/// Пара чисел из `"x, y"` (`Vector2`).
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

fn decay_threshold() -> f32 {
    0.15
}
fn health_change() -> f32 {
    -0.01
}
fn half() -> f32 {
    0.5
}
fn growth_coefficient() -> f32 {
    0.07
}
fn two_minutes() -> f64 {
    120.0
}
fn four_minutes() -> f64 {
    240.0
}
fn tenth() -> f32 {
    0.1
}
fn pulse_stability_variation() -> (f32, f32) {
    (-0.1, 0.15)
}
fn pulse_sound() -> Option<SoundSpecifier> {
    Some(SoundSpecifier::collection("RadiationPulse"))
}
fn explosion_sound() -> Option<SoundSpecifier> {
    Some(SoundSpecifier::collection("Explosion"))
}
fn ten_seconds() -> f64 {
    10.0
}
fn initial_stability() -> (f32, f32) {
    (0.4, 0.6)
}
fn initial_severity() -> (f32, f32) {
    (0.1, 0.5)
}
fn ten() -> i32 {
    10
}
fn seventy() -> i32 {
    70
}
fn one_and_half() -> f32 {
    1.5
}
fn one() -> f32 {
    1.0
}
fn two() -> f32 {
    2.0
}
fn yes() -> bool {
    true
}
fn three() -> f32 {
    3.0
}
fn projectile() -> String {
    "projectile".into()
}
fn severity_per_hit() -> f32 {
    0.025
}
fn stability_per_hit() -> f32 {
    0.04
}
fn health_per_weakening() -> f32 {
    -0.05
}
fn stability_per_weakening() -> f32 {
    -0.1
}
fn five() -> f64 {
    5.0
}
fn beep() -> Option<SoundSpecifier> {
    Some(SoundSpecifier::path("/Audio/Items/beep.ogg"))
}
fn doafter_examine() -> String {
    "anomaly-scanner-doafter-examine".into()
}

/// Аномалия (`AnomalyComponent`). Времена — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Anomaly {
    #[serde(skip)]
    pub stability: f32,
    #[serde(skip)]
    pub severity: f32,
    #[serde(skip, default = "one")]
    pub health: f32,
    /// Как в SS14 — с опечаткой.
    #[serde(default = "decay_threshold", rename = "decayhreshold")]
    pub decay_threshold: f32,
    #[serde(default = "health_change")]
    pub health_change_per_second: f32,
    #[serde(default = "half")]
    pub growth_threshold: f32,
    #[serde(default = "growth_coefficient")]
    pub severity_growth_coefficient: f32,
    #[serde(default)]
    pub next_pulse_time: f64,
    #[serde(
        default = "two_minutes",
        deserialize_with = "crate::signal_timer::seconds"
    )]
    pub min_pulse_length: f64,
    #[serde(
        default = "four_minutes",
        deserialize_with = "crate::signal_timer::seconds"
    )]
    pub max_pulse_length: f64,
    #[serde(default = "tenth")]
    pub pulse_variation: f32,
    #[serde(default = "pulse_stability_variation", with = "pair")]
    pub pulse_stability_variation: (f32, f32),
    #[serde(default = "pulse_sound")]
    pub pulse_sound: Option<SoundSpecifier>,
    #[serde(default = "explosion_sound")]
    pub supercritical_sound: Option<SoundSpecifier>,
    #[serde(default)]
    pub supercritical_sound_at_animation_start: Option<SoundSpecifier>,
    #[serde(
        default = "ten_seconds",
        deserialize_with = "crate::signal_timer::seconds"
    )]
    pub supercritical_duration: f64,
    #[serde(default = "initial_stability", with = "pair")]
    pub initial_stability_range: (f32, f32),
    #[serde(default = "initial_severity", with = "pair")]
    pub initial_severity_range: (f32, f32),
    #[serde(default)]
    pub severity_particle_type: AnomalousParticleType,
    #[serde(default)]
    pub destabilizing_particle_type: AnomalousParticleType,
    #[serde(default)]
    pub weakening_particle_type: AnomalousParticleType,
    #[serde(default)]
    pub transformation_particle_type: AnomalousParticleType,
    #[serde(skip)]
    pub connected_vessel: Option<Entity>,
    #[serde(default = "ten")]
    pub min_points_per_second: i32,
    #[serde(default = "seventy")]
    pub max_points_per_second: i32,
    #[serde(default = "one_and_half")]
    pub growing_point_multiplier: f32,
    #[serde(default)]
    pub core_prototype: Option<String>,
    #[serde(default)]
    pub core_inert_prototype: Option<String>,
    #[serde(default)]
    pub current_behavior: Option<String>,
    #[serde(default)]
    pub continuity: f32,
    #[serde(default = "tenth", rename = "minContituty")]
    pub min_continuity: f32,
    #[serde(default = "one", rename = "maxContituty")]
    pub max_continuity: f32,
    #[serde(default = "two")]
    pub animation_time: f32,
    #[serde(default, rename = "offset", with = "pair")]
    pub floating_offset: (f32, f32),
    #[serde(default = "yes")]
    pub delete_entity: bool,
}

/// Идёт импульс (`AnomalyPulsingComponent`). Секунды.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct AnomalyPulsing {
    pub end_time: f64,
    pub pulse_duration: f64,
}

/// Аномалия идёт к сверхкритичности (`AnomalySupercriticalComponent`). Сетевой.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnomalySupercritical {
    #[serde(default)]
    pub end_time: f64,
    #[serde(default = "three")]
    pub max_scale_amount: f32,
}

/// Частица аномалий (`AnomalousParticleComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnomalousParticle {
    pub particle_type: AnomalousParticleType,
    #[serde(default = "projectile")]
    pub fixture_id: String,
    #[serde(default = "severity_per_hit")]
    pub severity_per_severity_hit: f32,
    #[serde(default = "stability_per_hit")]
    pub stability_per_destabilizing_hit: f32,
    #[serde(default = "health_per_weakening")]
    pub health_per_weakeninge_hit: f32,
    #[serde(default = "stability_per_weakening")]
    pub stability_per_weakeninge_hit: f32,
    /// Как в SS14 — `destabilzingOverride`.
    #[serde(default)]
    pub destabilzing_override: bool,
    #[serde(default)]
    pub weakening_override: bool,
    #[serde(default)]
    pub severity_override: bool,
    #[serde(default)]
    pub transmutation_override: bool,
}

/// Тайные данные аномалии (`AnomalySecretData`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AnomalySecretData {
    Severity,
    Stability,
    OutputPoint,
    ParticleDanger,
    ParticleUnstable,
    ParticleContainment,
    ParticleTransformation,
    Behavior,
    Default,
}

const ALL_SECRETS: [AnomalySecretData; 9] = [
    AnomalySecretData::Severity,
    AnomalySecretData::Stability,
    AnomalySecretData::OutputPoint,
    AnomalySecretData::ParticleDanger,
    AnomalySecretData::ParticleUnstable,
    AnomalySecretData::ParticleContainment,
    AnomalySecretData::ParticleTransformation,
    AnomalySecretData::Behavior,
    AnomalySecretData::Default,
];

/// Тайные данные (`SecretDataAnomalyComponent`).
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecretDataAnomaly {
    #[serde(default)]
    pub random_start_secret_min: i32,
    #[serde(default)]
    pub random_start_secret_max: i32,
    #[serde(default)]
    pub secret: Vec<AnomalySecretData>,
}

/// Сканер аномалий (`AnomalyScannerComponent`). Секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnomalyScanner {
    #[serde(skip)]
    pub scanned_anomaly: Option<Entity>,
    #[serde(default = "five")]
    pub scan_do_after_duration: f64,
    #[serde(default = "beep")]
    pub complete_sound: Option<SoundSpecifier>,
    #[serde(default)]
    pub ignore_secret: bool,
    #[serde(default = "doafter_examine")]
    pub do_after_examine_text: String,
}

/// Поведение аномалии (`AnomalyBehaviorPrototype`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AnomalyBehavior {
    pub id: String,
    pub description: String,
    pub earn_point_modifier: f32,
    pub pulse_frequency_modifier: f32,
    pub pulse_power_modifier: f32,
    pub particle_sensivity: f32,
    /// Записи компонентов с ключом `type`.
    pub components: Vec<DataNode>,
}

/// Поведение по имени.
pub fn behavior(world: &World, id: &str) -> Option<AnomalyBehavior> {
    let node = world
        .get_resource::<Prototypes>()?
        .resolved_node(BEHAVIOR_KIND, id)?;
    let number = |key: &str| {
        node.get(key)
            .and_then(DataNode::as_str)
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(1.0)
    };
    Some(AnomalyBehavior {
        id: id.to_owned(),
        description: node
            .get("description")
            .and_then(DataNode::as_str)
            .unwrap_or_default()
            .to_owned(),
        earn_point_modifier: number("earnPointModifier"),
        pulse_frequency_modifier: number("pulseFrequencyModifier"),
        pulse_power_modifier: number("pulsePowerModifier"),
        particle_sensivity: number("particleSensivity"),
        components: node
            .get("components")
            .and_then(DataNode::as_seq)
            .map(<[DataNode]>::to_vec)
            .unwrap_or_default(),
    })
}

// События (на аномалии и широковещательно).

/// Импульс (`AnomalyPulseEvent`).
#[derive(Debug, Clone, Copy)]
pub struct AnomalyPulse {
    pub anomaly: Entity,
    pub stability: f32,
    pub severity: f32,
    pub power_modifier: f32,
}

/// Сверхкритичность (`AnomalySupercriticalEvent`).
#[derive(Debug, Clone, Copy)]
pub struct AnomalySupercriticalEvent {
    pub anomaly: Entity,
    pub power_modifier: f32,
}

/// Аномалия завершилась (`AnomalyShutdownEvent`).
#[derive(Debug, Clone, Copy)]
pub struct AnomalyShutdown {
    pub anomaly: Entity,
    pub supercritical: bool,
}

/// Сила изменилась (`AnomalySeverityChangedEvent`).
#[derive(Debug, Clone, Copy)]
pub struct AnomalySeverityChanged {
    pub anomaly: Entity,
    pub stability: f32,
    pub severity: f32,
}

/// Устойчивость изменилась (`AnomalyStabilityChangedEvent`).
#[derive(Debug, Clone, Copy)]
pub struct AnomalyStabilityChanged {
    pub anomaly: Entity,
    pub stability: f32,
    pub severity: f32,
}

/// Здоровье изменилось (`AnomalyHealthChangedEvent`).
#[derive(Debug, Clone, Copy)]
pub struct AnomalyHealthChanged {
    pub anomaly: Entity,
    pub health: f32,
}

/// Поведение сменилось (`AnomalyBehaviorChangedEvent`).
#[derive(Debug, Clone)]
pub struct AnomalyBehaviorChanged {
    pub anomaly: Entity,
    pub old: Option<String>,
    pub new: Option<String>,
}

/// Частица попала (`AnomalyAffectedByParticleEvent`). На аномалии.
#[derive(Debug, Clone, Copy)]
pub struct AnomalyAffectedByParticle {
    pub anomaly: Entity,
    pub particle: Entity,
}

fn raise_both<E: 'static>(world: &mut World, entity: Entity, event: &mut E) {
    world.raise(entity, event);
    world.raise_broadcast(event);
}

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

fn random_range(world: &mut World, min: f32, max: f32) -> f32 {
    crate::random::random(world).next_f32_range(min, max)
}

fn log(world: &mut World, impact: LogImpact, text: &str) {
    add_admin_log(world, LogType::Anomaly, impact, text, &[], &[]);
}

fn name(world: &World, entity: Entity) -> String {
    astrocore_loc::EntityNameWorldExt::entity_name(world, entity)
}

fn power_modifier(world: &World, anomaly: &Anomaly) -> f32 {
    anomaly
        .current_behavior
        .as_deref()
        .and_then(|b| behavior(world, b))
        .map_or(1.0, |b| b.pulse_power_modifier)
}

/// Длина цикла импульса (`GetPulseLength`): длиннее при высокой устойчивости.
pub fn pulse_length(world: &World, anomaly: &Anomaly) -> f64 {
    let modifier =
        ((anomaly.stability - anomaly.growth_threshold) / anomaly.growth_threshold).clamp(0.0, 1.0);
    let mut length = (anomaly.max_pulse_length - anomaly.min_pulse_length) * f64::from(modifier)
        + anomaly.min_pulse_length;
    if let Some(behavior) = anomaly
        .current_behavior
        .as_deref()
        .and_then(|b| behavior(world, b))
    {
        length *= f64::from(behavior.pulse_frequency_modifier);
    }
    length
}

/// Прирост силы от роста (`GetSeverityIncreaseFromGrowth`).
fn severity_increase_from_growth(anomaly: &Anomaly) -> f32 {
    let score = 1.0 + (anomaly.stability - anomaly.growth_threshold).max(0.0) * 10.0;
    score * anomaly.severity_growth_coefficient
}

/// Новый срок импульса (`RefreshPulseTimer`).
pub fn refresh_pulse_timer(world: &mut World, entity: Entity) {
    let Some(anomaly) = world.get::<Anomaly>(entity).cloned() else {
        return;
    };
    let variation = random_range(world, -anomaly.pulse_variation, anomaly.pulse_variation) + 1.0;
    let next = now(world) + pulse_length(world, &anomaly) * f64::from(variation);
    if let Some(mut a) = world.get_mut::<Anomaly>(entity) {
        a.next_pulse_time = next;
    }
}

/// Импульс (`DoAnomalyPulse`).
pub fn do_anomaly_pulse(world: &mut World, entity: Entity) {
    if world.get::<Anomaly>(entity).is_none() {
        return;
    }
    refresh_pulse_timer(world, entity);
    let anomaly = world.get::<Anomaly>(entity).cloned().expect("проверено");
    // Выше порога роста — сначала растёт.
    if anomaly.stability > anomaly.growth_threshold {
        change_anomaly_severity(world, entity, severity_increase_from_growth(&anomaly));
    }
    let Some(anomaly) = world.get::<Anomaly>(entity).cloned() else {
        return;
    };
    let min = anomaly.pulse_stability_variation.0 * anomaly.severity;
    let max = anomaly.pulse_stability_variation.1 * anomaly.severity;
    let stability = random_range(world, min, max);
    change_anomaly_stability(world, entity, stability);
    let Some(anomaly) = world.get::<Anomaly>(entity).cloned() else {
        return;
    };
    let text = format!(
        "Anomaly {} pulsed with severity {}.",
        name(world, entity),
        anomaly.severity
    );
    log(world, LogImpact::Medium, &text);
    if let Some(sound) = &anomaly.pulse_sound {
        world.play_entity(sound, entity, None);
    }
    let pulse_duration = 5.0;
    let end_time = now(world) + pulse_duration;
    world.entity_mut(entity).insert(AnomalyPulsing {
        end_time,
        pulse_duration,
    });
    world.set_appearance(entity, IS_PULSING_VISUALS, true);
    let mut event = AnomalyPulse {
        anomaly: entity,
        stability: anomaly.stability,
        severity: anomaly.severity,
        power_modifier: power_modifier(world, &anomaly),
    };
    raise_both(world, entity, &mut event);
}

/// Начать сверхкритичность (`StartSupercriticalEvent`).
pub fn start_supercritical_event(world: &mut World, entity: Entity) {
    if world.get::<AnomalySupercritical>(entity).is_some() {
        return;
    }
    let Some(anomaly) = world.get::<Anomaly>(entity).cloned() else {
        return;
    };
    let text = format!("Anomaly {} began to go supercritical.", name(world, entity));
    log(world, LogImpact::High, &text);
    if let Some(sound) = &anomaly.supercritical_sound_at_animation_start {
        world.play_entity(sound, entity, None);
    }
    let end_time = now(world) + anomaly.supercritical_duration;
    world.entity_mut(entity).insert(AnomalySupercritical {
        end_time,
        max_scale_amount: 3.0,
    });
    world.set_appearance(entity, SUPERCRITICAL_VISUALS, true);
    set_scanner_supercritical(world, entity, true);
}

/// Сверхкритичность наступила (`DoAnomalySupercriticalEvent`).
pub fn do_anomaly_supercritical_event(world: &mut World, entity: Entity) {
    let Some(anomaly) = world.get::<Anomaly>(entity).cloned() else {
        return;
    };
    if let Some(sound) = &anomaly.supercritical_sound
        && let Some(at) = world.map_coordinates(entity)
    {
        world.play_at(sound, at, None);
    }
    let mut event = AnomalySupercriticalEvent {
        anomaly: entity,
        power_modifier: power_modifier(world, &anomaly),
    };
    raise_both(world, entity, &mut event);
    end_anomaly(world, entity, true, true, true);
}

fn terminating(world: &World, entity: Entity) -> bool {
    world
        .get::<MetaData>(entity)
        .is_none_or(|m| m.stage >= LifeStage::Terminating)
}

/// Завершить аномалию (`EndAnomaly`): ядро и исчезновение.
pub fn end_anomaly(
    world: &mut World,
    entity: Entity,
    supercritical: bool,
    spawn_core: bool,
    logged: bool,
) {
    if logged {
        let text = format!(
            "Anomaly {} {}.",
            name(world, entity),
            if supercritical {
                "went supercritical"
            } else {
                "decayed"
            }
        );
        let impact = if supercritical {
            LogImpact::High
        } else {
            LogImpact::Low
        };
        log(world, impact, &text);
    }
    let Some(anomaly) = world.get::<Anomaly>(entity).cloned() else {
        return;
    };
    let mut event = AnomalyShutdown {
        anomaly: entity,
        supercritical,
    };
    raise_both(world, entity, &mut event);
    if terminating(world, entity) {
        return;
    }
    if spawn_core {
        let core = if supercritical {
            &anomaly.core_prototype
        } else {
            &anomaly.core_inert_prototype
        };
        if let Some(core) = core {
            crate::entity_effects::spawn_next_to(world, core, entity);
        }
    }
    if anomaly.delete_entity {
        world.queue_delete(entity);
    } else {
        world.entity_mut(entity).remove::<AnomalySupercritical>();
    }
}

/// Изменить устойчивость (`ChangeAnomalyStability`).
pub fn change_anomaly_stability(world: &mut World, entity: Entity, change: f32) {
    let Some(mut anomaly) = world.get_mut::<Anomaly>(entity) else {
        return;
    };
    anomaly.stability = (anomaly.stability + change).clamp(0.0, 1.0);
    let (stability, severity) = (anomaly.stability, anomaly.severity);
    let mut event = AnomalyStabilityChanged {
        anomaly: entity,
        stability,
        severity,
    };
    raise_both(world, entity, &mut event);
}

/// Изменить силу (`ChangeAnomalySeverity`): единица — сверхкритичность.
pub fn change_anomaly_severity(world: &mut World, entity: Entity, change: f32) {
    let Some(value) = world.get::<Anomaly>(entity).map(|a| a.severity + change) else {
        return;
    };
    if value >= 1.0 {
        start_supercritical_event(world, entity);
    }
    let Some(mut anomaly) = world.get_mut::<Anomaly>(entity) else {
        return;
    };
    anomaly.severity = value.clamp(0.0, 1.0);
    let (stability, severity) = (anomaly.stability, anomaly.severity);
    let mut event = AnomalySeverityChanged {
        anomaly: entity,
        stability,
        severity,
    };
    raise_both(world, entity, &mut event);
}

/// Изменить здоровье (`ChangeAnomalyHealth`): ниже нуля — распад.
pub fn change_anomaly_health(world: &mut World, entity: Entity, change: f32) {
    let Some(value) = world.get::<Anomaly>(entity).map(|a| a.health + change) else {
        return;
    };
    if value < 0.0 {
        end_anomaly(world, entity, false, true, true);
        return;
    }
    if let Some(mut anomaly) = world.get_mut::<Anomaly>(entity) {
        anomaly.health = value.clamp(0.0, 1.0);
    }
    let mut event = AnomalyHealthChanged {
        anomaly: entity,
        health: value.clamp(0.0, 1.0),
    };
    raise_both(world, entity, &mut event);
}

/// Вид устойчивости (`TryGetStabilityVisual`).
pub fn stability_visual(anomaly: &Anomaly) -> AnomalyStabilityVisuals {
    if anomaly.stability <= anomaly.decay_threshold {
        AnomalyStabilityVisuals::Decaying
    } else if anomaly.stability >= anomaly.growth_threshold {
        AnomalyStabilityVisuals::Growing
    } else {
        AnomalyStabilityVisuals::Stable
    }
}

/// Очки в секунду (`GetAnomalyPointValue`).
pub fn anomaly_point_value(world: &World, anomaly: &Anomaly) -> i32 {
    let mut multiplier = 1.0f32;
    if anomaly.stability > anomaly.growth_threshold {
        multiplier = anomaly.growing_point_multiplier;
    }
    // Штраф до половины по здоровью.
    multiplier *= 1.5f32.powf(anomaly.health) - 0.5;
    if let Some(behavior) = anomaly
        .current_behavior
        .as_deref()
        .and_then(|b| behavior(world, b))
    {
        multiplier *= behavior.earn_point_modifier;
    }
    let severity_value = 1.0 / (1.0 + std::f32::consts::E.powf(-7.0 * (anomaly.severity - 0.5)));
    ((anomaly.max_points_per_second - anomaly.min_points_per_second) as f32
        * severity_value
        * multiplier) as i32
        + anomaly.min_points_per_second
}

/// Где появляться порождениям аномалии (`AnomalySpawnSettings`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnomalySpawnSettings {
    #[serde(default)]
    pub can_spawn_on_entities: bool,
    #[serde(default)]
    pub min_amount: i32,
    #[serde(default = "one_amount")]
    pub max_amount: i32,
    #[serde(default)]
    pub min_range: f32,
    #[serde(default = "one")]
    pub max_range: f32,
    #[serde(default)]
    pub spawn_on_pulse: bool,
    #[serde(default)]
    pub spawn_on_super_critical: bool,
    #[serde(default)]
    pub spawn_on_shutdown: bool,
    #[serde(default)]
    pub spawn_on_stability_changed: bool,
    #[serde(default)]
    pub spawn_on_severity_changed: bool,
}

fn one_amount() -> i32 {
    1
}

impl Default for AnomalySpawnSettings {
    fn default() -> Self {
        Self {
            can_spawn_on_entities: false,
            min_amount: 0,
            max_amount: 1,
            min_range: 0.0,
            max_range: 1.0,
            spawn_on_pulse: false,
            spawn_on_super_critical: false,
            spawn_on_shutdown: false,
            spawn_on_stability_changed: false,
            spawn_on_severity_changed: false,
        }
    }
}

/// Клетки для порождений (`GetSpawningPoints`): число — от силы, устойчивости и мощности;
/// клетки — непустые в кольце между радиусами, без твёрдых тел, если нельзя на сущностях.
/// Как в SS14: расстояние считается от угла клетки, а не от центра.
pub fn spawning_points(
    world: &mut World,
    entity: Entity,
    stability: f32,
    severity: f32,
    settings: &AnomalySpawnSettings,
    power_modifier: f32,
) -> Option<(Entity, Vec<TileCoord>)> {
    let grid = world.get::<Transform>(entity)?.grid()?;
    let map_grid = world.get::<MapGrid>(grid)?;
    let lerp = severity * stability * power_modifier;
    let amount = (settings.min_amount as f32
        + (settings.max_amount - settings.min_amount) as f32 * lerp
        + 0.5) as i32;
    let world_pos = world.map_coordinates(entity)?.position;
    let placement = world.world_transform(grid)?;
    // Клетки, задетые квадратом вокруг аномалии.
    let corners = [
        Vec2::new(-settings.max_range, -settings.max_range),
        Vec2::new(settings.max_range, -settings.max_range),
        Vec2::new(-settings.max_range, settings.max_range),
        Vec2::new(settings.max_range, settings.max_range),
    ]
    .map(|c| placement.to_local(world_pos + c));
    let min_x = corners.iter().map(|c| c.x).fold(f32::MAX, f32::min).floor() as i32;
    let max_x = corners.iter().map(|c| c.x).fold(f32::MIN, f32::max).ceil() as i32;
    let min_y = corners.iter().map(|c| c.y).fold(f32::MAX, f32::min).floor() as i32;
    let max_y = corners.iter().map(|c| c.y).fold(f32::MIN, f32::max).ceil() as i32;
    let mut tiles: Vec<TileCoord> = Vec::new();
    for x in min_x..max_x {
        for y in min_y..max_y {
            let cell = TileCoord::new(x, y, 0);
            if !map_grid.tile(cell).is_empty() {
                tiles.push(cell);
            }
        }
    }
    if tiles.is_empty() {
        return None;
    }
    let mut result = Vec::new();
    while (result.len() as i32) < amount && !tiles.is_empty() {
        let index = crate::random::random(world).range(0, tiles.len() as i32) as usize;
        let cell = tiles[index];
        let tile_world = placement.to_world(Vec2::new(cell.x as f32, cell.y as f32));
        let distance = (tile_world - world_pos).length();
        if distance > settings.max_range || distance < settings.min_range {
            tiles.remove(index);
            continue;
        }
        if !settings.can_spawn_on_entities {
            tiles.remove(index);
            if crate::anomaly_equipment::blocked_by_solid(world, grid, cell) {
                continue;
            }
        }
        result.push(cell);
    }
    Some((grid, result))
}

// Поведения и частицы.

/// Случайное поведение по весам (`GetRandomBehavior`).
fn random_behavior(world: &mut World) -> Option<String> {
    let weights = crate::salvage_magnet::weighted_random(world, BEHAVIOR_WEIGHTS);
    let values: Vec<f32> = weights.iter().map(|(_, w)| *w).collect();
    let index = crate::random::random(world).pick_weighted(&values)?;
    Some(weights[index].0.clone())
}

/// Сменить поведение (`SetBehavior`): компоненты прежнего снимаются, нового — ставятся.
pub fn set_behavior(world: &mut World, entity: Entity, new: &str) {
    let Some(current) = world
        .get::<Anomaly>(entity)
        .map(|a| a.current_behavior.clone())
    else {
        return;
    };
    if current.as_deref() == Some(new) {
        return;
    }
    if let Some(old) = &current {
        remove_behavior(world, entity, old);
    }
    if let Some(mut anomaly) = world.get_mut::<Anomaly>(entity) {
        anomaly.current_behavior = Some(new.to_owned());
    }
    if let Some(behavior) = behavior(world, new) {
        for node in &behavior.components {
            crate::job_specials::add_component_from_node(world, entity, node, true);
        }
    }
    // Как в SS14: «прежнее» в событии — уже новое.
    let mut event = AnomalyBehaviorChanged {
        anomaly: entity,
        old: Some(new.to_owned()),
        new: Some(new.to_owned()),
    };
    raise_both(world, entity, &mut event);
}

/// Снять компоненты поведения (`RemoveBehavior`).
fn remove_behavior(world: &mut World, entity: Entity, id: &str) {
    let Some(behavior) = behavior(world, id) else {
        return;
    };
    for node in &behavior.components {
        let Some(name) = node.get("type").and_then(DataNode::as_str) else {
            continue;
        };
        let info = world
            .get_resource::<astrocore_ecs::ComponentRegistry>()
            .and_then(|r| r.get(name))
            .cloned();
        if let Some(info) = info {
            world.remove_comp_id(entity, info.id);
        }
    }
}

/// Перетасовать частицы (`ShuffleParticlesEffect`).
pub fn shuffle_particles(world: &mut World, entity: Entity) {
    let mut particles = vec![
        AnomalousParticleType::Delta,
        AnomalousParticleType::Epsilon,
        AnomalousParticleType::Zeta,
        AnomalousParticleType::Sigma,
    ];
    let mut take = |world: &mut World| {
        let index = crate::random::random(world).range(0, particles.len() as i32) as usize;
        particles.remove(index)
    };
    let severity = take(world);
    let destabilizing = take(world);
    let weakening = take(world);
    let transformation = take(world);
    if let Some(mut anomaly) = world.get_mut::<Anomaly>(entity) {
        anomaly.severity_particle_type = severity;
        anomaly.destabilizing_particle_type = destabilizing;
        anomaly.weakening_particle_type = weakening;
        anomaly.transformation_particle_type = transformation;
    }
}

/// Попадание частицы (`OnStartCollide`).
fn on_start_collide(world: &mut World, entity: Entity, event: &mut StartCollide) {
    let Some(particle) = world.get::<AnomalousParticle>(event.other_entity).cloned() else {
        return;
    };
    if event.other_fixture != particle.fixture_id {
        return;
    }
    let Some(anomaly) = world.get::<Anomaly>(entity).cloned() else {
        return;
    };
    let behavior_mod = anomaly
        .current_behavior
        .as_deref()
        .and_then(|b| behavior(world, b))
        .map_or(1.0, |b| b.particle_sensivity);
    let vary = |world: &mut World, v: f32| {
        v * behavior_mod * random_range(world, MIN_PARTICLE_VARIATION, MAX_PARTICLE_VARIATION)
    };
    if particle.particle_type == anomaly.destabilizing_particle_type
        || particle.destabilzing_override
    {
        let change = vary(world, particle.stability_per_destabilizing_hit);
        change_anomaly_stability(world, entity, change);
    }
    if particle.particle_type == anomaly.severity_particle_type || particle.severity_override {
        let change = vary(world, particle.severity_per_severity_hit);
        change_anomaly_severity(world, entity, change);
    }
    if particle.particle_type == anomaly.weakening_particle_type || particle.weakening_override {
        let change = vary(world, particle.health_per_weakeninge_hit);
        change_anomaly_health(world, entity, change);
        let change = vary(world, particle.stability_per_weakeninge_hit);
        change_anomaly_stability(world, entity, change);
    }
    if particle.particle_type == anomaly.transformation_particle_type
        || particle.transmutation_override
    {
        let change = vary(world, particle.severity_per_severity_hit);
        change_anomaly_severity(world, entity, change);
        let continuity = world.get::<Anomaly>(entity).map_or(0.0, |a| a.continuity);
        if crate::random::random(world).prob(continuity)
            && let Some(new) = random_behavior(world)
        {
            set_behavior(world, entity, &new);
        }
    }
    world.raise(
        entity,
        &mut AnomalyAffectedByParticle {
            anomaly: entity,
            particle: event.other_entity,
        },
    );
}

fn on_map_init(world: &mut World, entity: Entity) {
    let Some(anomaly) = world.get::<Anomaly>(entity).cloned() else {
        return;
    };
    // Первый импульс — втрое дольше.
    let next = now(world) + pulse_length(world, &anomaly) * 3.0;
    if let Some(mut a) = world.get_mut::<Anomaly>(entity) {
        a.next_pulse_time = next;
    }
    let stability = random_range(
        world,
        anomaly.initial_stability_range.0,
        anomaly.initial_stability_range.1,
    );
    change_anomaly_stability(world, entity, stability);
    let severity = random_range(
        world,
        anomaly.initial_severity_range.0,
        anomaly.initial_severity_range.1,
    );
    change_anomaly_severity(world, entity, severity);
    shuffle_particles(world, entity);
    let continuity = random_range(world, anomaly.min_continuity, anomaly.max_continuity);
    if let Some(mut a) = world.get_mut::<Anomaly>(entity) {
        a.continuity = continuity;
    }
    if let Some(behavior) = random_behavior(world) {
        set_behavior(world, entity, &behavior);
    }
}

// Тайные данные.

/// Тайна ли (`IsSecret`).
pub fn is_secret(world: &World, entity: Entity, item: AnomalySecretData) -> bool {
    world
        .get::<SecretDataAnomaly>(entity)
        .is_some_and(|s| s.secret.contains(&item))
}

/// Случайные тайны (`RandomizeSecret`).
pub fn randomize_secret(world: &mut World, entity: Entity, count: i32) {
    if world.get::<SecretDataAnomaly>(entity).is_none() {
        return;
    }
    let mut pool = ALL_SECRETS.to_vec();
    let count = (count.max(0) as usize).min(pool.len());
    let mut secret = Vec::new();
    for _ in 0..count {
        let index = crate::random::random(world).range(0, pool.len() as i32) as usize;
        secret.push(pool.remove(index));
    }
    if let Some(mut component) = world.get_mut::<SecretDataAnomaly>(entity) {
        component.secret = secret;
    }
}

// Сканер.

/// Сканирование закончено (`ScannerDoAfterEvent`).
#[derive(Debug, Clone, Copy)]
pub struct ScannerDoAfter;

/// Состояние окна сканера (`AnomalyScannerUserInterfaceState`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnomalyScannerState {
    /// Строки разметки.
    pub message: Vec<String>,
    pub next_pulse_time: Option<f64>,
}

/// Строки сканера (`GetScannerMessage`).
pub fn scanner_message(world: &World, scanner: &AnomalyScanner) -> Vec<String> {
    let Some((entity, anomaly)) = scanner
        .scanned_anomaly
        .and_then(|e| Some((e, world.get::<Anomaly>(e)?.clone())))
    else {
        return vec![loc(world, "anomaly-scanner-no-anomaly", &[])];
    };
    let secret = |item| is_secret(world, entity, item);
    let hidden = |item| secret(item) && !scanner.ignore_secret;
    let admin = |item, text: String| {
        if secret(item) {
            format!("{text} {}", loc(world, "anomaly-secret-admin", &[]))
        } else {
            text
        }
    };
    let mut lines = Vec::new();
    // Сила.
    lines.push(if hidden(AnomalySecretData::Severity) {
        loc(world, "anomaly-scanner-severity-percentage-unknown", &[])
    } else {
        let percent = format!("{:.2}%", anomaly.severity * 100.0);
        admin(
            AnomalySecretData::Severity,
            loc(
                world,
                "anomaly-scanner-severity-percentage",
                &[("percent", LocArg::from(percent))],
            ),
        )
    });
    // Устойчивость.
    lines.push(if hidden(AnomalySecretData::Stability) {
        loc(world, "anomaly-scanner-stability-unknown", &[])
    } else {
        let key = if anomaly.stability < anomaly.decay_threshold {
            "anomaly-scanner-stability-low"
        } else if anomaly.stability > anomaly.growth_threshold {
            "anomaly-scanner-stability-high"
        } else {
            "anomaly-scanner-stability-medium"
        };
        admin(AnomalySecretData::Stability, loc(world, key, &[]))
    });
    // Очки.
    lines.push(if hidden(AnomalySecretData::OutputPoint) {
        loc(world, "anomaly-scanner-point-output-unknown", &[])
    } else {
        admin(
            AnomalySecretData::OutputPoint,
            loc(
                world,
                "anomaly-scanner-point-output",
                &[("point", LocArg::from(anomaly_point_value(world, &anomaly)))],
            ),
        )
    });
    lines.push(String::new());
    lines.push(loc(world, "anomaly-scanner-particle-readout", &[]));
    for (item, unknown, known, particle) in [
        (
            AnomalySecretData::ParticleDanger,
            "anomaly-scanner-particle-danger-unknown",
            "anomaly-scanner-particle-danger",
            anomaly.severity_particle_type,
        ),
        (
            AnomalySecretData::ParticleUnstable,
            "anomaly-scanner-particle-unstable-unknown",
            "anomaly-scanner-particle-unstable",
            anomaly.destabilizing_particle_type,
        ),
        (
            AnomalySecretData::ParticleContainment,
            "anomaly-scanner-particle-containment-unknown",
            "anomaly-scanner-particle-containment",
            anomaly.weakening_particle_type,
        ),
        (
            AnomalySecretData::ParticleTransformation,
            "anomaly-scanner-particle-transformation-unknown",
            "anomaly-scanner-particle-transformation",
            anomaly.transformation_particle_type,
        ),
    ] {
        lines.push(if hidden(item) {
            loc(world, unknown, &[])
        } else {
            let kind = loc(world, particle.locale(), &[]);
            admin(item, loc(world, known, &[("type", LocArg::from(kind))]))
        });
    }
    lines.push(String::new());
    // Как в SS14: пометка для админа у заголовка — только при `IgnoreSecret`.
    let mut title = loc(world, "anomaly-behavior-title", &[]);
    if secret(AnomalySecretData::Behavior) && scanner.ignore_secret {
        title = format!("{title} {}", loc(world, "anomaly-secret-admin", &[]));
    }
    lines.push(title);
    if hidden(AnomalySecretData::Behavior) {
        lines.push(loc(world, "anomaly-behavior-unknown", &[]));
    } else if let Some(behavior) = anomaly
        .current_behavior
        .as_deref()
        .and_then(|b| behavior(world, b))
    {
        lines.push(format!("- {}", loc(world, &behavior.description, &[])));
        let modifier = (behavior.earn_point_modifier * 100.0).floor();
        lines.push(format!(
            "- {}",
            loc(
                world,
                "anomaly-behavior-point",
                &[("mod", LocArg::from(modifier))]
            )
        ));
    } else {
        lines.push(loc(world, "anomaly-behavior-balanced", &[]));
    }
    lines
}

/// Обновить окно сканера (`UpdateScannerUi`).
pub fn update_scanner_ui(world: &mut World, scanner: Entity) {
    let Some(component) = world.get::<AnomalyScanner>(scanner).cloned() else {
        return;
    };
    let next_pulse_time = component
        .scanned_anomaly
        .and_then(|a| world.get::<Anomaly>(a))
        .map(|a| a.next_pulse_time);
    let state = AnomalyScannerState {
        message: scanner_message(world, &component),
        next_pulse_time,
    };
    world.set_ui_state(scanner, SCANNER_UI_KEY, &state);
}

fn scanner_severity(world: &World, scanner: &AnomalyScanner, anomaly: Entity) -> f32 {
    if is_secret(world, anomaly, AnomalySecretData::Severity) && !scanner.ignore_secret {
        0.0
    } else {
        world.get::<Anomaly>(anomaly).map_or(0.0, |a| a.severity)
    }
}

fn scanner_stability(world: &World, scanner: &AnomalyScanner, anomaly: Entity) -> &'static str {
    if is_secret(world, anomaly, AnomalySecretData::Stability) && !scanner.ignore_secret {
        AnomalyStabilityVisuals::Stable.name()
    } else {
        world
            .get::<Anomaly>(anomaly)
            .map_or(AnomalyStabilityVisuals::Stable, stability_visual)
            .name()
    }
}

/// Сканер получил аномалию (`UpdateScannerWithNewAnomaly`).
pub fn update_scanner_with_new_anomaly(world: &mut World, scanner: Entity, anomaly: Entity) {
    if world.get::<Anomaly>(anomaly).is_none() {
        return;
    }
    let Some(mut component) = world.get_mut::<AnomalyScanner>(scanner) else {
        return;
    };
    component.scanned_anomaly = Some(anomaly);
    let component = component.clone();
    update_scanner_ui(world, scanner);
    world.set_appearance(scanner, SCANNER_HAS_ANOMALY, true);
    let stability = scanner_stability(world, &component, anomaly);
    world.set_appearance(scanner, SCANNER_STABILITY, stability);
    let severity = scanner_severity(world, &component, anomaly);
    world.set_appearance(scanner, SCANNER_SEVERITY, severity);
}

fn scanners_of(world: &mut World, anomaly: Entity) -> Vec<(Entity, AnomalyScanner)> {
    world
        .query::<(Entity, &AnomalyScanner)>()
        .iter(world)
        .filter(|(_, s)| s.scanned_anomaly == Some(anomaly))
        .map(|(e, s)| (e, s.clone()))
        .collect()
}

fn set_scanner_supercritical(world: &mut World, anomaly: Entity, value: bool) {
    for (scanner, _) in scanners_of(world, anomaly) {
        world.set_appearance(scanner, SCANNER_SUPERCRITICAL, value);
    }
}

fn on_scanner_after_interact(world: &mut World, scanner: Entity, event: &mut AfterInteract) {
    let Some(target) = event.target else {
        return;
    };
    if world.get::<Anomaly>(target).is_none() || !event.can_reach {
        return;
    }
    let Some(component) = world.get::<AnomalyScanner>(scanner).cloned() else {
        return;
    };
    let mut args = DoAfterArgs::new(
        event.user,
        component.scan_do_after_duration,
        Some(target),
        Some(scanner),
        Some(scanner),
    );
    args.distance_threshold = Some(2.0);
    world.try_start_do_after(args, ScannerDoAfter);
}

fn on_scanner_do_after(
    world: &mut World,
    scanner: Entity,
    event: &mut DoAfterDone<ScannerDoAfter>,
) {
    if event.cancelled || event.handled {
        return;
    }
    let Some(target) = event.target else {
        return;
    };
    let user = event.user;
    if let Some(sound) = world
        .get::<AnomalyScanner>(scanner)
        .and_then(|s| s.complete_sound.clone())
    {
        world.play_entity(&sound, scanner, None);
    }
    let text = loc(world, "anomaly-scanner-component-scan-complete", &[]);
    world.popup_entity_for(&text, scanner, user, PopupType::Small);
    world.open_ui(scanner, SCANNER_UI_KEY, user);
    event.handled = true;
    update_scanner_with_new_anomaly(world, scanner, target);
}

fn on_anomaly_shutdown_for_scanners(world: &mut World, event: &mut AnomalyShutdown) {
    for (scanner, _) in scanners_of(world, event.anomaly) {
        world.close_ui_for_all(scanner, SCANNER_UI_KEY);
        world.set_appearance(scanner, SCANNER_HAS_ANOMALY, false);
        world.set_appearance(scanner, SCANNER_SUPERCRITICAL, false);
        world.set_appearance(scanner, SCANNER_NEXT_PULSE, 0);
        world.set_appearance(scanner, SCANNER_SEVERITY, 0.0f32);
        world.set_appearance(
            scanner,
            SCANNER_STABILITY,
            AnomalyStabilityVisuals::Stable.name(),
        );
    }
}

fn refresh_scanners(world: &mut World, anomaly: Entity, severity: bool, stability: bool) {
    for (scanner, component) in scanners_of(world, anomaly) {
        update_scanner_ui(world, scanner);
        if severity {
            let value = scanner_severity(world, &component, anomaly);
            world.set_appearance(scanner, SCANNER_SEVERITY, value);
        }
        if stability {
            let value = scanner_stability(world, &component, anomaly);
            world.set_appearance(scanner, SCANNER_STABILITY, value);
        }
    }
}

// Обновление.

fn update(world: &mut World) {
    let current = now(world);
    let dt = world.resource::<GameTime>().tick_period().as_secs_f32();
    let anomalies: Vec<(Entity, Anomaly)> = world
        .query::<(Entity, &Anomaly)>()
        .iter(world)
        .map(|(e, a)| (e, a.clone()))
        .collect();
    for (entity, anomaly) in anomalies {
        if !world.is_alive(entity) || world.get::<Anomaly>(entity).is_none() {
            continue;
        }
        // Ниже порога распада — здоровье тает.
        if anomaly.stability < anomaly.decay_threshold {
            change_anomaly_health(world, entity, anomaly.health_change_per_second * dt);
        }
        if world.get::<Anomaly>(entity).is_some() && anomaly.next_pulse_time - current < 0.0 {
            do_anomaly_pulse(world, entity);
        }
    }
    let pulses: Vec<Entity> = world
        .query::<(Entity, &AnomalyPulsing)>()
        .iter(world)
        .filter(|(_, p)| current > p.end_time)
        .map(|(e, _)| e)
        .collect();
    for entity in pulses {
        world.set_appearance(entity, IS_PULSING_VISUALS, false);
        world.entity_mut(entity).remove::<AnomalyPulsing>();
    }
    let supercritical: Vec<Entity> = world
        .query::<(Entity, &AnomalySupercritical, &Anomaly)>()
        .iter(world)
        .filter(|(_, s, _)| current > s.end_time)
        .map(|(e, _, _)| e)
        .collect();
    for entity in supercritical {
        do_anomaly_supercritical_event(world, entity);
    }
    // Время до импульса — сканерам (`UpdateScannerPulseTimers`).
    let timers: Vec<(Entity, f64)> = world
        .query::<(Entity, &Anomaly)>()
        .iter(world)
        .map(|(e, a)| (e, a.next_pulse_time - current))
        .filter(|(_, left)| *left <= 5.0)
        .collect();
    for (anomaly, left) in timers {
        let rounded = left.ceil().max(0.0) as i32;
        for (scanner, _) in scanners_of(world, anomaly) {
            world.set_appearance(scanner, SCANNER_NEXT_PULSE, rounded);
        }
    }
}

// Команды.

fn anomaly_arg(world: &World, args: &[String]) -> Option<Entity> {
    let entity = args
        .first()?
        .parse::<u32>()
        .ok()
        .and_then(|n| world.resource::<NetEntities>().entity(NetEntity(n)))?;
    world.get::<Anomaly>(entity).map(|_| entity)
}

fn pulse_command(world: &mut World, shell: &mut ConsoleShell, args: &[String]) {
    if args.len() != 1 {
        shell.write_error("Argument length must be 1");
    }
    if let Some(entity) = anomaly_arg(world, args) {
        do_anomaly_pulse(world, entity);
    }
}

fn supercritical_command(world: &mut World, shell: &mut ConsoleShell, args: &[String]) {
    if args.len() != 1 {
        shell.write_error("Argument length must be 1");
    }
    if let Some(entity) = anomaly_arg(world, args) {
        start_supercritical_event(world, entity);
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Anomaly>();
    world.register_data_component::<AnomalousParticle>();
    world.register_data_component::<SecretDataAnomaly>();
    world.register_data_component::<AnomalyScanner>();
    world.register_data_component::<AnomalySupercritical>();
    world.register_net_serde::<AnomalySupercritical>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<Anomaly, MapInit>(|world, entity, _| on_map_init(world, entity));
    world.subscribe::<Anomaly, ComponentShutdown>(|world, entity, _| {
        if let Some(current) = world
            .get::<Anomaly>(entity)
            .and_then(|a| a.current_behavior.clone())
        {
            remove_behavior(world, entity, &current);
        }
        end_anomaly(world, entity, false, false, false);
    });
    world.subscribe::<Anomaly, StartCollide>(on_start_collide);
    world.subscribe::<SecretDataAnomaly, MapInit>(|world, entity, _| {
        let Some((min, max)) = world
            .get::<SecretDataAnomaly>(entity)
            .map(|s| (s.random_start_secret_min, s.random_start_secret_max))
        else {
            return;
        };
        // `Next(min, max)` — без верхней границы.
        let count = if max > min {
            crate::random::random(world).range(min, max)
        } else {
            min
        };
        randomize_secret(world, entity, count);
    });
    world.subscribe::<AnomalyScanner, AfterInteract>(on_scanner_after_interact);
    world.subscribe::<AnomalyScanner, DoAfterDone<ScannerDoAfter>>(on_scanner_do_after);
    world.subscribe::<AnomalyScanner, BoundUiOpened>(|world, scanner, _| {
        update_scanner_ui(world, scanner)
    });
    world.subscribe_broadcast::<AnomalyShutdown>(on_anomaly_shutdown_for_scanners);
    world.subscribe_broadcast::<AnomalySeverityChanged>(|world, event| {
        refresh_scanners(world, event.anomaly, true, false)
    });
    world.subscribe_broadcast::<AnomalyStabilityChanged>(|world, event| {
        refresh_scanners(world, event.anomaly, false, true)
    });
    world.subscribe_broadcast::<AnomalyHealthChanged>(|world, event| {
        refresh_scanners(world, event.anomaly, false, false)
    });
    world.subscribe_broadcast::<AnomalyBehaviorChanged>(|world, event| {
        refresh_scanners(world, event.anomaly, true, true)
    });
    world.register_command(ConsoleCommand {
        name: "pulseanomaly",
        description: "Вызывает импульс аномалии.",
        help: "pulseanomaly <uid>",
        execute: pulse_command,
        complete: None,
    });
    world.register_command(ConsoleCommand {
        name: "supercriticalanomaly",
        description: "Запускает сверхкритичность аномалии.",
        help: "supercriticalanomaly <uid>",
        execute: supercritical_command,
        complete: None,
    });
    world.add_game_systems(Update, update);
}

#[cfg(test)]
mod tests;
