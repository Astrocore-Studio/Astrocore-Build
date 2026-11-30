//! Ксеноартефакты: артефакт держит в контейнере узлы-сущности (эффект — компоненты узла,
//! триггер — компоненты прототипа-триггера, добавленные узлу) и ориентированный граф между
//! ними (номера вершин и матрица смежности). Узел заперт, пока его не разблокируют: триггер
//! узла, у которого все прямые предшественники открыты, переводит артефакт в состояние
//! разблокировки (6 с, +10 с за каждый подходящий узел); к концу состояния открывается узел,
//! чьи предшественники вместе с ним — ровно сработавшие узлы (с артефексиумом — любой, кому не
//! хватает одного), он срабатывает; после — передышка 5 с. Активные узлы — открытые без
//! открытых последователей; активация артефакта (в руке, по цели, «использовать», своим
//! действием) срабатывает все активные узлы, тратя их прочность (с паузой использования).
//! Ценность узла для исследований растёт с числом предшественников и зависит от прочности;
//! цена артефакта — доля ценности открытых узлов. При появлении граф строится: сегменты по
//! 5–8 узлов, слои по 1–3 со связями к случайным узлам прошлого слоя, триггеры без повторов
//! (по таблице с исключением), эффекты по таблице; несвязанные части сегмента связываются.
//! Образец — `SharedXenoArtifactSystem` (`Graph`, `Node`, `Unlock`, `XAT`, `XAE`),
//! `XenoArtifactSystem` (`ProcGen`), `XenoArtifactComponent`, `XenoArtifactNodeComponent`,
//! `XenoArtifactUnlockingComponent`, `BaseXATSystem`, `BaseXAESystem` SS14 @ 2f4a2aad.
//!
//! Как в SS14: при смене структуры графа идущая разблокировка отменяется; повторная
//! разблокировка того же узла не отменяет триггер. Отличие: граф (номера вершин и связи) не
//! пишется в файл карты — артефакты строят граф при появлении; множества узлов упорядочены
//! по номеру (в SS14 — без порядка). Нет пока: эффектов (следующим шагом); триггеры — в
//! [`crate::xeno_triggers`].

use std::collections::BTreeSet;

use astrocore_audio::{AudioParams, AudioWorldExt, SoundSpecifier};
use astrocore_data::DataNode;
use astrocore_ecs::{
    ComponentRemove, ComponentStartup, EventWorldExt, GameTime, GameWorldExt, MapInit,
    RegistryWorldExt, Update,
};
use astrocore_map::{
    ContainerKind, ContainerWorldExt, EntityCoordinates, MapWorldExt, SpawnWorldExt,
    TransformWorldExt,
};
use astrocore_prototypes::Prototypes;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::actions::{ActionEvent, ActionsWorldExt};
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::destructible::MinMax;
use crate::examine::loc;
use crate::interaction::{ActivateInWorld, AfterInteract, UseInHand};
use crate::popups::{PopupType, PopupWorldExt};
use crate::pricing::PriceCalculation;

/// Контейнер узлов (`NodeContainerId`).
pub const NODE_CONTAINER: &str = "node-container";

fn yes() -> bool {
    true
}
fn tenth() -> f32 {
    0.1
}
fn six() -> f64 {
    6.0
}
fn ten() -> f64 {
    10.0
}
fn five() -> f64 {
    5.0
}
fn node_count() -> MinMax {
    MinMax {
        min: 10.0,
        max: 16.0,
    }
}
fn segment_size() -> MinMax {
    MinMax { min: 5.0, max: 8.0 }
}
fn per_layer() -> MinMax {
    MinMax { min: 1.0, max: 3.0 }
}
fn scatter() -> MinMax {
    MinMax { min: 0.0, max: 2.0 }
}
fn nested(table: &str) -> DataNode {
    let text = format!("!type:NestedSelector\ntableId: {table}\n");
    astrocore_data::parse_yaml(&text).expect("таблица по умолчанию")
}
fn effects_table() -> DataNode {
    nested("XenoArtifactEffectsDefaultTable")
}
fn triggers_table() -> DataNode {
    nested("XenoArtifactTriggerDefaultTable")
}
fn force_activation_sound() -> Option<SoundSpecifier> {
    Some(
        SoundSpecifier::collection("ArtifactForceActivation").with_params(AudioParams {
            variation: Some(0.1),
            ..AudioParams::default()
        }),
    )
}
fn self_activate_action() -> String {
    "ActionArtifactActivate".into()
}
fn msg(key: &'static str) -> impl Fn() -> Option<String> {
    move || Some(key.to_owned())
}
fn unlock_begin() -> Option<String> {
    msg("artifact-unlock-state-begin")()
}
fn unlock_continue() -> Option<String> {
    msg("artifact-unlock-state-continue")()
}
fn unlock_success() -> Option<String> {
    msg("artifact-unlock-state-end-success")()
}
fn unlock_failure() -> Option<String> {
    msg("artifact-unlock-state-end-failure")()
}
fn five_durability() -> i32 {
    5
}
fn decrease() -> MinMax {
    MinMax { min: 0.0, max: 2.0 }
}
fn base_points() -> f32 {
    4000.0
}

/// Ксеноартефакт (`XenoArtifactComponent`). Времена — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XenoArtifact {
    #[serde(default = "yes")]
    pub is_generation_required: bool,
    /// Активные узлы (не данные).
    #[serde(skip)]
    pub cached_active_nodes: Vec<Entity>,
    /// Связные части графа (не данные).
    #[serde(skip)]
    pub cached_segments: Vec<Vec<Entity>>,
    #[serde(default)]
    pub suppressed: bool,
    #[serde(default = "tenth")]
    pub price_multiplier: f32,
    #[serde(default = "six", deserialize_with = "crate::signal_timer::seconds")]
    pub unlock_state_duration: f64,
    #[serde(default = "ten", deserialize_with = "crate::signal_timer::seconds")]
    pub unlock_state_increment_per_node: f64,
    #[serde(default = "five", deserialize_with = "crate::signal_timer::seconds")]
    pub unlock_state_refractory: f64,
    #[serde(default)]
    pub next_unlock_time: f64,
    /// Вершины графа: узел или пусто (не данные).
    #[serde(skip)]
    pub node_vertices: Vec<Option<Entity>>,
    /// Матрица смежности: `[из][в]` (не данные).
    #[serde(skip)]
    pub node_adjacency_matrix: Vec<Vec<bool>>,
    #[serde(default = "node_count")]
    pub node_count: MinMax,
    #[serde(default = "segment_size")]
    pub segment_size: MinMax,
    #[serde(default = "per_layer")]
    pub nodes_per_segment_layer: MinMax,
    #[serde(default = "scatter")]
    pub scatter_per_layer: MinMax,
    #[serde(default = "effects_table")]
    pub effects_table: DataNode,
    #[serde(default = "triggers_table")]
    pub triggers_table: DataNode,
    #[serde(
        default = "force_activation_sound",
        rename = "forceActivationSoundSpecifier"
    )]
    pub force_activation_sound: Option<SoundSpecifier>,
    #[serde(default = "self_activate_action")]
    pub self_activate_action: String,
    #[serde(default = "unlock_begin")]
    pub unlock_begin_msg: Option<String>,
    #[serde(default = "unlock_continue")]
    pub unlock_continue_msg: Option<String>,
    #[serde(default = "unlock_success")]
    pub unlock_success_msg: Option<String>,
    #[serde(default = "unlock_failure")]
    pub unlock_failure_msg: Option<String>,
    /// Сущности, привязанные к артефакту (не данные).
    #[serde(skip)]
    pub attached_entities: BTreeSet<Entity>,
}

/// Узел артефакта (`XenoArtifactNodeComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XenoArtifactNode {
    #[serde(default)]
    pub depth: i32,
    #[serde(default = "yes")]
    pub locked: bool,
    #[serde(default)]
    pub trigger_tip: Option<String>,
    #[serde(skip)]
    pub attached: Option<Entity>,
    #[serde(default)]
    pub durability: i32,
    #[serde(default = "five_durability")]
    pub max_durability: i32,
    #[serde(default = "decrease")]
    pub max_durability_can_decrease_by: MinMax,
    #[serde(default = "base_points")]
    pub base_point_value: f32,
    #[serde(default)]
    pub research_value: i32,
    #[serde(default)]
    pub consumed_research_value: i32,
}

impl XenoArtifactNode {
    /// Прочность кончилась (`Degraded`).
    pub fn degraded(&self) -> bool {
        self.durability <= 0
    }
}

/// Артефакт разблокируется (`XenoArtifactUnlockingComponent`). Секунды.
#[derive(Component, Debug, Clone, PartialEq)]
pub struct XenoArtifactUnlocking {
    pub triggered_node_indexes: BTreeSet<usize>,
    pub end_time: f64,
    pub artifexium_applied: bool,
    pub unlock_activation_successful_sound: SoundSpecifier,
    pub unlock_activation_failed_sound: Option<SoundSpecifier>,
}

impl XenoArtifactUnlocking {
    fn new(end_time: f64) -> Self {
        Self {
            triggered_node_indexes: BTreeSet::new(),
            end_time,
            artifexium_applied: false,
            unlock_activation_successful_sound: SoundSpecifier::collection(
                "ArtifactUnlockingActivationSuccess",
            )
            .with_params(AudioParams {
                variation: Some(0.1),
                volume: 3.0,
                ..AudioParams::default()
            }),
            unlock_activation_failed_sound: Some(
                SoundSpecifier::collection("ArtifactUnlockActivationFailure").with_params(
                    AudioParams {
                        variation: Some(0.1),
                        ..AudioParams::default()
                    },
                ),
            ),
        }
    }
}

// События.

/// Узел сработал (`XenoArtifactNodeActivatedEvent`). На узле.
#[derive(Debug, Clone, Copy)]
pub struct XenoArtifactNodeActivated {
    pub artifact: Entity,
    pub node: Entity,
    pub user: Option<Entity>,
    pub target: Option<Entity>,
    pub coordinates: EntityCoordinates,
}

/// Артефакт сработал (`XenoArtifactActivatedEvent`). На артефакте.
#[derive(Debug, Clone, Copy)]
pub struct XenoArtifactActivated {
    pub artifact: Entity,
    pub user: Option<Entity>,
    pub target: Option<Entity>,
    pub coordinates: EntityCoordinates,
}

/// Разблокировка началась (`ArtifactUnlockingStartedEvent`). На артефакте.
#[derive(Debug, Clone, Copy)]
pub struct ArtifactUnlockingStarted;

/// Разблокировка закончилась (`ArtifactUnlockingFinishedEvent`). На артефакте.
#[derive(Debug, Clone, Copy)]
pub struct ArtifactUnlockingFinished {
    pub unlocked_node: Option<Entity>,
}

/// Артефакт уничтожен (`XenoArtifactDestroyedEvent`). На привязанных сущностях.
#[derive(Debug, Clone, Copy)]
pub struct XenoArtifactDestroyed;

/// Событие артефакта, переданное узлам (`XenoArchNodeRelayedEvent<T>`).
#[derive(Debug, Clone)]
pub struct XenoArchNodeRelayed<E> {
    pub artifact: Entity,
    pub args: E,
}

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

fn artifact(world: &World, entity: Entity) -> Option<&XenoArtifact> {
    world.get::<XenoArtifact>(entity)
}

// Граф.

/// Узел по номеру вершины (`TryGetNode`).
pub fn node_at(world: &World, artifact: Entity, index: usize) -> Option<Entity> {
    let node = (*self::artifact(world, artifact)?.node_vertices.get(index)?)?;
    world.get::<XenoArtifactNode>(node).map(|_| node)
}

/// Номер вершины узла (`TryGetIndex`).
pub fn index_of(world: &World, artifact: Entity, node: Entity) -> Option<usize> {
    let component = self::artifact(world, artifact)?;
    (0..component.node_vertices.len()).find(|i| node_at(world, artifact, *i) == Some(node))
}

/// Все узлы по порядку вершин (`GetAllNodes`).
pub fn all_nodes(world: &World, artifact: Entity) -> Vec<Entity> {
    let Some(component) = self::artifact(world, artifact) else {
        return Vec::new();
    };
    (0..component.node_vertices.len())
        .filter_map(|i| node_at(world, artifact, i))
        .collect()
}

/// Номера занятых вершин (`GetAllNodeIndices`).
pub fn all_node_indices(world: &World, artifact: Entity) -> Vec<usize> {
    self::artifact(world, artifact).map_or_else(Vec::new, |c| {
        c.node_vertices
            .iter()
            .enumerate()
            .filter(|(_, v)| v.is_some())
            .map(|(i, _)| i)
            .collect()
    })
}

/// Прямые предшественники (`GetDirectPredecessorNodes`).
pub fn direct_predecessors(world: &World, artifact: Entity, index: usize) -> BTreeSet<usize> {
    self::artifact(world, artifact).map_or_else(BTreeSet::new, |c| {
        (0..c.node_adjacency_matrix.len())
            .filter(|i| {
                c.node_adjacency_matrix[*i]
                    .get(index)
                    .copied()
                    .unwrap_or(false)
            })
            .collect()
    })
}

/// Прямые последователи (`GetDirectSuccessorNodes`).
pub fn direct_successors(world: &World, artifact: Entity, index: usize) -> BTreeSet<usize> {
    self::artifact(world, artifact).map_or_else(BTreeSet::new, |c| {
        c.node_adjacency_matrix
            .get(index)
            .map(|row| {
                row.iter()
                    .enumerate()
                    .filter(|(_, e)| **e)
                    .map(|(i, _)| i)
                    .collect()
            })
            .unwrap_or_default()
    })
}

/// Все предшественники (`GetPredecessorNodes`).
pub fn predecessors(world: &World, artifact: Entity, index: usize) -> BTreeSet<usize> {
    let mut out = BTreeSet::new();
    for p in direct_predecessors(world, artifact, index) {
        out.insert(p);
        out.extend(predecessors(world, artifact, p));
    }
    out
}

/// Все последователи (`GetSuccessorNodes`).
pub fn successors(world: &World, artifact: Entity, index: usize) -> BTreeSet<usize> {
    let mut out = BTreeSet::new();
    for s in direct_successors(world, artifact, index) {
        out.insert(s);
        out.extend(successors(world, artifact, s));
    }
    out
}

fn nodes_of(world: &World, artifact: Entity, indices: BTreeSet<usize>) -> Vec<Entity> {
    indices
        .into_iter()
        .filter_map(|i| node_at(world, artifact, i))
        .collect()
}

/// Расширить граф (`ResizeNodeGraph`).
pub fn resize_node_graph(world: &mut World, artifact: Entity, size: usize) {
    let Some(mut component) = world.get_mut::<XenoArtifact>(artifact) else {
        return;
    };
    component.node_vertices.resize(size, None);
    component.node_adjacency_matrix.resize(size, Vec::new());
    for row in component.node_adjacency_matrix.iter_mut() {
        row.resize(size, false);
    }
}

/// Добавить связь (`AddEdge`).
pub fn add_edge(world: &mut World, artifact: Entity, from: usize, to: usize, dirty: bool) -> bool {
    let Some(mut component) = world.get_mut::<XenoArtifact>(artifact) else {
        return false;
    };
    let Some(cell) = component
        .node_adjacency_matrix
        .get_mut(from)
        .and_then(|row| row.get_mut(to))
    else {
        return false;
    };
    if *cell {
        return false;
    }
    *cell = true;
    if dirty {
        rebuild_meta_data(world, artifact);
    }
    true
}

/// Убрать связь (`RemoveEdge`).
pub fn remove_edge(
    world: &mut World,
    artifact: Entity,
    from: usize,
    to: usize,
    dirty: bool,
) -> bool {
    let Some(mut component) = world.get_mut::<XenoArtifact>(artifact) else {
        return false;
    };
    let Some(cell) = component
        .node_adjacency_matrix
        .get_mut(from)
        .and_then(|row| row.get_mut(to))
    else {
        return false;
    };
    if !*cell {
        return false;
    }
    *cell = false;
    if dirty {
        rebuild_meta_data(world, artifact);
    }
    true
}

/// Добавить готовый узел (`AddNode`): в контейнер и свободную вершину.
pub fn add_node(world: &mut World, artifact: Entity, node: Entity, dirty: bool) -> bool {
    if self::artifact(world, artifact).is_none() || world.get::<XenoArtifactNode>(node).is_none() {
        return false;
    }
    if let Some(mut n) = world.get_mut::<XenoArtifactNode>(node) {
        n.attached = Some(artifact);
    }
    let index = {
        let vertices = &self::artifact(world, artifact)
            .expect("проверено")
            .node_vertices;
        vertices.iter().position(Option::is_none)
    };
    let index = match index {
        Some(index) => index,
        None => {
            let length = self::artifact(world, artifact)
                .expect("проверено")
                .node_vertices
                .len();
            resize_node_graph(world, artifact, length + 1);
            length
        }
    };
    world.ensure_container(artifact, NODE_CONTAINER, ContainerKind::List);
    let _ = world.force_insert_into_container(node, artifact, NODE_CONTAINER);
    if let Some(mut component) = world.get_mut::<XenoArtifact>(artifact) {
        component.node_vertices[index] = Some(node);
    }
    if dirty {
        rebuild_meta_data(world, artifact);
    }
    true
}

/// Убрать узел (`RemoveNode`): связи, контейнер, вершина.
pub fn remove_node(world: &mut World, artifact: Entity, node: Entity, dirty: bool) -> bool {
    let Some(index) = index_of(world, artifact, node) else {
        return false;
    };
    remove_all_node_edges(world, artifact, index, false);
    let _ = world.remove_from_container(node, None);
    if let Some(mut n) = world.get_mut::<XenoArtifactNode>(node) {
        n.attached = None;
    }
    if let Some(mut component) = world.get_mut::<XenoArtifact>(artifact) {
        component.node_vertices[index] = None;
    }
    if dirty {
        rebuild_meta_data(world, artifact);
    }
    true
}

/// Убрать все связи узла (`RemoveAllNodeEdges`).
pub fn remove_all_node_edges(world: &mut World, artifact: Entity, index: usize, dirty: bool) {
    for p in direct_predecessors(world, artifact, index) {
        remove_edge(world, artifact, p, index, false);
    }
    for s in direct_successors(world, artifact, index) {
        remove_edge(world, artifact, index, s, false);
    }
    if dirty {
        rebuild_meta_data(world, artifact);
    }
}

/// Создать узел (`CreateNode`): эффект — прототип узла, триггер — компоненты прототипа.
pub fn create_node(
    world: &mut World,
    artifact: Entity,
    effect: &str,
    trigger: &str,
    depth: i32,
) -> Option<Entity> {
    // Узел появляется внутри артефакта (в SS14 — в пустоте, затем в контейнер).
    let node = world
        .spawn_attached(
            effect,
            EntityCoordinates::new(artifact, astrocore_math::Vec2::ZERO),
        )
        .ok()?;
    if world.get::<XenoArtifactNode>(node).is_none() {
        world.entity_mut(node).insert(default_node());
    }
    add_node(world, artifact, node, false);
    let tip = world
        .get_resource::<astrocore_loc::EntityNames>()
        .and_then(|n| n.get(trigger)?.name.clone());
    if let Some(mut n) = world.get_mut::<XenoArtifactNode>(node) {
        n.depth = depth;
        n.trigger_tip = tip;
    }
    crate::job_specials::add_prototype_components(world, node, trigger, true);
    Some(node)
}

fn default_node() -> XenoArtifactNode {
    XenoArtifactNode {
        depth: 0,
        locked: true,
        trigger_tip: None,
        attached: None,
        durability: 0,
        max_durability: 5,
        max_durability_can_decrease_by: decrease(),
        base_point_value: 4000.0,
        research_value: 0,
        consumed_research_value: 0,
    }
}

// Узлы.

/// Все прямые предшественники открыты (`HasUnlockedPredecessor`).
pub fn has_unlocked_predecessor(world: &World, artifact: Entity, node: Entity) -> bool {
    let Some(index) = index_of(world, artifact, node) else {
        return true;
    };
    nodes_of(world, artifact, direct_predecessors(world, artifact, index))
        .into_iter()
        .all(|p| world.get::<XenoArtifactNode>(p).is_some_and(|n| !n.locked))
}

/// Активен ли узел (`IsNodeActive`).
pub fn is_node_active(world: &World, artifact: Entity, node: Entity) -> bool {
    self::artifact(world, artifact).is_some_and(|c| c.cached_active_nodes.contains(&node))
}

/// Активные узлы (`GetActiveNodes`).
pub fn active_nodes(world: &World, artifact: Entity) -> Vec<Entity> {
    self::artifact(world, artifact).map_or_else(Vec::new, |c| c.cached_active_nodes.clone())
}

/// Ценность узла для исследований (`GetResearchValue`): запертый — ноль.
pub fn research_value(world: &World, node: Entity) -> i32 {
    world.get::<XenoArtifactNode>(node).map_or(0, |n| {
        if n.locked {
            0
        } else {
            (n.research_value - n.consumed_research_value).max(0)
        }
    })
}

/// Сколько ценности уже забрано (`SetConsumedResearchValue`).
pub fn set_consumed_research_value(world: &mut World, node: Entity, value: i32) {
    if let Some(mut n) = world.get_mut::<XenoArtifactNode>(node) {
        n.consumed_research_value = value;
    }
}

/// Номер узла из трёх цифр (`GetNodeId`).
pub fn node_id(world: &World, node: Entity) -> String {
    let id = world
        .get::<crate::name_identifier::NameIdentifier>(node)
        .map_or(0, |n| n.identifier.max(0));
    format!("{id:03}")
}

/// Открыть узел (`SetNodeUnlocked`).
pub fn set_node_unlocked(world: &mut World, artifact: Entity, node: Entity) {
    let Some(mut n) = world.get_mut::<XenoArtifactNode>(node) else {
        return;
    };
    if !n.locked {
        return;
    }
    n.locked = false;
    rebuild_cached_active_nodes(world, artifact);
}

/// Изменить прочность (`AdjustNodeDurability`).
pub fn adjust_node_durability(world: &mut World, node: Entity, delta: i32) {
    if let Some(current) = world.get::<XenoArtifactNode>(node).map(|n| n.durability) {
        set_node_durability(world, node, current + delta);
    }
}

/// Задать прочность (`SetNodeDurability`).
pub fn set_node_durability(world: &mut World, node: Entity, durability: i32) {
    let Some(mut n) = world.get_mut::<XenoArtifactNode>(node) else {
        return;
    };
    n.durability = durability.clamp(0, n.max_durability);
    update_node_research_value(world, node);
}

/// Ценность узла (`UpdateNodeResearchValue`): растёт с числом предшественников; у активного
/// узла прочность снижает её, у прочих — повышает.
pub fn update_node_research_value(world: &mut World, node: Entity) {
    let Some(component) = world.get::<XenoArtifactNode>(node).cloned() else {
        return;
    };
    let Some(artifact) = component
        .attached
        .filter(|a| self::artifact(world, *a).is_some())
    else {
        if let Some(mut n) = world.get_mut::<XenoArtifactNode>(node) {
            n.research_value = 0;
        }
        return;
    };
    let active = active_nodes(world, artifact);
    let durability_effect =
        (component.durability as f32 / component.max_durability.max(1) as f32).powi(2);
    let multiplier = if active.contains(&node) {
        1.0 - durability_effect
    } else {
        1.0 + durability_effect
    };
    let count =
        index_of(world, artifact, node).map_or(0, |i| predecessors(world, artifact, i).len());
    let value = 1.25f64.powf((count as f64).powf(1.5))
        * f64::from(component.base_point_value)
        * f64::from(multiplier);
    if let Some(mut n) = world.get_mut::<XenoArtifactNode>(node) {
        n.research_value = value as i32;
    }
}

/// Пересобрать активные узлы (`RebuildCachedActiveNodes`): открытые без открытых
/// последователей.
pub fn rebuild_cached_active_nodes(world: &mut World, artifact: Entity) {
    let mut active = Vec::new();
    for node in all_nodes(world, artifact) {
        if world.get::<XenoArtifactNode>(node).is_none_or(|n| n.locked) {
            continue;
        }
        let index = index_of(world, artifact, node).expect("узел артефакта");
        let successor_unlocked =
            nodes_of(world, artifact, direct_successors(world, artifact, index))
                .into_iter()
                .any(|s| world.get::<XenoArtifactNode>(s).is_some_and(|n| !n.locked));
        if !successor_unlocked {
            active.push(node);
        }
    }
    if let Some(mut component) = world.get_mut::<XenoArtifact>(artifact) {
        component.cached_active_nodes = active;
    }
}

/// Связные части из узлов (`GetSegmentsFromNodes`).
pub fn segments_from_nodes(world: &World, artifact: Entity, nodes: &[Entity]) -> Vec<Vec<Entity>> {
    let mut out: Vec<Vec<Entity>> = Vec::new();
    for node in nodes {
        let mut segment = Vec::new();
        segment_recursive(world, artifact, *node, &mut segment, &out);
        if !segment.is_empty() {
            out.push(segment);
        }
    }
    out
}

fn segment_recursive(
    world: &World,
    artifact: Entity,
    node: Entity,
    segment: &mut Vec<Entity>,
    others: &[Vec<Entity>],
) {
    if others.iter().any(|s| s.contains(&node)) || segment.contains(&node) {
        return;
    }
    segment.push(node);
    let Some(index) = index_of(world, artifact, node) else {
        return;
    };
    for p in nodes_of(world, artifact, direct_predecessors(world, artifact, index)) {
        segment_recursive(world, artifact, p, segment, others);
    }
    for s in nodes_of(world, artifact, direct_successors(world, artifact, index)) {
        segment_recursive(world, artifact, s, segment, others);
    }
}

/// Пересобрать сводку графа (`RebuildXenoArtifactMetaData`).
pub fn rebuild_meta_data(world: &mut World, artifact: Entity) {
    if self::artifact(world, artifact).is_none() {
        return;
    }
    rebuild_cached_active_nodes(world, artifact);
    let nodes = all_nodes(world, artifact);
    let segments = segments_from_nodes(world, artifact, &nodes);
    if let Some(mut component) = world.get_mut::<XenoArtifact>(artifact) {
        component.cached_segments = segments;
    }
    for node in nodes {
        update_node_research_value(world, node);
    }
    // Структура изменилась — разблокировка отменяется.
    if world.get::<XenoArtifactUnlocking>(artifact).is_some() {
        cancel_unlocking_state(world, artifact);
    }
}

// Разблокировка.

/// Можно ли открыть узел (`CanUnlockNode`).
pub fn can_unlock_node(world: &World, node: Entity) -> bool {
    let Some(component) = world.get::<XenoArtifactNode>(node) else {
        return false;
    };
    let Some(artifact) = component.attached else {
        return false;
    };
    let Some(artifact_component) = self::artifact(world, artifact) else {
        return false;
    };
    if artifact_component.suppressed {
        return false;
    }
    if !has_unlocked_predecessor(world, artifact, node) {
        return false;
    }
    let no_successors =
        index_of(world, artifact, node).is_none_or(|i| successors(world, artifact, i).is_empty());
    !(!component.locked && no_successors)
}

/// Узел по сработавшим (`TryGetNodeFromUnlockState`).
pub fn node_from_unlock_state(world: &mut World, artifact: Entity) -> Option<Entity> {
    let unlocking = world.get::<XenoArtifactUnlocking>(artifact)?.clone();
    let mut potential = Vec::new();
    for index in all_node_indices(world, artifact) {
        let Some(node) = node_at(world, artifact, index) else {
            continue;
        };
        if world
            .get::<XenoArtifactNode>(node)
            .is_none_or(|n| !n.locked)
            || !can_unlock_node(world, node)
        {
            continue;
        }
        let mut required = predecessors(world, artifact, index);
        required.insert(index);
        let triggered = &unlocking.triggered_node_indexes;
        if !unlocking.artifexium_applied {
            if required.len() != triggered.len() || !triggered.iter().all(|t| required.contains(t))
            {
                continue;
            }
            return Some(node);
        }
        if !triggered.iter().all(|t| required.contains(t)) || required.len() - 1 != triggered.len()
        {
            continue;
        }
        potential.push(node);
    }
    if potential.is_empty() {
        return None;
    }
    let index = crate::random::random(world).range(0, potential.len() as i32) as usize;
    Some(potential[index])
}

/// Закончить разблокировку (`FinishUnlockingState`).
pub fn finish_unlocking_state(world: &mut World, artifact: Entity) {
    let Some(unlocking) = world.get::<XenoArtifactUnlocking>(artifact).cloned() else {
        return;
    };
    let Some(component) = self::artifact(world, artifact).cloned() else {
        return;
    };
    let node = node_from_unlock_state(world, artifact);
    let (message, sound) = match node {
        Some(node) => {
            set_node_unlocked(world, artifact, node);
            let at = world
                .coordinates(artifact)
                .unwrap_or_else(|| EntityCoordinates::new(artifact, astrocore_math::Vec2::ZERO));
            activate_node(world, artifact, node, None, None, at, false);
            (
                component.unlock_success_msg.clone(),
                Some(unlocking.unlock_activation_successful_sound.clone()),
            )
        }
        None => (
            component.unlock_failure_msg.clone(),
            unlocking.unlock_activation_failed_sound.clone(),
        ),
    };
    if let Some(message) = message {
        let text = loc(world, &message, &[]);
        world.popup_entity(&text, artifact, PopupType::Small);
    }
    if let Some(sound) = sound {
        world.play_entity(&sound, artifact, None);
    }
    world.entity_mut(artifact).remove::<XenoArtifactUnlocking>();
    world.raise(
        artifact,
        &mut ArtifactUnlockingFinished {
            unlocked_node: node,
        },
    );
    let refractory = now(world) + component.unlock_state_refractory;
    if let Some(mut c) = world.get_mut::<XenoArtifact>(artifact) {
        c.next_unlock_time = refractory;
    }
}

/// Отменить разблокировку (`CancelUnlockingState`).
pub fn cancel_unlocking_state(world: &mut World, artifact: Entity) {
    world.entity_mut(artifact).remove::<XenoArtifactUnlocking>();
    world.raise(
        artifact,
        &mut ArtifactUnlockingFinished {
            unlocked_node: None,
        },
    );
}

/// Сработал триггер узла (`TriggerXenoArtifact`): начать или продлить разблокировку.
pub fn trigger_xeno_artifact(
    world: &mut World,
    artifact: Entity,
    node: Option<Entity>,
    force: bool,
) {
    let Some(component) = self::artifact(world, artifact).cloned() else {
        return;
    };
    let current = now(world);
    if !force && current < component.next_unlock_time {
        return;
    }
    let node_index = node.and_then(|n| index_of(world, artifact, n));
    if world.get::<XenoArtifactUnlocking>(artifact).is_none() {
        let mut unlocking = XenoArtifactUnlocking::new(current + component.unlock_state_duration);
        if let Some(index) = node_index {
            unlocking.triggered_node_indexes.insert(index);
        }
        world.entity_mut(artifact).insert(unlocking);
        world.raise(artifact, &mut ArtifactUnlockingStarted);
        if let Some(message) = &component.unlock_begin_msg {
            let text = loc(world, message, &[]);
            world.popup_entity(&text, artifact, PopupType::Small);
        }
        return;
    }
    let Some(index) = node_index else {
        return;
    };
    let added = world
        .get_mut::<XenoArtifactUnlocking>(artifact)
        .is_some_and(|mut u| u.triggered_node_indexes.insert(index));
    if !added {
        return;
    }
    let triggered = world
        .get::<XenoArtifactUnlocking>(artifact)
        .map(|u| u.triggered_node_indexes.clone())
        .unwrap_or_default();
    // Есть ли запертый узел, в путь к которому укладываются все сработавшие.
    for candidate in all_nodes(world, artifact) {
        if world
            .get::<XenoArtifactNode>(candidate)
            .is_none_or(|n| !n.locked)
        {
            continue;
        }
        let Some(candidate_index) = index_of(world, artifact, candidate) else {
            continue;
        };
        let direct = nodes_of(
            world,
            artifact,
            direct_predecessors(world, artifact, candidate_index),
        );
        if !(direct.is_empty()
            || direct
                .iter()
                .all(|p| world.get::<XenoArtifactNode>(*p).is_some_and(|n| !n.locked)))
        {
            continue;
        }
        let mut path = predecessors(world, artifact, candidate_index);
        path.insert(candidate_index);
        if triggered.iter().all(|t| path.contains(t)) {
            if let Some(mut u) = world.get_mut::<XenoArtifactUnlocking>(artifact) {
                u.end_time += component.unlock_state_increment_per_node;
            }
            if let Some(message) = &component.unlock_continue_msg {
                let text = loc(world, message, &[]);
                world.popup_entity(&text, artifact, PopupType::Small);
            }
            break;
        }
    }
}

/// Артефексиум нанесён (`SetArtifexiumApplied`).
pub fn set_artifexium_applied(world: &mut World, artifact: Entity, value: bool) {
    if let Some(mut u) = world.get_mut::<XenoArtifactUnlocking>(artifact) {
        u.artifexium_applied = value;
    }
}

/// Может ли триггер узла сработать (`BaseXATSystem.CanTrigger`).
pub fn can_trigger(world: &World, artifact: Entity, node: Entity) -> bool {
    let Some(component) = self::artifact(world, artifact) else {
        return false;
    };
    if now(world) < component.next_unlock_time {
        return false;
    }
    if let Some(unlocking) = world.get::<XenoArtifactUnlocking>(artifact)
        && index_of(world, artifact, node)
            .is_some_and(|i| unlocking.triggered_node_indexes.contains(&i))
    {
        return false;
    }
    can_unlock_node(world, node)
}

/// Передать событие артефакта всем узлам (`RelayEventToNodes`): одна обёртка проходит по
/// узлам, правки (`Handled`, строки осмотра) возвращаются в исходное событие.
pub fn relay_to_nodes<E: Clone + 'static>(world: &mut World, artifact: Entity, args: &mut E) {
    let nodes = all_nodes(world, artifact);
    if nodes.is_empty() {
        return;
    }
    let mut event = XenoArchNodeRelayed {
        artifact,
        args: args.clone(),
    };
    for node in nodes {
        world.raise(node, &mut event);
    }
    *args = event.args;
}

// Активация.

/// Сработать артефактом (`TryActivateXenoArtifact`): все активные узлы.
pub fn try_activate_xeno_artifact(
    world: &mut World,
    artifact: Entity,
    user: Option<Entity>,
    target: Option<Entity>,
    coordinates: EntityCoordinates,
    consume_durability: bool,
) -> bool {
    let Some(component) = self::artifact(world, artifact).cloned() else {
        return false;
    };
    if component.suppressed {
        return false;
    }
    if !crate::use_delay::try_reset_delay(world, artifact, true, crate::use_delay::DEFAULT_ID) {
        return false;
    }
    let mut success = false;
    for node in active_nodes(world, artifact) {
        success |= activate_node(
            world,
            artifact,
            node,
            user,
            target,
            coordinates,
            consume_durability,
        );
    }
    if !success {
        let text = loc(world, "artifact-activation-fail", &[]);
        match user {
            Some(user) => world.popup_entity_for(&text, artifact, user, PopupType::Small),
            None => world.popup_entity(&text, artifact, PopupType::Small),
        }
        return false;
    }
    world.raise(
        artifact,
        &mut XenoArtifactActivated {
            artifact,
            user,
            target,
            coordinates,
        },
    );
    if let Some(sound) = &component.force_activation_sound {
        world.play_entity(sound, artifact, None);
    }
    true
}

/// Сработать узлом (`ActivateNode`): изношенный — нет.
pub fn activate_node(
    world: &mut World,
    artifact: Entity,
    node: Entity,
    user: Option<Entity>,
    target: Option<Entity>,
    coordinates: EntityCoordinates,
    consume_durability: bool,
) -> bool {
    if world
        .get::<XenoArtifactNode>(node)
        .is_none_or(XenoArtifactNode::degraded)
    {
        return false;
    }
    let text = format!(
        "{} node {} got activated at {:?}",
        astrocore_loc::EntityNameWorldExt::entity_name(world, artifact),
        astrocore_loc::EntityNameWorldExt::entity_name(world, node),
        coordinates.position
    );
    add_admin_log(
        world,
        LogType::ArtifactNode,
        LogImpact::Low,
        &text,
        &[],
        &[],
    );
    if consume_durability {
        adjust_node_durability(world, node, -1);
    }
    world.raise(
        node,
        &mut XenoArtifactNodeActivated {
            artifact,
            node,
            user,
            target,
            coordinates,
        },
    );
    true
}

/// Привязать сущность (`TryAttachEntity`).
pub fn try_attach_entity(world: &mut World, artifact: Entity, entity: Entity) -> bool {
    world
        .get_mut::<XenoArtifact>(artifact)
        .is_some_and(|mut c| c.attached_entities.insert(entity))
}

/// Отвязать сущность (`TryDetachEntity`).
pub fn try_detach_entity(world: &mut World, artifact: Entity, entity: Entity) -> bool {
    world
        .get_mut::<XenoArtifact>(artifact)
        .is_some_and(|mut c| c.attached_entities.remove(&entity))
}

/// Подавить артефакт (`SetSuppressed`).
pub fn set_suppressed(world: &mut World, artifact: Entity, value: bool) {
    if let Some(mut c) = world.get_mut::<XenoArtifact>(artifact)
        && c.suppressed != value
    {
        c.suppressed = value;
    }
}

// Генерация.

/// Случайное целое из разброса (`MinMax.Next`): от `min` до `max` включительно.
pub(crate) fn next(range: MinMax, world: &mut World) -> i32 {
    crate::random::random(world).range(range.min as i32, range.max as i32 + 1)
}

fn first_from_table(
    world: &mut World,
    table: &DataNode,
    exclude: &BTreeSet<String>,
) -> Option<String> {
    world.resource_scope(|world, prototypes: bevy_ecs::world::Mut<Prototypes>| {
        let mut random = crate::random::random(world);
        crate::container_fill::table_spawns_excluding(table, &prototypes, &mut random, exclude)
            .into_iter()
            .next()
    })
}

/// Построить граф артефакта (`GenerateArtifactStructure`).
pub fn generate_artifact_structure(world: &mut World, artifact: Entity) {
    let Some(component) = self::artifact(world, artifact).cloned() else {
        return;
    };
    let mut desired = next(component.node_count, world);
    let mut total = 0;
    let mut used_triggers = BTreeSet::new();
    while desired > 0 {
        let generated = generate_segment(world, artifact, &component, &mut used_triggers, desired);
        desired -= generated;
        total += generated;
        if generated == 0 {
            break;
        }
    }
    resize_node_graph(world, artifact, total as usize);
    rebuild_meta_data(world, artifact);
}

/// Размер сегмента (`GetArtifactSegmentDesiredSize`): не меньше двух сегментов.
fn segment_desired_size(world: &mut World, component: &XenoArtifact, node_count: i32) -> i32 {
    let min = component.segment_size.min;
    let max = component
        .segment_size
        .max
        .min((node_count as f32 / 2.0).max(min));
    let mut size = crate::random::random(world).range(min as i32, max as i32 + 1);
    let remainder = node_count - size;
    if (remainder as f32) < component.segment_size.min {
        size += remainder;
    }
    size.min(node_count)
}

fn generate_segment(
    world: &mut World,
    artifact: Entity,
    component: &XenoArtifact,
    used: &mut BTreeSet<String>,
    max_nodes: i32,
) -> i32 {
    let mut to_generate = segment_desired_size(world, component, max_nodes);
    let mut depth = 0;
    let mut previous: Vec<Entity> = Vec::new();
    let mut generated_all: Vec<Entity> = Vec::new();
    while to_generate != 0 {
        previous = populate_layer(
            world,
            artifact,
            component,
            &previous,
            used,
            to_generate,
            depth,
        );
        if previous.is_empty() {
            break;
        }
        to_generate -= previous.len() as i32;
        generated_all.extend(previous.iter().copied());
        depth += 1;
    }
    if generated_all.is_empty() {
        return 0;
    }
    add_edges_to_under_connected_nodes(world, artifact, &generated_all);
    generated_all.len() as i32
}

#[allow(clippy::too_many_arguments)]
fn populate_layer(
    world: &mut World,
    artifact: Entity,
    component: &XenoArtifact,
    predecessors: &[Entity],
    used: &mut BTreeSet<String>,
    max_nodes: i32,
    iteration: i32,
) -> Vec<Entity> {
    if max_nodes == 0 {
        return Vec::new();
    }
    // Слои растут к концу сегмента.
    let modifier =
        crate::random::random(world).range((iteration as f32 / 1.5) as i32, iteration + 1);
    let min = (component.nodes_per_segment_layer.min as i32 + modifier).min(max_nodes);
    let max = (component.nodes_per_segment_layer.max as i32 + modifier).min(max_nodes);
    let desired = if max >= min {
        crate::random::random(world).range(min, max + 1)
    } else {
        1
    };
    let mut nodes = Vec::new();
    let mut scatter = next(component.scatter_per_layer, world);
    for _ in 0..desired {
        let direct = select_direct_predecessors(world, predecessors, scatter);
        scatter -= direct.len() as i32 - 1;
        let Some(trigger) = first_from_table(world, &component.triggers_table, used) else {
            continue;
        };
        let Some(effect) = first_from_table(world, &component.effects_table, &BTreeSet::new())
        else {
            continue;
        };
        let Some(node) = create_node(world, artifact, &effect, &trigger, iteration) else {
            continue;
        };
        used.insert(trigger);
        nodes.push(node);
        for p in direct {
            if let (Some(from), Some(to)) = (
                index_of(world, artifact, p),
                index_of(world, artifact, node),
            ) {
                add_edge(world, artifact, from, to, false);
            }
        }
    }
    nodes
}

/// Прямые предшественники для нового узла (`SelectDirectPredecessors`).
fn select_direct_predecessors(
    world: &mut World,
    predecessors: &[Entity],
    mut scatter: i32,
) -> Vec<Entity> {
    if predecessors.is_empty() {
        return Vec::new();
    }
    let mut pool: Vec<Entity> = predecessors.to_vec();
    let mut chosen = Vec::new();
    loop {
        let index = crate::random::random(world).range(0, pool.len() as i32) as usize;
        chosen.push(pool.remove(index));
        // Иногда — дополнительные связи.
        if crate::random::random(world).prob(0.5) {
            break;
        }
        scatter -= 1;
        if scatter < 0 || pool.is_empty() {
            break;
        }
    }
    chosen
}

/// Связать несвязанные части сегмента (`AddEdgesToUnderConnectedNodes`).
fn add_edges_to_under_connected_nodes(world: &mut World, artifact: Entity, generated: &[Entity]) {
    let mut segments = segments_from_nodes(world, artifact, generated);
    if segments.len() <= 1 {
        return;
    }
    let depth = |world: &World, n: Entity| world.get::<XenoArtifactNode>(n).map_or(0, |c| c.depth);
    let parent_index = segments
        .iter()
        .enumerate()
        .max_by_key(|(i, s)| (s.len(), std::cmp::Reverse(*i)))
        .map(|(i, _)| i)
        .expect("сегменты есть");
    let parent = segments.remove(parent_index);
    let min_p = parent.iter().map(|n| depth(world, *n)).min().unwrap_or(0);
    let max_p = parent.iter().map(|n| depth(world, *n)).max().unwrap_or(0);
    for segment in segments {
        let min_s = segment.iter().map(|n| depth(world, *n)).min().unwrap_or(0);
        let max_s = segment.iter().map(|n| depth(world, *n)).max().unwrap_or(0);
        let min = min_s.max(min_p) - 1;
        let max = max_s.min(max_p) + 1;
        if min >= max {
            continue;
        }
        let options: Vec<Entity> = segment
            .iter()
            .copied()
            .filter(|n| (min..=max).contains(&depth(world, *n)))
            .collect();
        if options.is_empty() {
            continue;
        }
        let node1 = options[crate::random::random(world).range(0, options.len() as i32) as usize];
        let depth1 = depth(world, node1);
        let options2: Vec<Entity> = parent
            .iter()
            .copied()
            .filter(|n| {
                let d = depth(world, *n);
                d >= depth1 - 1 && d <= depth1 + 1 && d != depth1
            })
            .collect();
        if options2.is_empty() {
            continue;
        }
        let node2 = options2[crate::random::random(world).range(0, options2.len() as i32) as usize];
        let (Some(i1), Some(i2)) = (
            index_of(world, artifact, node1),
            index_of(world, artifact, node2),
        ) else {
            continue;
        };
        if depth1 < depth(world, node2) {
            add_edge(world, artifact, i1, i2, false);
        } else {
            add_edge(world, artifact, i2, i1, false);
        }
    }
}

fn update(world: &mut World) {
    let current = now(world);
    let done: Vec<Entity> = world
        .query::<(Entity, &XenoArtifactUnlocking, &XenoArtifact)>()
        .iter(world)
        .filter(|(_, u, _)| current >= u.end_time)
        .map(|(e, _, _)| e)
        .collect();
    for artifact in done {
        finish_unlocking_state(world, artifact);
    }
}

fn coordinates_of(world: &World, entity: Entity) -> EntityCoordinates {
    world
        .coordinates(entity)
        .unwrap_or_else(|| EntityCoordinates::new(entity, astrocore_math::Vec2::ZERO))
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<XenoArtifact>();
    world.register_data_component::<XenoArtifactNode>();
    world.subscribe::<XenoArtifact, ComponentStartup>(|world, artifact, _| {
        world.ensure_container(artifact, NODE_CONTAINER, ContainerKind::List);
    });
    if !side.is_server() {
        return;
    }
    world.subscribe::<XenoArtifact, MapInit>(|world, artifact, _| {
        if let Some(action) =
            self::artifact(world, artifact).map(|c| c.self_activate_action.clone())
        {
            world.add_action(artifact, &action, None);
        }
        if self::artifact(world, artifact).is_some_and(|c| c.is_generation_required) {
            generate_artifact_structure(world, artifact);
        }
    });
    world.subscribe::<XenoArtifact, ComponentRemove>(|world, artifact, _| {
        let attached: Vec<Entity> = self::artifact(world, artifact)
            .map(|c| c.attached_entities.iter().copied().collect())
            .unwrap_or_default();
        for entity in attached {
            world.raise(entity, &mut XenoArtifactDestroyed);
        }
    });
    world.subscribe::<XenoArtifact, ActionEvent>(|world, artifact, event| {
        if event.handled || event.kind != "ArtifactSelfActivateEvent" {
            return;
        }
        let at = coordinates_of(world, artifact);
        event.handled =
            try_activate_xeno_artifact(world, artifact, Some(artifact), None, at, false);
    });
    world.subscribe::<XenoArtifact, UseInHand>(|world, artifact, event| {
        if event.handled {
            return;
        }
        let user = event.user;
        let at = coordinates_of(world, user);
        event.handled =
            try_activate_xeno_artifact(world, artifact, Some(user), Some(user), at, true);
    });
    world.subscribe::<XenoArtifact, AfterInteract>(|world, artifact, event| {
        if event.handled || !event.can_reach {
            return;
        }
        let (user, target) = (event.user, event.target);
        let at = world
            .snap_to_grid_or_map(event.click)
            .unwrap_or_else(|| coordinates_of(world, user));
        event.handled = try_activate_xeno_artifact(world, artifact, Some(user), target, at, true);
    });
    world.subscribe::<XenoArtifact, ActivateInWorld>(|world, artifact, event| {
        if event.handled || !event.complex {
            return;
        }
        let (user, target) = (event.user, event.target);
        let at = coordinates_of(world, target);
        event.handled =
            try_activate_xeno_artifact(world, artifact, Some(user), Some(target), at, true);
    });
    world.subscribe::<XenoArtifact, PriceCalculation>(|world, artifact, event| {
        let multiplier = self::artifact(world, artifact).map_or(0.0, |c| c.price_multiplier);
        for node in all_nodes(world, artifact) {
            if let Some(n) = world.get::<XenoArtifactNode>(node)
                && !n.locked
            {
                event.price += f64::from(n.research_value as f32 * multiplier);
            }
        }
    });
    // Прочность узла при появлении.
    world.subscribe::<XenoArtifactNode, MapInit>(|world, node, _| {
        let Some(range) = world
            .get::<XenoArtifactNode>(node)
            .map(|n| n.max_durability_can_decrease_by)
        else {
            return;
        };
        let decrease = next(range, world);
        let max = {
            let mut n = world.get_mut::<XenoArtifactNode>(node).expect("проверено");
            n.max_durability -= decrease;
            n.max_durability
        };
        set_node_durability(world, node, max);
    });
    world.add_game_systems(Update, update);
}

#[cfg(test)]
mod tests;
