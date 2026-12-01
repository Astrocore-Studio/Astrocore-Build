//! Компоненты и события генокрада: личности и поглощение. Образец —
//! `ChangelingIdentityComponent` (`ChangelingIdentityData`), `ChangelingStoredIdentityComponent`,
//! `ChangelingDevourComponent`, `ChangelingDevouredComponent`, `RecentlyDevouredComponent`,
//! `ChangelingUncountedIdentityComponent`, `ChangelingUnremovableIdentityComponent`,
//! `ChangelingDevourEvents` SS14 @ 2f4a2aad.

use std::collections::BTreeSet;

use astrocore_audio::SoundSpecifier;
use astrocore_ecs::RegistryWorldExt;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::damage::DamageSpecifier;
use crate::fixed_point::FixedPoint2;
use crate::solution::Solution;
use crate::store::data::Currencies;
use crate::whitelist::EntityWhitelist;

/// Действие поглощения (`ChangelingDevourActionEvent`).
pub const DEVOUR_EVENT: &str = "ChangelingDevourActionEvent";

/// Личность в хранилище (`ChangelingIdentityData`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ChangelingIdentityData {
    /// Копия тела на карте-хранилище.
    #[serde(skip)]
    pub identity: Option<Entity>,
    #[serde(skip)]
    pub original: Option<Entity>,
    #[serde(skip)]
    pub original_mind: Option<Entity>,
    pub original_job: Option<String>,
    pub original_name: String,
    pub starting: bool,
    pub granted_dna: bool,
}

impl Default for ChangelingIdentityData {
    fn default() -> Self {
        Self {
            identity: None,
            original: None,
            original_mind: None,
            original_job: None,
            original_name: "Unnamed".into(),
            starting: false,
            granted_dna: false,
        }
    }
}

fn cloning_settings() -> String {
    "ChangelingCloningSettings".into()
}
fn five() -> i32 {
    5
}

/// Хранилище личностей генокрада (`ChangelingIdentityComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangelingIdentity {
    #[serde(default)]
    pub consumed_identities: Vec<ChangelingIdentityData>,
    #[serde(skip)]
    pub current_identity: Option<Entity>,
    #[serde(default = "cloning_settings")]
    pub identity_cloning_settings: String,
    #[serde(default = "five")]
    pub max_stored_disguises: i32,
}

impl Default for ChangelingIdentity {
    fn default() -> Self {
        Self {
            consumed_identities: Vec::new(),
            current_identity: None,
            identity_cloning_settings: cloning_settings(),
            max_stored_disguises: five(),
        }
    }
}

/// Копия тела в хранилище (`ChangelingStoredIdentityComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq)]
pub struct ChangelingStoredIdentity {
    pub original_entity: Option<Entity>,
    pub original_session: Option<Entity>,
}

/// Кем поглощено тело (`ChangelingDevouredComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq)]
pub struct ChangelingDevoured {
    pub devoured_by: BTreeSet<Entity>,
}

crate::marker_components! {
    /// Недавно поглощён — снова нельзя, пока не оживёт (`RecentlyDevouredComponent`).
    RecentlyDevoured,
    /// Личность не занимает место (`ChangelingUncountedIdentityComponent`).
    ChangelingUncountedIdentity,
    /// Личность нельзя выбросить (`ChangelingUnremovableIdentityComponent`).
    ChangelingUnremovableIdentity,
    /// Правило генокрада (`ChangelingRuleComponent`).
    ChangelingRule,
}

fn devour_action() -> Option<String> {
    Some("ActionChangelingDevour".into())
}
fn devour_whitelist() -> Option<EntityWhitelist> {
    Some(EntityWhitelist {
        components: Some(vec!["MobState".into(), "HumanoidProfile".into()]),
        ..EntityWhitelist::default()
    })
}
fn sound(collection: &str) -> Option<SoundSpecifier> {
    let mut sound = SoundSpecifier::collection(collection);
    if let SoundSpecifier::Collection { params, .. } = &mut sound {
        params.max_distance = 6.0;
    }
    Some(sound)
}
fn consume_noise() -> Option<SoundSpecifier> {
    sound("ChangelingDevourConsume")
}
fn windup_noise() -> Option<SoundSpecifier> {
    sound("ChangelingDevourWindup")
}
fn two() -> f64 {
    2.0
}
fn ten() -> f64 {
    10.0
}
fn damage(pairs: &[(&str, i32)]) -> DamageSpecifier {
    DamageSpecifier::new(pairs.iter().map(|(k, v)| (*k, FixedPoint2::new(*v))))
}
fn windup_damage() -> DamageSpecifier {
    damage(&[("Slash", 15), ("Piercing", 15)])
}
fn devour_damage() -> DamageSpecifier {
    damage(&[("Slash", 60), ("Piercing", 60), ("Caustic", 100)])
}
fn devour_spill() -> Option<Solution> {
    Some(Solution::of("LivingTissue", FixedPoint2::new(10)))
}
fn protective_types() -> Vec<String> {
    vec!["Slash".into(), "Piercing".into(), "Blunt".into()]
}
fn prevention_threshold() -> f32 {
    0.1
}
fn dna_reward() -> Currencies {
    [("ChangelingDNA".to_owned(), FixedPoint2::new(10))]
        .into_iter()
        .collect()
}
fn windup_examine() -> Option<String> {
    Some("changeling-devour-doafter-windup".into())
}
fn devour_examine() -> Option<String> {
    Some("changeling-devour-doafter".into())
}

/// Поглощение тел (`ChangelingDevourComponent`). Времена — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangelingDevour {
    #[serde(default = "devour_action")]
    pub changeling_devour_action: Option<String>,
    #[serde(skip)]
    pub changeling_devour_action_entity: Option<Entity>,
    #[serde(default = "devour_whitelist")]
    pub whitelist: Option<EntityWhitelist>,
    #[serde(default = "consume_noise")]
    pub consume_noise: Option<SoundSpecifier>,
    #[serde(default = "windup_noise")]
    pub devour_windup_noise: Option<SoundSpecifier>,
    #[serde(default = "two")]
    pub devour_windup_time: f64,
    #[serde(default = "ten")]
    pub devour_consume_time: f64,
    #[serde(default = "windup_damage")]
    pub windup_damage: DamageSpecifier,
    #[serde(default = "devour_damage")]
    pub devour_damage: DamageSpecifier,
    #[serde(default = "devour_spill")]
    pub devour_spill: Option<Solution>,
    #[serde(default = "protective_types")]
    pub protective_damage_types: Vec<String>,
    #[serde(default = "prevention_threshold")]
    pub devour_prevention_percentage_threshold: f32,
    #[serde(default = "dna_reward")]
    pub devour_dna_reward: Currencies,
    #[serde(default = "windup_examine")]
    pub windup_examine: Option<String>,
    #[serde(default = "devour_examine")]
    pub devour_examine: Option<String>,
}

/// Генокрад поглотил тело (`ChangelingDevouredEvent`). На генокраде и широковещательно.
#[derive(Debug, Clone, Copy)]
pub struct ChangelingDevouredEvent {
    pub changeling: Entity,
    pub devoured: Entity,
    pub obtained_identity: bool,
    pub unique: bool,
    pub granted_dna: bool,
}

/// Тело поглощено (`ChangelingGotDevouredEvent`). На теле.
#[derive(Debug, Clone, Copy)]
pub struct ChangelingGotDevoured {
    pub changeling: Entity,
    pub devoured: Entity,
    pub obtained_identity: bool,
    pub unique: bool,
    pub granted_dna: bool,
}

/// Личность получена или обновлена (`ChangelingGainedOrUpdatedIdentityEvent`). На генокраде
/// и широковещательно.
#[derive(Debug, Clone)]
pub struct ChangelingGainedOrUpdatedIdentity {
    pub changeling: Entity,
    pub identity: ChangelingIdentityData,
    pub new_identity: bool,
}

/// Безопасна ли личность для превращения (`IsIdentitySafeEvent`). На копии.
#[derive(Debug, Clone, Copy)]
pub struct IsIdentitySafe {
    pub is_safe: bool,
}

/// Поглощение: замах (`ChangelingDevourWindupDoAfterEvent`).
#[derive(Debug, Clone, Copy)]
pub struct DevourWindupDoAfter;
/// Поглощение: само (`ChangelingDevourConsumeDoAfterEvent`).
#[derive(Debug, Clone, Copy)]
pub struct DevourConsumeDoAfter;

/// Действие превращения (`ChangelingTransformActionEvent`).
pub const TRANSFORM_EVENT: &str = "ChangelingTransformActionEvent";
/// Окно выбора облика (`ChangelingTransformUiKey.Key`).
pub const TRANSFORM_UI_KEY: &str = "enum.ChangelingTransformUiKey.Key";
/// Вид окна (`ChangelingTransformBoundUserInterface`).
pub const TRANSFORM_UI_KIND: &str = "ChangelingTransformBoundUserInterface";

fn transform_action() -> Option<String> {
    Some("ActionChangelingTransform".into())
}
fn four() -> f64 {
    4.0
}
fn transform_noise() -> Option<SoundSpecifier> {
    sound("ChangelingTransformAttempt")
}
fn yes() -> bool {
    true
}
fn transform_examine() -> Option<String> {
    Some("changeling-transform-doafter".into())
}

/// Превращение (`ChangelingTransformComponent`). Время — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangelingTransform {
    #[serde(default = "transform_action")]
    pub changeling_transform_action: Option<String>,
    #[serde(skip)]
    pub changeling_transform_action_entity: Option<Entity>,
    #[serde(default = "four")]
    pub transform_windup: f64,
    #[serde(default = "transform_noise")]
    pub transform_attempt_noise: Option<SoundSpecifier>,
    /// Как в SS14: настройки клонирования не читаются из записи.
    #[serde(skip, default = "cloning_settings")]
    pub transform_cloning_settings: String,
    #[serde(default = "yes")]
    pub manual_drop: bool,
    #[serde(default = "transform_examine")]
    pub transform_examine: Option<String>,
}

impl Default for ChangelingTransform {
    fn default() -> Self {
        Self {
            changeling_transform_action: transform_action(),
            changeling_transform_action_entity: None,
            transform_windup: four(),
            transform_attempt_noise: transform_noise(),
            transform_cloning_settings: cloning_settings(),
            manual_drop: yes(),
            transform_examine: transform_examine(),
        }
    }
}

/// Превращение начинается (`BeforeChangelingTransformEvent`). На генокраде.
#[derive(Debug, Clone, Copy)]
pub struct BeforeChangelingTransform {
    pub stored_identity: Entity,
}

/// Превращение закончено (`AfterChangelingTransformEvent`). На генокраде.
#[derive(Debug, Clone, Copy)]
pub struct AfterChangelingTransform {
    pub stored_identity: Entity,
    pub previous_identity: Option<Entity>,
}

/// Можно ли превращаться (`ChangelingAttemptTransformEvent`). На генокраде.
#[derive(Debug, Clone)]
pub struct ChangelingAttemptTransform {
    pub cancelled: bool,
    pub reason: Option<String>,
    pub identity: Entity,
}

/// Можно ли превратиться в личность (`ChangelingAttemptTransformIntoEvent`). На копии.
#[derive(Debug, Clone)]
pub struct ChangelingAttemptTransformInto {
    pub cancelled: bool,
    pub reason: Option<String>,
    pub changeling: Entity,
}

/// Превращение с задержкой (`ChangelingTransformDoAfterEvent`).
#[derive(Debug, Clone, Copy)]
pub struct TransformDoAfter;

/// Личность в окне выбора облика.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TransformIdentityEntry {
    /// Копия (`Entity::to_bits`).
    pub identity: u64,
    pub name: String,
    pub job: Option<String>,
    pub current: bool,
    pub droppable: bool,
}

/// Состояние окна выбора облика.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ChangelingTransformUiState {
    pub identities: Vec<TransformIdentityEntry>,
    /// Показывать выброс (`hasDropOption`).
    pub can_drop: bool,
}

/// Превратиться (`ChangelingTransformIdentitySelectMessage`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ChangelingTransformIdentitySelect {
    pub identity: u64,
}

/// Выбросить личность (`ChangelingTransformIdentityDropMessage`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ChangelingTransformIdentityDrop {
    pub identity: u64,
}

fn screech() -> String {
    "AdminInstantEffectScreechLarge".into()
}
fn time_alert() -> String {
    "ChangelingHorrorTime".into()
}
fn grace() -> f64 {
    5.0
}
fn three() -> f64 {
    3.0
}
fn ten_dna() -> i32 {
    10
}

/// Форма ужаса (`ChangelingHorrorComponent`). Времена — секунды; `endTime` — время
/// игры.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangelingHorror {
    #[serde(default)]
    pub spawn_sound: Option<SoundSpecifier>,
    #[serde(default = "screech")]
    pub spawn_screech: String,
    #[serde(default)]
    pub end_time: f64,
    #[serde(default = "time_alert")]
    pub time_alert: String,
    #[serde(default = "grace")]
    pub grace_period: f64,
    #[serde(default = "three", rename = "secondPerDNA")]
    pub second_per_dna: f64,
    /// Эффекты при появлении (`EntityEffect[]`), как в записи.
    #[serde(default)]
    pub spawn_effects: Option<astrocore_data::DataNode>,
    #[serde(skip)]
    pub last_identity: Option<Entity>,
    #[serde(default = "ten")]
    pub stun_time: f64,
    #[serde(default = "ten_dna")]
    pub minimum_dna: i32,
    #[serde(default)]
    pub actions: Option<Vec<String>>,
    #[serde(skip)]
    pub stored_actions: Vec<Entity>,
}

/// Действие выключается в форме ужаса (`ChangelingHorrorDisableComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ChangelingHorrorDisable {
    pub toggle_off: bool,
}

fn biodegrade_popup() -> String {
    "changeling-biodegrade-used-popup".into()
}
fn biodegrade_popup_self() -> String {
    "changeling-biodegrade-used-popup-self".into()
}
fn splat() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Effects/Fluids/splat.ogg")
}
fn acid() -> Option<Solution> {
    Some(Solution::of("SulfuricAcid", FixedPoint2::new(30)))
}

/// Растворение пут (`ChangelingBiodegradeAbilityComponent`). Время — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangelingBiodegradeAbility {
    #[serde(default = "three")]
    pub puller_stun_duration: f64,
    #[serde(default = "biodegrade_popup")]
    pub activated_popup: String,
    #[serde(default = "biodegrade_popup_self")]
    pub activated_popup_self: String,
    #[serde(default = "splat")]
    pub activated_sound: SoundSpecifier,
    #[serde(default = "acid")]
    pub spill_solution: Option<Solution>,
}

fn enabled() -> bool {
    true
}

/// Не разрушается (`DestructionResistanceComponent`).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DestructionResistance {
    #[serde(default = "enabled")]
    pub enabled: bool,
}

/// Растворить путы (`ChangelingBiodegradeActionEvent`).
pub const BIODEGRADE_EVENT: &str = "ChangelingBiodegradeActionEvent";
/// Жало ДНК (`ChangelingStingDnaEvent`).
pub const STING_DNA_EVENT: &str = "ChangelingStingDnaEvent";
/// Открыть форму ужаса покупкой (`ChangelingUnlockHorrorEvent`).
pub const UNLOCK_HORROR_EVENT: &str = "ChangelingUnlockHorrorEvent";

fn thirty() -> f64 {
    30.0
}
fn sixty() -> f64 {
    60.0
}
fn bonus_per_damage() -> f64 {
    30.0 / 200.0
}
fn rumble() -> Option<SoundSpecifier> {
    Some(SoundSpecifier::path("/Audio/Magic/rumble.ogg"))
}

/// Регенеративный стазис — на действии (`RegenerativeStasisActionComponent`). Времена —
/// секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegenerativeStasisAction {
    #[serde(default)]
    pub is_in_stasis: bool,
    #[serde(default)]
    pub allow_ghosting: bool,
    #[serde(default = "thirty")]
    pub min_stasis_cooldown: f64,
    #[serde(default = "sixty")]
    pub max_stasis_cooldown: f64,
    #[serde(default = "bonus_per_damage")]
    pub bonus_cooldown_per_damage: f64,
    #[serde(default = "rumble")]
    pub exit_sound: Option<SoundSpecifier>,
    #[serde(default)]
    pub initial_name: Option<String>,
    #[serde(default)]
    pub initial_description: Option<String>,
}

fn slug() -> String {
    "MobHeadSlug".into()
}
fn gib_sound() -> SoundSpecifier {
    SoundSpecifier::collection("gib")
}

/// Последний шанс (`ChangelingLastResortAbilityComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangelingLastResortAbility {
    #[serde(default = "slug")]
    pub slug_prototype: String,
    #[serde(default = "gib_sound")]
    pub sound: SoundSpecifier,
}

fn take_over_action() -> Option<String> {
    Some("ActionChangelingTakeOverCorpse".into())
}
fn one() -> f32 {
    1.0
}
fn splat_sound() -> Option<SoundSpecifier> {
    Some(splat())
}

/// Слизень генокрада (`ChangelingSlugComponent`). Время — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangelingSlug {
    #[serde(default = "take_over_action")]
    pub action: Option<String>,
    #[serde(skip)]
    pub action_entity: Option<Entity>,
    #[serde(default = "five_f")]
    pub take_over_duration: f64,
    #[serde(default = "yes")]
    pub auto_stasis: bool,
    #[serde(default = "one")]
    pub auto_stasis_duration_multiplier: f32,
    #[serde(default = "splat_sound")]
    pub sound: Option<SoundSpecifier>,
}

fn five_f() -> f64 {
    5.0
}

/// Слизень занял тело (`BodyTakenByHeadslugEvent`). На теле.
#[derive(Debug, Clone, Copy)]
pub struct BodyTakenByHeadslug {
    pub target: Entity,
    pub start_stasis: bool,
    pub stasis_duration_multiplier: f32,
}

/// Захват трупа с задержкой (`ChangelingTakeOverCorpseDoAfterEvent`).
#[derive(Debug, Clone, Copy)]
pub struct TakeOverCorpseDoAfter;

fn flesh_alert() -> String {
    "ChangelingFleshClothing".into()
}

/// Плоть-одежда (`ChangelingFleshClothingAbilityComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangelingFleshClothingAbility {
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default = "flesh_alert")]
    pub alert_id: String,
    #[serde(default)]
    pub clothing_prototypes: std::collections::BTreeMap<String, String>,
}

/// Вещь из плоти (`ChangelingFleshClothingComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct ChangelingFleshClothing {}

/// Состояние клонера (`ChangelingClonerState`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChangelingClonerState {
    #[default]
    Empty,
    Filled,
    Spent,
}

impl ChangelingClonerState {
    pub fn name(self) -> &'static str {
        match self {
            Self::Empty => "Empty",
            Self::Filled => "Filled",
            Self::Spent => "Spent",
        }
    }
}

/// Клонер ДНК (`ChangelingClonerComponent`). Время — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangelingCloner {
    #[serde(skip)]
    pub cloned_backup: Option<Entity>,
    #[serde(default)]
    pub state: ChangelingClonerState,
    #[serde(default = "cloning_settings")]
    pub settings: String,
    #[serde(default = "five_f")]
    pub do_after: f64,
    #[serde(default = "yes")]
    pub reusable: bool,
    #[serde(default = "yes")]
    pub can_reset: bool,
    #[serde(default)]
    pub raise_name_change_events: bool,
    #[serde(default)]
    pub draw_sound: Option<SoundSpecifier>,
    #[serde(default)]
    pub inject_sound: Option<SoundSpecifier>,
}

/// Счётчик личностей на разуме генокрада для целей (`ChangelingMindIdentityTrackerComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChangelingMindIdentityTracker {
    /// Поглощено разных тел.
    pub devoured: i32,
    /// Получено разных личностей (не обязательно поглощением).
    pub gained: i32,
}

/// Цель «набрать N личностей» (`ChangelingUniqueIdentityConditionComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ChangelingUniqueIdentityCondition {
    pub require_devour: bool,
}

/// Цель «больше всех личностей» (`ChangelingMostIdentitiesConditionComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ChangelingMostIdentitiesCondition {
    pub require_devour: bool,
}

/// Цель «сбежать в облике человека с его картой» (`ChangelingEscapeIdentityConditionComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ChangelingEscapeIdentityCondition {
    pub target_name: Option<String>,
}

/// Цель «сбежать в облике и с картой отдела» (`ChangelingEscapeDepartmentConditionComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChangelingEscapeDepartmentCondition {
    pub department: Option<String>,
}

/// Вид клонера (`ChangelingClonerVisuals.State`).
pub const CLONER_VISUALS: &str = "enum.ChangelingClonerVisuals.State";
/// Стазис (`ChangelingStasisActionEvent`).
pub const STASIS_EVENT: &str = "ChangelingStasisActionEvent";
/// Последний шанс (`ChangelingLastResortActionEvent`).
pub const LAST_RESORT_EVENT: &str = "ChangelingLastResortActionEvent";
/// Захват трупа (`ChangelingTakeOverCorpseActionEvent`).
pub const TAKE_OVER_EVENT: &str = "ChangelingTakeOverCorpseActionEvent";
/// Плоть-одежда по значку (`ToggleFleshClothingEvent`).
pub const TOGGLE_FLESH_EVENT: &str = "ToggleFleshClothingEvent";

/// Набор крови клонером (`ClonerDrawDoAfterEvent`).
#[derive(Debug, Clone, Copy)]
pub struct ClonerDrawDoAfter;
/// Ввод клонером (`ClonerInjectDoAfterEvent`).
#[derive(Debug, Clone, Copy)]
pub struct ClonerInjectDoAfter;

pub(super) fn register(world: &mut World) {
    world.register_data_component::<ChangelingIdentity>();
    world.register_data_component::<ChangelingDevour>();
    world.register_data_component::<ChangelingTransform>();
    world.register_data_component::<ChangelingHorror>();
    world.register_data_component::<ChangelingHorrorDisable>();
    world.register_data_component::<ChangelingBiodegradeAbility>();
    world.register_data_component::<DestructionResistance>();
    world.register_data_component::<RegenerativeStasisAction>();
    world.register_data_component::<ChangelingLastResortAbility>();
    world.register_data_component::<ChangelingSlug>();
    world.register_data_component::<ChangelingFleshClothingAbility>();
    world.register_data_component::<ChangelingFleshClothing>();
    world.register_data_component::<ChangelingCloner>();
    world.register_data_component::<ChangelingMindIdentityTracker>();
    world.register_data_component::<ChangelingUniqueIdentityCondition>();
    world.register_data_component::<ChangelingMostIdentitiesCondition>();
    world.register_data_component::<ChangelingEscapeIdentityCondition>();
    world.register_data_component::<ChangelingEscapeDepartmentCondition>();
    astrocore_ui::UiWorldExt::register_ui_message::<ChangelingTransformIdentitySelect>(world);
    astrocore_ui::UiWorldExt::register_ui_message::<ChangelingTransformIdentityDrop>(world);
    register_markers(world);
}
