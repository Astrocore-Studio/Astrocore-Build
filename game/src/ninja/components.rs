//! Компоненты ниндзя. Образец — `SpaceNinjaComponent`, `NinjaSuitComponent`,
//! `NinjaGlovesComponent`, `BatteryDrainerComponent`, `StunProviderComponent`,
//! `EmagProviderComponent`, `ItemCreatorComponent`, `NinjaBatteryChangedEvent`
//! SS14 @ 2f4a2aad.

use astrocore_audio::SoundSpecifier;
use astrocore_data::DataNode;
use astrocore_ecs::RegistryWorldExt;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::damage::DamageSpecifier;
use crate::fixed_point::FixedPoint2;
use crate::whitelist::EntityWhitelist;

/// Отозвать катану (`RecallKatanaEvent`).
pub const RECALL_KATANA_EVENT: &str = "RecallKatanaEvent";
/// Электромагнитный импульс костюма (`NinjaEmpEvent`).
pub const NINJA_EMP_EVENT: &str = "NinjaEmpEvent";
/// Создать предмет (`CreateItemEvent`).
pub const CREATE_ITEM_EVENT: &str = "CreateItemEvent";

fn sparks() -> SoundSpecifier {
    SoundSpecifier::collection("sparks")
}

/// Космический ниндзя (`SpaceNinjaComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SpaceNinja {
    #[serde(skip)]
    pub suit: Option<Entity>,
    #[serde(skip)]
    pub gloves: Option<Entity>,
    #[serde(skip)]
    pub katana: Option<Entity>,
    pub terror_objective: String,
    pub mass_arrest_objective: String,
    pub spider_charge_objective: String,
    pub suit_power_alert: String,
}

impl Default for SpaceNinja {
    fn default() -> Self {
        Self {
            suit: None,
            gloves: None,
            katana: None,
            terror_objective: "TerrorObjective".into(),
            mass_arrest_objective: "MassArrestObjective".into(),
            spider_charge_objective: "SpiderChargeObjective".into(),
            suit_power_alert: "SuitPower".into(),
        }
    }
}

/// Костюм ниндзя (`NinjaSuitComponent`). Времена — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NinjaSuit {
    pub reveal_sound: SoundSpecifier,
    pub disable_delay_id: String,
    pub recall_katana_action: String,
    #[serde(skip)]
    pub recall_katana_action_entity: Option<Entity>,
    pub recall_charge: f32,
    pub emp_action: String,
    #[serde(skip)]
    pub emp_action_entity: Option<Entity>,
    pub emp_charge: f32,
    pub emp_range: f32,
    pub emp_consumption: f32,
    pub emp_duration: f32,
}

impl Default for NinjaSuit {
    fn default() -> Self {
        Self {
            reveal_sound: SoundSpecifier::path("/Audio/Effects/chime.ogg"),
            disable_delay_id: "suit_powers".into(),
            recall_katana_action: "ActionRecallKatana".into(),
            recall_katana_action_entity: None,
            recall_charge: 3.6,
            emp_action: "ActionNinjaEmp".into(),
            emp_action_entity: None,
            emp_charge: 180.0,
            emp_range: 6.0,
            emp_consumption: 100_000.0,
            emp_duration: 60.0,
        }
    }
}

/// Способность перчаток (`NinjaGloveAbility`): компоненты носящему, с целью — пока она не
/// выполнена.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NinjaGloveAbility {
    pub objective: Option<String>,
    pub components: Vec<DataNode>,
}

/// Перчатки ниндзя (`NinjaGlovesComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NinjaGloves {
    #[serde(skip)]
    pub user: Option<Entity>,
    pub abilities: Vec<NinjaGloveAbility>,
}

fn drain_efficiency() -> f32 {
    0.001
}
fn one() -> f32 {
    1.0
}

/// Высасывает батареи рукой (`BatteryDrainerComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatteryDrainer {
    #[serde(skip)]
    pub battery_uid: Option<Entity>,
    #[serde(default = "drain_efficiency")]
    pub drain_efficiency: f32,
    #[serde(default = "one")]
    pub drain_time: f32,
    #[serde(default = "sparks")]
    pub spark_sound: SoundSpecifier,
}

impl Default for BatteryDrainer {
    fn default() -> Self {
        Self {
            battery_uid: None,
            drain_efficiency: drain_efficiency(),
            drain_time: one(),
            spark_sound: sparks(),
        }
    }
}

fn stun_charge() -> f32 {
    36.0
}
fn stun_damage() -> DamageSpecifier {
    DamageSpecifier::new([("Shock", FixedPoint2::new(5))])
}
fn five() -> f64 {
    5.0
}
fn two() -> f64 {
    2.0
}
fn stun_delay() -> String {
    "stun_cooldown".into()
}

/// Оглушает рукой (`StunProviderComponent`). Времена — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StunProvider {
    #[serde(skip)]
    pub battery_uid: Option<Entity>,
    #[serde(default = "sparks")]
    pub sound: SoundSpecifier,
    #[serde(default = "stun_charge")]
    pub stun_charge: f32,
    #[serde(default = "stun_damage")]
    pub stun_damage: DamageSpecifier,
    #[serde(default = "five")]
    pub stun_time: f64,
    #[serde(default = "two")]
    pub cooldown: f64,
    #[serde(default = "stun_delay")]
    pub delay_id: String,
    pub no_power_popup: String,
    pub whitelist: EntityWhitelist,
}

fn immune_tag() -> String {
    "AccessBreakerImmune".into()
}

/// Взламывает рукой (`EmagProviderComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmagProvider {
    #[serde(default = "immune_tag")]
    pub access_breaker_immune_tag: String,
    #[serde(default)]
    pub whitelist: Option<EntityWhitelist>,
    #[serde(default = "sparks")]
    pub emag_sound: SoundSpecifier,
}

fn star_charge() -> f32 {
    14.4
}

/// Создаёт предмет за заряд (`ItemCreatorComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemCreator {
    #[serde(skip)]
    pub battery: Option<Entity>,
    pub action: String,
    #[serde(skip)]
    pub action_entity: Option<Entity>,
    #[serde(default = "star_charge")]
    pub charge: f32,
    pub spawned_prototype: String,
    pub no_power_popup: String,
}

/// Батарея ниндзя сменилась (`NinjaBatteryChangedEvent`). На костюме и на ниндзя.
#[derive(Debug, Clone, Copy)]
pub struct NinjaBatteryChanged {
    pub battery: Entity,
    pub battery_holder: Entity,
}

/// Можно ли дать действие создания (`CheckItemCreatorEvent`). На создателе.
#[derive(Debug, Clone, Copy)]
pub struct CheckItemCreator {
    pub user: Entity,
    pub cancelled: bool,
}

/// Можно ли создать сейчас (`CreateItemAttemptEvent`). На создателе.
#[derive(Debug, Clone, Copy)]
pub struct CreateItemAttempt {
    pub user: Entity,
    pub cancelled: bool,
}

/// Что-то взломано рукой (`EmaggedSomethingEvent`). На взломщике.
#[derive(Debug, Clone, Copy)]
pub struct EmaggedSomething {
    pub target: Entity,
}

pub(super) fn register(world: &mut World) {
    world.register_data_component::<SpaceNinja>();
    world.register_data_component::<NinjaSuit>();
    world.register_data_component::<NinjaGloves>();
    world.register_data_component::<BatteryDrainer>();
    world.register_data_component::<StunProvider>();
    world.register_data_component::<EmagProvider>();
    world.register_data_component::<ItemCreator>();
}
