//! Триггеры узлов ксеноартефакта (XAT): компоненты прототипа-триггера на узле решают, когда
//! узел «сработал» и перевёл артефакт в разблокировку. События артефакта (урон, клик рукой
//! и предметом, удар, таскание, реагенты, приземление, микроволновка, ток, столкновение,
//! луч, урон выносливости, осмотр, итоги действий) передаются всем узлам; триггер узла
//! срабатывает, только если узел можно разблокировать сейчас (`CanTrigger`). Часть триггеров
//! проверяется каждый тик: компонент рядом, газ, давление, температура, магнитные ботинки,
//! таймер. Образец — `SharedXenoArtifactSystem.XAT`, `BaseXATSystem`,
//! `BaseQueryUpdateXATSystem`, `XAT*System` и `XAT*Component` (Shared и Server) SS14 @
//! 2f4a2aad.
//!
//! Как в SS14: урон от самого артефакта не считается; пороги урона копятся до срабатывания и
//! сбрасываются; число ударов и подношений выбирается при появлении и восстанавливается после
//! срабатывания; подношение съедается, только если узел можно разблокировать; инструмент
//! перезаписывает `Handled` клика предметом; реагент вне списка не срабатывает даже по
//! группе; таймер сдвигается каждый тик, даже когда узел не может сработать, а триггер
//! таймера срабатывает раньше сдвига; без порога давления сравнение ложно. Отличие: тики
//! вместо кадров; таймер в секундах игрового времени и срабатывает при `>=` (время тика у
//! нас точное и совпадает с моментом сдвига; в SS14 оно дробное, и `>` срабатывает на том
//! же тике); магнитные ботинки узнаются по компоненту `Magboots` в прототипе (компонента
//! пока нет). Нет пока: инструментов — триггер «музыка» (`ActiveInstrument` рядом) не
//! срабатывает; предсказания облачков «нужно ещё» на клиенте (сервер шлёт их сразу).

use std::collections::{BTreeMap, BTreeSet};

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{
    EventWorldExt, GameTime, GameWorldExt, LifecycleWorldExt, MapInit, RegistryWorldExt, Update,
};
use astrocore_loc::LocArg;
use astrocore_map::{TileCoord, Transform, TransformWorldExt};
use astrocore_physics::StartCollide;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::atmos::gas::{GasMixture, MOLES_CELL_STANDARD, gas_index};
use crate::combat::Attacked;
use crate::damage::{DamageDealt, DamageSpecifier};
use crate::destructible::MinMax;
use crate::do_after::{DoAfterArgs, DoAfterDone, DoAfterWorldExt};
use crate::electrocution::ElectrocutionAttempt;
use crate::examine::{Examined, loc};
use crate::fixed_point::FixedPoint2;
use crate::hitscan::HitscanRaycastStrike;
use crate::interaction::{InteractHand, InteractUsing};
use crate::item_toggle::ItemToggle;
use crate::microwave::BeingMicrowaved;
use crate::mobs::{MobState, MobStateChanged};
use crate::popups::{PopupType, PopupWorldExt};
use crate::pulling::PullStarted;
use crate::reactive::{ReactionEntity, ReactionMethod};
use crate::salvage_magnet::SalvageMagnetActivated;
use crate::stack::{Stack, StackWorldExt};
use crate::stamina::BeforeStaminaDamage;
use crate::throwing::Land;
use crate::tools::{Tool, ToolWorldExt};
use crate::whitelist::{EntityWhitelist, has_component_named};
use crate::xeno_artifact::{
    XenoArchNodeRelayed, XenoArtifact, XenoArtifactNode, can_trigger, next, relay_to_nodes,
    trigger_xeno_artifact,
};

const MORE: &str = "interact-artifact-more";

fn more() -> Option<String> {
    Some(MORE.into())
}
fn yes() -> bool {
    true
}
fn one() -> MinMax {
    MinMax { min: 1.0, max: 1.0 }
}
fn item() -> String {
    "Item".into()
}
fn five() -> f32 {
    5.0
}
fn one_i32() -> i32 {
    1
}
fn fifteen() -> f32 {
    15.0
}
fn one_second() -> f64 {
    1.0
}
fn three() -> f32 {
    3.0
}
fn touch() -> Vec<ReactionMethod> {
    vec![ReactionMethod::Touch]
}
fn five_units() -> FixedPoint2 {
    FixedPoint2::new(5)
}
fn tenth_of_cell() -> f32 {
    MOLES_CELL_STANDARD * 0.1
}
fn forty() -> f32 {
    40.0
}
fn two() -> f32 {
    2.0
}

/// Рядом нужны сущности с компонентом (`XATCompNearbyComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XatCompNearby {
    #[serde(default = "item")]
    pub require_component_with_name: String,
    #[serde(default = "five")]
    pub radius: f32,
    #[serde(default = "one_i32")]
    pub count: i32,
}

/// Порог урона (`XATDamageThresholdReachedComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XatDamageThresholdReached {
    #[serde(default)]
    pub accumulated_damage: DamageSpecifier,
    #[serde(default)]
    pub types_needed: BTreeMap<String, FixedPoint2>,
    #[serde(default)]
    pub groups_needed: BTreeMap<String, FixedPoint2>,
}

/// Смерть рядом (`XATDeathComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XatDeath {
    #[serde(default = "fifteen")]
    pub range: f32,
}

/// Строка при осмотре (`XATExaminableTextComponent`): не триггер, подсказка.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XatExaminableText {
    #[serde(default)]
    pub examine_text: String,
}

/// Внимательный осмотр (`XATExamineComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct XatExamine {}

/// Удар или попадание (`XATInteractAttackComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XatInteractAttack {
    #[serde(default)]
    pub whitelist: Option<EntityWhitelist>,
    #[serde(default = "one")]
    pub interaction_count: MinMax,
    #[serde(default)]
    pub max_count: Option<i32>,
    #[serde(default)]
    pub count: Option<i32>,
    #[serde(default = "more")]
    pub insufficient_interaction_popup: Option<String>,
}

/// Подношение предметом (`XATInteractWithComponent`). Время — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XatInteractWith {
    #[serde(default)]
    pub whitelist: Option<EntityWhitelist>,
    #[serde(default)]
    pub destroy_after: bool,
    #[serde(default)]
    pub success_trigger_sound: Option<SoundSpecifier>,
    #[serde(default)]
    pub start_trigger_sound: Option<SoundSpecifier>,
    #[serde(default = "one_second")]
    pub interaction_time: f64,
    #[serde(default = "one")]
    pub interaction_count: MinMax,
    #[serde(default)]
    pub max_count: Option<i32>,
    #[serde(default)]
    pub count: Option<i32>,
    #[serde(default = "more")]
    pub insufficient_interaction_popup: Option<String>,
}

/// Любое касание: тянуть, ударить, тронуть рукой (`XATInteractionComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct XatInteraction {}

/// Брошен и приземлился (`XATItemLandComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct XatItemLand {}

/// В микроволновке (`XATMicrowaveComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct XatMicrowave {}

/// Реагент (`XATReactiveComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XatReactive {
    #[serde(default = "touch")]
    pub reaction_methods: Vec<ReactionMethod>,
    #[serde(default)]
    pub reagents: BTreeSet<String>,
    #[serde(default)]
    pub reactive_groups: BTreeSet<String>,
    #[serde(default = "five_units")]
    pub min_quantity: FixedPoint2,
}

/// Удар током (`XATShockComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct XatShock {}

/// Порог урона выносливости (`XATStaminaDamageThresholdReachedComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XatStaminaDamageThresholdReached {
    #[serde(default)]
    pub accumulated_damage: f32,
    #[serde(default)]
    pub damage_needed: f32,
    #[serde(default = "more")]
    pub insufficient_damage_popup: Option<String>,
}

/// Срабатывает сам по расписанию (`XATTimerComponent`). Секунды игрового времени.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XatTimer {
    #[serde(default)]
    pub next_activation: f64,
    #[serde(default)]
    pub possible_delay_in_seconds: MinMax,
}

/// Работа инструментом (`XATToolUseComponent`). Задержка — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XatToolUse {
    #[serde(default)]
    pub required_tool: String,
    #[serde(default = "three")]
    pub delay: f32,
    #[serde(default)]
    pub fuel: f32,
}

/// Газ на клетке есть или нет (`XATGasComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XatGas {
    #[serde(default)]
    pub target_gas: String,
    #[serde(default = "tenth_of_cell")]
    pub moles: f32,
    #[serde(default = "yes")]
    pub should_be_present: bool,
}

/// Магнит утильщиков или включённые магнитные ботинки (`XATMagnetComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XatMagnet {
    #[serde(default = "forty")]
    pub magnet_range: f32,
    #[serde(default = "two")]
    pub magboots_range: f32,
}

/// Давление на клетке (`XATPressureComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XatPressure {
    #[serde(default)]
    pub min_pressure_threshold: Option<f32>,
    #[serde(default)]
    pub max_pressure_threshold: Option<f32>,
}

/// Температура на клетке (`XATTemperatureComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XatTemperature {
    #[serde(default)]
    pub target_temperature: f32,
    #[serde(default = "yes")]
    pub trigger_on_higher_temp: bool,
}

/// Подношение закончено (`XATInteractWithDoAfterEvent`).
#[derive(Debug, Clone, Copy)]
pub struct XatInteractWithDoAfter {
    pub node: Entity,
}

/// Работа инструментом закончена (`XATToolUseDoAfterEvent`).
#[derive(Debug, Clone, Copy)]
pub struct XatToolUseDoAfter {
    pub node: Entity,
}

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

/// Сработать узлом (`BaseXATSystem.Trigger`).
fn trigger(world: &mut World, artifact: Entity, node: Entity) {
    trigger_xeno_artifact(world, artifact, Some(node), false);
}

/// Передавать событие артефакта узлам (`XATRelayLocalEvent`).
fn relay<E: Clone + 'static>(world: &mut World) {
    world.subscribe::<XenoArtifact, E>(|world, artifact, event| {
        relay_to_nodes(world, artifact, event);
    });
}

/// Обработчик переданного события на узле с компонентом `C`, если узел может сработать
/// (`XATSubscribeDirectEvent`).
fn on_relayed<C: Component, E: 'static>(
    world: &mut World,
    handler: fn(&mut World, Entity, Entity, &mut E),
) {
    world.subscribe::<C, XenoArchNodeRelayed<E>>(move |world, node, event| {
        if world.get::<XenoArtifactNode>(node).is_none()
            || !can_trigger(world, event.artifact, node)
        {
            return;
        }
        handler(world, event.artifact, node, &mut event.args);
    });
}

/// Узлы с компонентом `C`, привязанные к артефакту.
fn attached_nodes<C: Component>(world: &mut World) -> Vec<(Entity, Entity)> {
    world
        .query_filtered::<(Entity, &XenoArtifactNode), bevy_ecs::query::With<C>>()
        .iter(world)
        .filter_map(|(node, n)| n.attached.map(|artifact| (node, artifact)))
        .collect()
}

/// Узлы с компонентом `C`, которые могут сработать (`BaseQueryUpdateXATSystem.Update`).
/// Проверка — перед каждым узлом: срабатывание меняет состояние артефакта.
fn for_each_triggerable<C: Component>(
    world: &mut World,
    mut check: impl FnMut(&mut World, Entity, Entity),
) {
    for (node, artifact) in attached_nodes::<C>(world) {
        if world.get::<XenoArtifact>(artifact).is_none() || !can_trigger(world, artifact, node) {
            continue;
        }
        check(world, artifact, node);
    }
}

// Урон.

fn on_damage(world: &mut World, artifact: Entity, node: Entity, event: &mut DamageDealt) {
    if event.damage.is_empty() || event.origin == Some(artifact) {
        return;
    }
    let catalog = crate::damage::catalog(world);
    let reached = {
        let Some(mut c) = world.get_mut::<XatDamageThresholdReached>(node) else {
            return;
        };
        c.accumulated_damage = &c.accumulated_damage + &event.damage;
        let by_type = c.types_needed.iter().any(|(kind, needed)| {
            c.accumulated_damage
                .types
                .get(kind)
                .copied()
                .unwrap_or_default()
                >= *needed
        });
        by_type
            || c.groups_needed.iter().any(|(group, needed)| {
                catalog
                    .group(group)
                    .and_then(|types| c.accumulated_damage.in_group(types))
                    .is_some_and(|damage| damage >= *needed)
            })
    };
    if reached {
        if let Some(mut c) = world.get_mut::<XatDamageThresholdReached>(node) {
            c.accumulated_damage.types.clear();
        }
        trigger(world, artifact, node);
    }
}

fn on_mob_state_changed(world: &mut World, event: &mut MobStateChanged) {
    if event.new_state != MobState::Dead {
        return;
    }
    let Some(target) = world.map_coordinates(event.target) else {
        return;
    };
    for_each_triggerable::<XatDeath>(world, |world, artifact, node| {
        let range = world.get::<XatDeath>(node).map_or(0.0, |c| c.range);
        if world.map_coordinates(artifact).is_some_and(|at| {
            at.map == target.map && (at.position - target.position).length() <= range
        }) {
            trigger(world, artifact, node);
        }
    });
}

// Осмотр.

fn on_examinable_text(world: &mut World, _: Entity, node: Entity, event: &mut Examined) {
    if !event.is_in_details_range {
        return;
    }
    if let Some(key) = world
        .get::<XatExaminableText>(node)
        .map(|c| c.examine_text.clone())
    {
        event.push_markup(loc(world, &key, &[]), 0);
    }
}

fn on_examine(world: &mut World, artifact: Entity, node: Entity, event: &mut Examined) {
    if !event.is_in_details_range || world.get::<crate::ghost::Ghost>(event.examiner).is_some() {
        return;
    }
    trigger(world, artifact, node);
    event.push_markup(loc(world, "artifact-examine-trigger-desc", &[]), 0);
}

fn on_timer_examine(world: &mut World, _: Entity, node: Entity, event: &mut Examined) {
    if !event.is_in_details_range {
        return;
    }
    let Some(next_activation) = world.get::<XatTimer>(node).map(|c| c.next_activation) else {
        return;
    };
    let time = (next_activation - now(world)).ceil();
    event.push_markup(
        loc(
            world,
            "xenoarch-trigger-examine-timer",
            &[("time", LocArg::from(time))],
        ),
        0,
    );
}

// Удары и попадания.

fn whitelist_pass_or_null(
    world: &World,
    whitelist: Option<&EntityWhitelist>,
    entity: Entity,
) -> bool {
    whitelist.is_none_or(|w| w.is_valid(world, entity))
}

fn attack_whitelist(world: &World, node: Entity) -> Option<EntityWhitelist> {
    world
        .get::<XatInteractAttack>(node)
        .and_then(|c| c.whitelist.clone())
}

/// Задать число нужных касаний (`SetMaxCount`).
fn set_attack_max_count(world: &mut World, node: Entity) {
    let Some(range) = world
        .get::<XatInteractAttack>(node)
        .map(|c| c.interaction_count)
    else {
        return;
    };
    let rolled = next(range, world);
    if let Some(mut c) = world.get_mut::<XatInteractAttack>(node) {
        let max = *c.max_count.get_or_insert(rolled);
        c.count.get_or_insert(max);
    }
}

/// Отсчитать касание (`DoTriggerCountdown`): `true`, когда касаний хватило.
fn attack_countdown(
    world: &mut World,
    node: Entity,
    artifact: Entity,
    user: Option<Entity>,
) -> bool {
    if world
        .get::<XatInteractAttack>(node)
        .is_some_and(|c| c.max_count.is_none() || c.count.is_none())
    {
        set_attack_max_count(world, node);
    }
    let (remaining, popup) = {
        let Some(mut c) = world.get_mut::<XatInteractAttack>(node) else {
            return false;
        };
        let remaining = c.count.unwrap_or_default() - 1;
        c.count = Some(remaining);
        if remaining <= 0 {
            c.count = c.max_count;
        }
        (remaining, c.insufficient_interaction_popup.clone())
    };
    if remaining > 0 {
        if let Some(key) = popup {
            let message = loc(world, &key, &[]);
            match user {
                Some(user) => world.popup_entity_for(&message, artifact, user, PopupType::Small),
                None => world.popup_entity(&message, artifact, PopupType::Small),
            }
        }
        return false;
    }
    true
}

fn on_attacked(world: &mut World, artifact: Entity, node: Entity, event: &mut Attacked) {
    let whitelist = attack_whitelist(world, node);
    if whitelist_pass_or_null(world, whitelist.as_ref(), event.used)
        && attack_countdown(world, node, artifact, Some(event.user))
    {
        trigger(world, artifact, node);
    }
}

fn on_start_collide(world: &mut World, artifact: Entity, node: Entity, event: &mut StartCollide) {
    let whitelist = attack_whitelist(world, node);
    if whitelist_pass_or_null(world, whitelist.as_ref(), event.other_entity)
        && attack_countdown(world, node, artifact, Some(event.other_entity))
    {
        trigger(world, artifact, node);
    }
}

fn on_hitscan(world: &mut World, artifact: Entity, node: Entity, event: &mut HitscanRaycastStrike) {
    let whitelist = attack_whitelist(world, node);
    let data = event.data;
    if (whitelist_pass_or_null(world, whitelist.as_ref(), data.hitscan)
        || whitelist_pass_or_null(world, whitelist.as_ref(), data.gun))
        && attack_countdown(world, node, artifact, data.shooter)
    {
        trigger(world, artifact, node);
    }
}

// Подношения.

fn set_interact_with_max_count(world: &mut World, node: Entity) {
    let Some(range) = world
        .get::<XatInteractWith>(node)
        .map(|c| c.interaction_count)
    else {
        return;
    };
    let rolled = next(range, world);
    if let Some(mut c) = world.get_mut::<XatInteractWith>(node) {
        let max = *c.max_count.get_or_insert(rolled);
        c.count.get_or_insert(max);
    }
}

fn on_interact_with(world: &mut World, artifact: Entity, node: Entity, event: &mut InteractUsing) {
    let Some(c) = world.get::<XatInteractWith>(node).cloned() else {
        return;
    };
    if !whitelist_pass_or_null(world, c.whitelist.as_ref(), event.used) {
        return;
    }
    if let Some(sound) = &c.start_trigger_sound {
        world.play_entity(sound, artifact, Some(event.user));
    }
    let mut args = DoAfterArgs::new(
        event.user,
        c.interaction_time,
        Some(artifact),
        Some(event.used),
        Some(artifact),
    );
    args.need_hand = true;
    args.break_on_move = true;
    world.try_start_do_after(args, XatInteractWithDoAfter { node });
}

fn on_interact_with_done(
    world: &mut World,
    artifact: Entity,
    node: Entity,
    event: &mut DoAfterDone<XatInteractWithDoAfter>,
) {
    if event.cancelled || event.event.node != node {
        return;
    }
    let Some(used) = event.used else {
        return;
    };
    if world
        .get::<XatInteractWith>(node)
        .is_some_and(|c| c.max_count.is_none() || c.count.is_none())
    {
        set_interact_with_max_count(world, node);
    }
    let Some(c) = world.get::<XatInteractWith>(node).cloned() else {
        return;
    };
    if let Some(sound) = &c.success_trigger_sound {
        world.play_entity(sound, artifact, Some(event.user));
    }
    let amount = world.stack_count(used);
    let count = c.count.unwrap_or_default();
    if c.destroy_after {
        if world.get::<Stack>(used).is_some() && amount > count {
            world.reduce_stack(used, count);
        } else {
            world.queue_delete(used);
        }
    }
    let remaining = count - amount;
    if remaining > 0 {
        if let Some(mut c) = world.get_mut::<XatInteractWith>(node) {
            c.count = Some(remaining);
        }
        if let Some(key) = &c.insufficient_interaction_popup {
            let message = loc(world, key, &[]);
            world.popup_entity_for(&message, artifact, event.user, PopupType::Small);
        }
        return;
    }
    if let Some(mut c) = world.get_mut::<XatInteractWith>(node) {
        c.count = Some(remaining);
    }
    trigger(world, artifact, node);
    if let Some(mut c) = world.get_mut::<XatInteractWith>(node) {
        c.count = c.max_count;
    }
    event.handled = true;
}

// Касания.

fn on_pull(world: &mut World, artifact: Entity, node: Entity, _: &mut PullStarted) {
    trigger(world, artifact, node);
}

fn on_interaction_attacked(world: &mut World, artifact: Entity, node: Entity, _: &mut Attacked) {
    trigger(world, artifact, node);
}

fn on_interact_hand(world: &mut World, artifact: Entity, node: Entity, event: &mut InteractHand) {
    if event.handled {
        return;
    }
    event.handled = true;
    trigger(world, artifact, node);
}

fn on_land(world: &mut World, artifact: Entity, node: Entity, _: &mut Land) {
    trigger(world, artifact, node);
}

fn on_microwaved(world: &mut World, artifact: Entity, node: Entity, _: &mut BeingMicrowaved) {
    trigger(world, artifact, node);
}

fn on_shock(world: &mut World, artifact: Entity, node: Entity, _: &mut ElectrocutionAttempt) {
    trigger(world, artifact, node);
}

// Реагенты и выносливость.

fn on_reaction(world: &mut World, artifact: Entity, node: Entity, event: &mut ReactionEntity) {
    let Some(c) = world.get::<XatReactive>(node).cloned() else {
        return;
    };
    if !c.reaction_methods.contains(&event.method)
        || event.quantity < c.min_quantity
        || !c.reagents.contains(&event.reagent)
    {
        return;
    }
    if !c.reactive_groups.is_empty() {
        let effects = crate::reactive::reagent_reactive_effects(world, &event.reagent);
        let has_group = c.reactive_groups.iter().any(|group| {
            effects
                .iter()
                .find(|(g, _)| g == group)
                .is_some_and(|(_, entry)| entry.methods.contains(&event.method))
        });
        if !has_group {
            return;
        }
    }
    trigger(world, artifact, node);
}

fn on_stamina(world: &mut World, artifact: Entity, node: Entity, event: &mut BeforeStaminaDamage) {
    if event.value <= 0.0 {
        return;
    }
    let (reached, popup) = {
        let Some(mut c) = world.get_mut::<XatStaminaDamageThresholdReached>(node) else {
            return;
        };
        c.accumulated_damage += event.value;
        let reached = c.accumulated_damage >= c.damage_needed;
        if reached {
            c.accumulated_damage = 0.0;
        }
        (reached, c.insufficient_damage_popup.clone())
    };
    if reached {
        trigger(world, artifact, node);
    } else if let Some(key) = popup {
        let message = loc(world, &key, &[]);
        world.popup_entity(&message, artifact, PopupType::Small);
    }
}

// Инструменты.

fn on_tool_interact(world: &mut World, artifact: Entity, node: Entity, event: &mut InteractUsing) {
    if world.get::<Tool>(event.used).is_none() {
        return;
    }
    let Some(c) = world.get::<XatToolUse>(node).cloned() else {
        return;
    };
    event.handled = world.use_tool(
        event.used,
        event.user,
        Some(artifact),
        f64::from(c.delay),
        &[c.required_tool.as_str()],
        XatToolUseDoAfter { node },
        c.fuel,
    );
}

fn on_tool_done(
    world: &mut World,
    artifact: Entity,
    node: Entity,
    event: &mut DoAfterDone<XatToolUseDoAfter>,
) {
    if event.cancelled || event.event.node != node {
        return;
    }
    trigger(world, artifact, node);
    event.handled = true;
}

// Магнит.

fn on_magnet_activated(world: &mut World, event: &mut SalvageMagnetActivated) {
    let Some(magnet) = world.map_coordinates(event.magnet) else {
        return;
    };
    for_each_triggerable::<XatMagnet>(world, |world, artifact, node| {
        let range = world.get::<XatMagnet>(node).map_or(0.0, |c| c.magnet_range);
        if world.map_coordinates(artifact).is_some_and(|at| {
            at.map == magnet.map && (at.position - magnet.position).length() <= range
        }) {
            trigger(world, artifact, node);
        }
    });
}

// Проверки каждый тик.

/// Воздух клетки под артефактом (`GetTileMixture`).
fn tile_mixture_of(world: &World, artifact: Entity) -> Option<&GasMixture> {
    let transform = world.get::<Transform>(artifact)?;
    let grid = transform.grid()?;
    let level = transform.level();
    let position = world.world_transform(artifact)?.position;
    let local = world.world_transform(grid)?.to_local(position);
    crate::atmos::tile_mixture(world, grid, TileCoord::containing(local, level))
}

fn comp_nearby(world: &mut World, artifact: Entity, node: Entity) {
    let (Some(c), Some(at)) = (
        world.get::<XatCompNearby>(node).cloned(),
        world.map_coordinates(artifact),
    ) else {
        return;
    };
    let found = crate::singularity::entities_in_range_at(world, at, c.radius, None)
        .into_iter()
        .filter(|e| has_component_named(world, *e, &c.require_component_with_name))
        .count();
    if found as i32 >= c.count {
        trigger(world, artifact, node);
    }
}

fn gas(world: &mut World, artifact: Entity, node: Entity) {
    let Some(c) = world.get::<XatGas>(node).cloned() else {
        return;
    };
    let Some(moles) = tile_mixture_of(world, artifact)
        .map(|mixture| gas_index(&c.target_gas).map_or(0.0, |index| mixture.moles[index]))
    else {
        return;
    };
    let fire = if c.should_be_present {
        moles >= c.moles
    } else {
        moles <= c.moles
    };
    if fire {
        trigger(world, artifact, node);
    }
}

fn pressure(world: &mut World, artifact: Entity, node: Entity) {
    let Some(c) = world.get::<XatPressure>(node).cloned() else {
        return;
    };
    let Some(pressure) = tile_mixture_of(world, artifact).map(GasMixture::pressure) else {
        return;
    };
    if c.max_pressure_threshold.is_some_and(|max| pressure >= max)
        || c.min_pressure_threshold.is_some_and(|min| pressure <= min)
    {
        trigger(world, artifact, node);
    }
}

fn temperature(world: &mut World, artifact: Entity, node: Entity) {
    let Some(c) = world.get::<XatTemperature>(node).cloned() else {
        return;
    };
    let Some(current) = tile_mixture_of(world, artifact).map(GasMixture::temperature) else {
        return;
    };
    let fire = if c.trigger_on_higher_temp {
        current >= c.target_temperature
    } else {
        current <= c.target_temperature
    };
    if fire {
        trigger(world, artifact, node);
    }
}

/// Включённые магнитные ботинки рядом (`XATMagnetSystem.UpdateXAT`). Ботинки узнаются по
/// компоненту `Magboots` в прототипе.
fn magboots(world: &mut World, artifact: Entity, node: Entity) {
    let (Some(range), Some(at)) = (
        world.get::<XatMagnet>(node).map(|c| c.magboots_range),
        world.map_coordinates(artifact),
    ) else {
        return;
    };
    let active = crate::singularity::entities_in_range_at(world, at, range, None)
        .into_iter()
        .any(|e| {
            has_component_named(world, e, "Magboots")
                && world.get::<ItemToggle>(e).is_some_and(|t| t.activated)
        });
    if active {
        trigger(world, artifact, node);
    }
}

fn timer(world: &mut World, artifact: Entity, node: Entity) {
    if world
        .get::<XatTimer>(node)
        .is_some_and(|c| now(world) >= c.next_activation)
    {
        trigger(world, artifact, node);
    }
}

fn next_delay(world: &mut World, node: Entity) -> f64 {
    let range = world
        .get::<XatTimer>(node)
        .map(|c| c.possible_delay_in_seconds)
        .unwrap_or_default();
    f64::from(next(range, world))
}

fn update(world: &mut World) {
    for_each_triggerable::<XatCompNearby>(world, comp_nearby);
    for_each_triggerable::<XatGas>(world, gas);
    for_each_triggerable::<XatMagnet>(world, magboots);
    for_each_triggerable::<XatPressure>(world, pressure);
    for_each_triggerable::<XatTemperature>(world, temperature);
    for_each_triggerable::<XatTimer>(world, timer);
    // Сдвиг таймеров — для всех, даже тех, кто не может сработать.
    let current = now(world);
    let due: Vec<Entity> = world
        .query::<(Entity, &XatTimer)>()
        .iter(world)
        .filter(|(_, t)| current >= t.next_activation)
        .map(|(e, _)| e)
        .collect();
    for node in due {
        let delay = next_delay(world, node);
        if let Some(mut t) = world.get_mut::<XatTimer>(node) {
            t.next_activation += delay;
        }
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component_as::<XatCompNearby>("XATCompNearby");
    world.register_data_component_as::<XatDamageThresholdReached>("XATDamageThresholdReached");
    world.register_data_component_as::<XatDeath>("XATDeath");
    world.register_data_component_as::<XatExaminableText>("XATExaminableText");
    world.register_data_component_as::<XatExamine>("XATExamine");
    world.register_data_component_as::<XatInteractAttack>("XATInteractAttack");
    world.register_data_component_as::<XatInteractWith>("XATInteractWith");
    world.register_data_component_as::<XatInteraction>("XATInteraction");
    world.register_data_component_as::<XatItemLand>("XATItemLand");
    world.register_data_component_as::<XatMicrowave>("XATMicrowave");
    world.register_data_component_as::<XatReactive>("XATReactive");
    world.register_data_component_as::<XatShock>("XATShock");
    world.register_data_component_as::<XatStaminaDamageThresholdReached>(
        "XATStaminaDamageThresholdReached",
    );
    world.register_data_component_as::<XatTimer>("XATTimer");
    world.register_data_component_as::<XatToolUse>("XATToolUse");
    world.register_data_component_as::<XatGas>("XATGas");
    world.register_data_component_as::<XatMagnet>("XATMagnet");
    world.register_data_component_as::<XatPressure>("XATPressure");
    world.register_data_component_as::<XatTemperature>("XATTemperature");
    if !side.is_server() {
        return;
    }
    crate::tools::register_tool_event::<XatToolUseDoAfter>(world);
    relay::<DamageDealt>(world);
    relay::<InteractUsing>(world);
    relay::<PullStarted>(world);
    relay::<Attacked>(world);
    relay::<DoAfterDone<XatToolUseDoAfter>>(world);
    relay::<InteractHand>(world);
    relay::<ReactionEntity>(world);
    relay::<Land>(world);
    relay::<BeingMicrowaved>(world);
    relay::<DoAfterDone<XatInteractWithDoAfter>>(world);
    relay::<ElectrocutionAttempt>(world);
    relay::<StartCollide>(world);
    relay::<HitscanRaycastStrike>(world);
    relay::<BeforeStaminaDamage>(world);
    relay::<Examined>(world);

    on_relayed::<XatDamageThresholdReached, DamageDealt>(world, on_damage);
    world.subscribe_broadcast::<MobStateChanged>(on_mob_state_changed);
    on_relayed::<XatExaminableText, Examined>(world, on_examinable_text);
    on_relayed::<XatExamine, Examined>(world, on_examine);
    world.subscribe::<XatInteractAttack, MapInit>(|world, node, _| {
        set_attack_max_count(world, node);
    });
    on_relayed::<XatInteractAttack, Attacked>(world, on_attacked);
    on_relayed::<XatInteractAttack, StartCollide>(world, on_start_collide);
    on_relayed::<XatInteractAttack, HitscanRaycastStrike>(world, on_hitscan);
    world.subscribe::<XatInteractWith, MapInit>(|world, node, _| {
        set_interact_with_max_count(world, node);
    });
    on_relayed::<XatInteractWith, InteractUsing>(world, on_interact_with);
    on_relayed::<XatInteractWith, DoAfterDone<XatInteractWithDoAfter>>(
        world,
        on_interact_with_done,
    );
    on_relayed::<XatInteraction, PullStarted>(world, on_pull);
    on_relayed::<XatInteraction, Attacked>(world, on_interaction_attacked);
    on_relayed::<XatInteraction, InteractHand>(world, on_interact_hand);
    on_relayed::<XatItemLand, Land>(world, on_land);
    on_relayed::<XatMicrowave, BeingMicrowaved>(world, on_microwaved);
    on_relayed::<XatReactive, ReactionEntity>(world, on_reaction);
    on_relayed::<XatShock, ElectrocutionAttempt>(world, on_shock);
    on_relayed::<XatStaminaDamageThresholdReached, BeforeStaminaDamage>(world, on_stamina);
    world.subscribe::<XatTimer, MapInit>(|world, node, _| {
        let delay = next_delay(world, node);
        let at = now(world) + delay;
        if let Some(mut t) = world.get_mut::<XatTimer>(node) {
            t.next_activation = at;
        }
    });
    on_relayed::<XatTimer, Examined>(world, on_timer_examine);
    on_relayed::<XatToolUse, InteractUsing>(world, on_tool_interact);
    on_relayed::<XatToolUse, DoAfterDone<XatToolUseDoAfter>>(world, on_tool_done);
    world.subscribe_broadcast::<SalvageMagnetActivated>(on_magnet_activated);
    world.add_game_systems(Update, update);
}

#[cfg(test)]
mod tests;
