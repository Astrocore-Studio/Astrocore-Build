//! Оборудование ксеноархеологии на сервере: анализатор артефактов (поверхность, на которую
//! кладут артефакт) и консоль анализа, связанные портами; консоль показывает граф узлов и
//! «извлекает» очки исследований из открытых узлов на сервер исследований. Дробилка
//! артефактов — шкаф, который давит содержимое 10 с (урон раз в секунду) и выдаёт осколки
//! артефакта. Сканер узлов цепляется к артефакту и показывает его состояние и сработавшие
//! узлы. Контейнеры-подавители не дают артефакту срабатывать. Случайный вид артефакта
//! (номер спрайта, разблокировка, вспышка срабатывания). Образец —
//! `SharedArtifactAnalyzerSystem`, `ArtifactAnalyzerSystem` (сервер и клиент),
//! `AnalysisConsoleComponent`, `ArtifactAnalyzerComponent`, `SharedArtifactCrusherSystem`,
//! `ArtifactCrusherSystem`, `ArtifactCrusherComponent`, `NodeScannerSystem`,
//! `NodeScannerComponent`, `NodeScannerDisplay`, `SuppressArtifactContainerSystem`,
//! `LaserProjectileComponent`, `RandomArtifactSpriteSystem` (сервер),
//! `RandomArtifactSpriteComponent`, `SharedArtifactsVisuals`, `AnalysisConsoleMenu`
//! (данные окна) SS14 @ 2f4a2aad.
//!
//! Как в SS14: консоль и анализатор связываются только по одному; извлечение отмечает
//! ценность всех узлов как потраченную, даже если сумма вышла не больше нуля, и тогда очков
//! не даёт; дробилка с автозамком не открывается, пока давит, а при открытии останавливается
//! и выдаёт осколки и ошмётки; урон раз в секунду, считая от начала; сканер отцепляется
//! дальше 5 м и при уничтожении артефакта; вспышка срабатывания гаснет по целым секундам
//! (`TimeSpan.Seconds`). Отличие: клиент SS14 строит окна консоли и сканера из сетевых
//! компонентов артефакта и узлов; у нас граф и узлы живут только на сервере, поэтому
//! сервер собирает данные окон и шлёт их состоянием раз в секунду (одинаковое состояние
//! повторно не уходит). Взлом дробилки электромагнитом включает автозамок (пока дробит,
//! не открыть).

use std::collections::BTreeSet;

use astrocore_audio::{AudioParams, AudioWorldExt, SoundSpecifier, SoundStream};
use astrocore_ecs::{
    ComponentRemove, ComponentStartup, EventWorldExt, GameTime, GameWorldExt, LifecycleWorldExt,
    MapInit, RegistryWorldExt, Update,
};
use astrocore_map::{ContainerKind, ContainerWorldExt, TransformWorldExt};
use astrocore_net::{AppearanceWorldExt, NetEntity};
use astrocore_ui::{BoundUiMessage, BoundUiOpened, UiWorldExt, UserInterface};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::damage::{DamageSpecifier, DamageableWorldExt};
use crate::device_linking::{
    LinkAttempt, NewLink, SinkPortDisconnected, SourcePortDisconnected, linked_sinks,
};
use crate::entity_storage::{ENTITY_STORAGE_CONTAINER, StorageAfterOpen, StorageOpenAttempt};
use crate::examine::{Examined, loc};
use crate::interaction::BeforeRangedInteract;
use crate::placeable::{ItemPlaced, ItemRemoved};
use crate::popups::{PopupType, PopupWorldExt};
use crate::power::PowerChanged;
use crate::verbs::{GetVerbs, Verb, VerbKind};
use crate::whitelist::EntityWhitelist;
use crate::xeno_artifact::{
    ArtifactUnlockingFinished, ArtifactUnlockingStarted, XenoArtifact, XenoArtifactActivated,
    XenoArtifactDestroyed, XenoArtifactNode, XenoArtifactUnlocking,
};

/// Ключ окна консоли анализа (`ArtifactAnalyzerUiKey.Key`).
pub const CONSOLE_UI_KEY: &str = "enum.ArtifactAnalyzerUiKey.Key";
/// Ключ окна сканера узлов (`NodeScannerUiKey.Key`).
pub const SCANNER_UI_KEY: &str = "enum.NodeScannerUiKey.Key";
/// Дробилка давит (`ArtifactCrusherVisuals.Crushing`).
pub const CRUSHER_VISUALS: &str = "enum.ArtifactCrusherVisuals.Crushing";
/// Номер спрайта артефакта (`SharedArtifactsVisuals.SpriteIndex`).
pub const SPRITE_INDEX: &str = "enum.SharedArtifactsVisuals.SpriteIndex";
/// Артефакт только что сработал (`SharedArtifactsVisuals.IsActivated`).
pub const IS_ACTIVATED: &str = "enum.SharedArtifactsVisuals.IsActivated";
/// Артефакт разблокируется (`SharedArtifactsVisuals.IsUnlocking`).
pub const IS_UNLOCKING: &str = "enum.SharedArtifactsVisuals.IsUnlocking";

fn analyzer_sender() -> String {
    "ArtifactAnalyzerSender".into()
}
fn analyzer_receiver() -> String {
    "ArtifactAnalyzerReceiver".into()
}
fn thirty() -> f64 {
    30.0
}
fn scan_finished() -> Option<SoundSpecifier> {
    Some(SoundSpecifier::path("/Audio/Machines/scan_finish.ogg"))
}
fn extract_sound() -> Option<SoundSpecifier> {
    Some(
        SoundSpecifier::path("/Audio/Effects/radpulse11.ogg").with_params(AudioParams {
            volume: 4.0,
            ..AudioParams::default()
        }),
    )
}
fn ten() -> f64 {
    10.0
}
fn two() -> i32 {
    2
}
fn five() -> i32 {
    5
}
fn fragment() -> String {
    "ArtifactFragment".into()
}
fn output_container() -> String {
    "output_container".into()
}
fn metal_crunch() -> Option<SoundSpecifier> {
    Some(SoundSpecifier::collection("MetalCrunch"))
}
fn hydraulic_press() -> Option<SoundSpecifier> {
    Some(SoundSpecifier::path("/Audio/Effects/hydraulic_press.ogg"))
}
fn five_meters() -> i32 {
    5
}
fn one_second() -> f64 {
    1.0
}
fn one() -> i32 {
    1
}
fn fourteen() -> i32 {
    14
}
fn activation_time() -> f64 {
    0.4
}

/// Консоль анализа (`AnalysisConsoleComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisConsole {
    #[serde(skip)]
    pub analyzer_entity: Option<Entity>,
    #[serde(default = "scan_finished")]
    pub scan_finished_sound: Option<SoundSpecifier>,
    #[serde(default = "extract_sound")]
    pub extract_sound: Option<SoundSpecifier>,
    #[serde(default = "analyzer_sender")]
    pub linking_port: String,
}

/// Анализатор артефактов (`ArtifactAnalyzerComponent`). Время — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactAnalyzer {
    #[serde(default = "thirty")]
    pub analysis_duration: f64,
    #[serde(skip)]
    pub current_artifact: Option<Entity>,
    #[serde(skip)]
    pub console: Option<Entity>,
    #[serde(skip)]
    pub ready_to_print: bool,
    #[serde(default = "analyzer_receiver")]
    pub linking_port: String,
}

/// Дробилка артефактов (`ArtifactCrusherComponent`). Время — секунды игрового времени.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactCrusher {
    #[serde(default)]
    pub crushing: bool,
    #[serde(default)]
    pub crush_end_time: f64,
    #[serde(default)]
    pub next_second: f64,
    #[serde(default = "ten")]
    pub crush_duration: f64,
    #[serde(default)]
    pub crushing_whitelist: EntityWhitelist,
    #[serde(default = "two")]
    pub min_fragments: i32,
    /// Не включительно.
    #[serde(default = "five")]
    pub max_fragments: i32,
    #[serde(default = "fragment")]
    pub fragment_stack_proto_id: String,
    #[serde(default = "output_container")]
    pub output_container_name: String,
    #[serde(default)]
    pub crushing_damage: DamageSpecifier,
    #[serde(default = "metal_crunch")]
    pub crushing_complete_sound: Option<SoundSpecifier>,
    #[serde(default = "hydraulic_press")]
    pub crushing_sound: Option<SoundSpecifier>,
    #[serde(skip)]
    pub crushing_sound_entity: Option<SoundStream>,
    #[serde(default)]
    pub auto_lock: bool,
}

/// Сканер узлов (`NodeScannerComponent`). Время — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeScanner {
    #[serde(default = "five_meters")]
    pub max_linked_range: i32,
    #[serde(default = "one_second")]
    pub display_data_update_interval: f64,
}

/// Сканер прицеплен к артефакту (`NodeScannerConnectedComponent`). Время — секунды.
#[derive(Component, Debug, Clone, PartialEq)]
pub struct NodeScannerConnected {
    pub attached_to: Option<Entity>,
    pub next_update: f64,
    pub link_update_interval: f64,
}

/// Состояние артефакта для сканера (`ArtifactState`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArtifactState {
    None,
    Ready,
    Unlocking,
    Cooldown,
}

/// Контейнер гасит артефакты внутри (`SuppressArtifactContainerComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SuppressArtifactContainer {}

/// Лазерный луч — для белых списков триггеров (`LaserProjectileComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LaserProjectile {}

/// Случайный вид артефакта (`RandomArtifactSpriteComponent`). Время — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RandomArtifactSprite {
    #[serde(default = "one")]
    pub min_sprite: i32,
    #[serde(default = "fourteen")]
    pub max_sprite: i32,
    #[serde(default = "activation_time")]
    pub activation_time: f64,
    #[serde(skip)]
    pub activation_start: Option<f64>,
}

// Сообщения и состояния окон.

/// Извлечь очки (`AnalysisConsoleExtractButtonPressedMessage`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AnalysisConsoleExtract;

/// Узел в окне консоли: то, что `AnalysisConsoleMenu` и `XenoArtifactGraphControl` берут у
/// компонентов узла.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnalysisNodeInfo {
    /// Номер вершины графа.
    pub index: u32,
    /// Имя узла (`GetNodeId`, три цифры).
    pub id: String,
    pub depth: i32,
    pub locked: bool,
    pub active: bool,
    /// Заперт, но все прямые предшественники открыты.
    pub unlockable: bool,
    pub durability: i32,
    pub max_durability: i32,
    /// Есть открытый предшественник (`HasUnlockedPredecessor`): видны эффект и триггеры.
    pub has_info: bool,
    /// Описание узла-эффекта.
    pub effect: String,
    /// Подсказки триггеров: свой и всех предшественников (ключи локализации).
    pub triggers: Vec<String>,
    /// Число предшественников.
    pub predecessors: u32,
    /// Сколько очков даст извлечение (`GetResearchValue`).
    pub research_value: i32,
    /// Прямые последователи (номера вершин).
    pub successors: Vec<u32>,
}

/// Состояние окна консоли анализа.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct AnalysisConsoleState {
    /// Анализатор подключён и обе машины запитаны (`TryGetAnalyzer`).
    pub has_analyzer: bool,
    pub artifact: Option<NetEntity>,
    pub nodes: Vec<AnalysisNodeInfo>,
    /// Сегменты графа: номера вершин.
    pub segments: Vec<Vec<u32>>,
}

/// Состояние окна сканера узлов.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeScannerState {
    pub connected: bool,
    pub state: ArtifactState,
    /// Имена сработавших узлов.
    pub triggered: Vec<String>,
}

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

// Анализатор и консоль.

/// Анализатор консоли, если обе машины запитаны (`TryGetAnalyzer`).
pub fn analyzer_of(world: &World, console: Entity) -> Option<Entity> {
    if !crate::power::is_powered(world, console) {
        return None;
    }
    let analyzer = world.get::<AnalysisConsole>(console)?.analyzer_entity?;
    world.get::<ArtifactAnalyzer>(analyzer)?;
    crate::power::is_powered(world, analyzer).then_some(analyzer)
}

/// Артефакт на анализаторе консоли (`TryGetArtifactFromConsole`).
pub fn artifact_of_console(world: &World, console: Entity) -> Option<Entity> {
    let analyzer = analyzer_of(world, console)?;
    let artifact = world.get::<ArtifactAnalyzer>(analyzer)?.current_artifact?;
    world.get::<XenoArtifact>(artifact).map(|_| artifact)
}

/// Извлечь очки исследований (`OnExtractButtonPressed`).
pub fn extract(world: &mut World, console: Entity) {
    let Some(artifact) = artifact_of_console(world, console) else {
        return;
    };
    let Some(server) = crate::research::client_server(world, console) else {
        return;
    };
    let mut sum = 0;
    for node in crate::xeno_artifact::all_nodes(world, artifact) {
        let research = crate::xeno_artifact::research_value(world, node);
        let consumed = world
            .get::<XenoArtifactNode>(node)
            .map_or(0, |n| n.consumed_research_value);
        crate::xeno_artifact::set_consumed_research_value(world, node, consumed + research);
        sum += research;
    }
    if sum <= 0 {
        return;
    }
    crate::research::modify_server_points(world, server, sum);
    if let Some(sound) = world
        .get::<AnalysisConsole>(console)
        .and_then(|c| c.extract_sound.clone())
    {
        world.play_entity(&sound, artifact, None);
    }
    let text = loc(world, "analyzer-artifact-extract-popup", &[]);
    world.popup_entity(&text, artifact, PopupType::Large);
    update_console_ui(world, console);
}

/// Данные окна консоли.
pub fn console_state(world: &World, console: Entity) -> AnalysisConsoleState {
    use crate::xeno_artifact as xa;
    let has_analyzer = analyzer_of(world, console).is_some();
    let Some(artifact) = artifact_of_console(world, console) else {
        return AnalysisConsoleState {
            has_analyzer,
            ..AnalysisConsoleState::default()
        };
    };
    let index = |node: Entity| xa::index_of(world, artifact, node).unwrap_or_default() as u32;
    let mut nodes = Vec::new();
    for node in xa::all_nodes(world, artifact) {
        let Some(n) = world.get::<XenoArtifactNode>(node) else {
            continue;
        };
        let i = index(node) as usize;
        let direct = xa::direct_predecessors(world, artifact, i);
        let unlockable = n.locked
            && direct.iter().all(|p| {
                xa::node_at(world, artifact, *p)
                    .and_then(|p| world.get::<XenoArtifactNode>(p))
                    .is_some_and(|p| !p.locked)
            });
        let predecessors = xa::predecessors(world, artifact, i);
        let mut triggers = vec![n.trigger_tip.clone().unwrap_or_default()];
        for p in &predecessors {
            if let Some(tip) = xa::node_at(world, artifact, *p)
                .and_then(|p| world.get::<XenoArtifactNode>(p))
                .and_then(|p| p.trigger_tip.clone())
            {
                triggers.push(tip);
            }
        }
        nodes.push(AnalysisNodeInfo {
            index: i as u32,
            id: xa::node_id(world, node),
            depth: n.depth,
            locked: n.locked,
            active: xa::is_node_active(world, artifact, node),
            unlockable,
            durability: n.durability,
            max_durability: n.max_durability,
            has_info: xa::has_unlocked_predecessor(world, artifact, node),
            effect: world
                .get::<astrocore_ecs::MetaData>(node)
                .and_then(|m| m.description.clone())
                .unwrap_or_default(),
            triggers,
            predecessors: predecessors.len() as u32,
            research_value: xa::research_value(world, node),
            successors: xa::direct_successors(world, artifact, i)
                .into_iter()
                .map(|s| s as u32)
                .collect(),
        });
    }
    let segments = world
        .get::<XenoArtifact>(artifact)
        .map(|c| {
            c.cached_segments
                .iter()
                .map(|segment| segment.iter().map(|n| index(*n)).collect())
                .collect()
        })
        .unwrap_or_default();
    AnalysisConsoleState {
        has_analyzer,
        artifact: world.get::<NetEntity>(artifact).copied(),
        nodes,
        segments,
    }
}

/// Обновить окно консоли.
pub fn update_console_ui(world: &mut World, console: Entity) {
    let state = console_state(world, console);
    world.set_ui_state(console, CONSOLE_UI_KEY, &state);
}

fn has_viewers(world: &World, entity: Entity, key: &str) -> bool {
    world
        .get::<UserInterface>(entity)
        .is_some_and(|ui| !ui.actors(key).is_empty())
}

// Дробилка.

fn storage_contents(world: &World, crusher: Entity) -> Vec<Entity> {
    world
        .container(crusher, ENTITY_STORAGE_CONTAINER)
        .map(|c| c.entities().to_vec())
        .unwrap_or_default()
}

/// Начать давить (`StartCrushing`).
pub fn start_crushing(world: &mut World, crusher: Entity) {
    let Some(c) = world.get::<ArtifactCrusher>(crusher).cloned() else {
        return;
    };
    if c.crushing {
        return;
    }
    if c.auto_lock {
        let text = loc(world, "artifact-crusher-autolocks-enable", &[]);
        world.popup_entity(&text, crusher, PopupType::Small);
    }
    let current = now(world);
    let stream = c
        .crushing_sound
        .as_ref()
        .and_then(|sound| world.play_entity_stream(sound, crusher, None));
    if let Some(mut c) = world.get_mut::<ArtifactCrusher>(crusher) {
        c.crushing = true;
        c.next_second = current + 1.0;
        c.crush_end_time = current + c.crush_duration;
        if stream.is_some() {
            c.crushing_sound_entity = stream;
        }
    }
    world.set_appearance(crusher, CRUSHER_VISUALS, true);
}

/// Перестать давить (`StopCrushing`); `early` — оборвать звук.
pub fn stop_crushing(world: &mut World, crusher: Entity, early: bool) {
    let stream = {
        let Some(mut c) = world.get_mut::<ArtifactCrusher>(crusher) else {
            return;
        };
        if !c.crushing {
            return;
        }
        c.crushing = false;
        if early {
            c.crushing_sound_entity.take()
        } else {
            None
        }
    };
    world.set_appearance(crusher, CRUSHER_VISUALS, false);
    if let Some(stream) = stream {
        world.stop_stream(stream);
    }
}

/// Додавить (`FinishCrushing`): осколки из подходящих и ошмётки всего — в выходной
/// контейнер.
pub fn finish_crushing(world: &mut World, crusher: Entity) {
    stop_crushing(world, crusher, false);
    let Some(c) = world.get::<ArtifactCrusher>(crusher).cloned() else {
        return;
    };
    if let Some(sound) = &c.crushing_complete_sound {
        world.play_entity(sound, crusher, None);
    }
    if let Some(mut c) = world.get_mut::<ArtifactCrusher>(crusher) {
        c.crushing_sound_entity = None;
    }
    let Some(at) = world.coordinates(crusher) else {
        return;
    };
    let fragment = crate::stack::stack_spawn_prototype(world, &c.fragment_stack_proto_id);
    for contained in storage_contents(world, crusher) {
        if c.crushing_whitelist.is_valid(world, contained)
            && let Some(fragment) = &fragment
        {
            let amount = crate::random::random(world).range(c.min_fragments, c.max_fragments);
            for stack in crate::stack::spawn_multiple_at_position(world, fragment, amount, at) {
                let _ = world.insert_into_container(stack, crusher, &c.output_container_name);
            }
        }
        for gib in crate::gibbing::gib(world, contained, true) {
            let _ = world.insert_into_container(gib, crusher, &c.output_container_name);
        }
    }
}

// Сканер узлов.

/// Прицепить сканер к артефакту и открыть окно (`Attach`).
pub fn attach_scanner(world: &mut World, scanner: Entity, artifact: Entity, actor: Entity) {
    if !crate::use_delay::try_reset_delay(world, scanner, true, crate::use_delay::DEFAULT_ID) {
        return;
    }
    let interval = world
        .get::<NodeScanner>(scanner)
        .map_or(1.0, |s| s.display_data_update_interval);
    if world.get::<NodeScannerConnected>(scanner).is_none() {
        world.entity_mut(scanner).insert(NodeScannerConnected {
            attached_to: None,
            next_update: 0.0,
            link_update_interval: interval,
        });
    }
    let previous = world
        .get::<NodeScannerConnected>(scanner)
        .and_then(|c| c.attached_to);
    if previous != Some(artifact) {
        if let Some(previous) = previous {
            crate::xeno_artifact::try_detach_entity(world, previous, scanner);
        }
        if let Some(mut c) = world.get_mut::<NodeScannerConnected>(scanner) {
            c.attached_to = Some(artifact);
        }
        crate::xeno_artifact::try_attach_entity(world, artifact, scanner);
    }
    world.open_ui(scanner, SCANNER_UI_KEY, actor);
    update_scanner_ui(world, scanner);
}

/// Данные окна сканера (`NodeScannerDisplay.FrameUpdate`).
pub fn scanner_state(world: &World, scanner: Entity) -> NodeScannerState {
    let disconnected = NodeScannerState {
        connected: false,
        state: ArtifactState::None,
        triggered: Vec::new(),
    };
    let Some(artifact) = world
        .get::<NodeScannerConnected>(scanner)
        .and_then(|c| c.attached_to)
    else {
        return disconnected;
    };
    let Some(component) = world.get::<XenoArtifact>(artifact) else {
        return disconnected;
    };
    let (state, triggered) = match world.get::<XenoArtifactUnlocking>(artifact) {
        None => {
            let state = if component.next_unlock_time - now(world) > 0.0 {
                ArtifactState::Cooldown
            } else {
                ArtifactState::Ready
            };
            (state, Vec::new())
        }
        Some(unlocking) => {
            let names: BTreeSet<String> = unlocking
                .triggered_node_indexes
                .iter()
                .filter_map(|i| crate::xeno_artifact::node_at(world, artifact, *i))
                .map(|node| crate::xeno_artifact::node_id(world, node))
                .collect();
            (ArtifactState::Unlocking, names.into_iter().collect())
        }
    };
    NodeScannerState {
        connected: true,
        state,
        triggered,
    }
}

/// Обновить окно сканера.
pub fn update_scanner_ui(world: &mut World, scanner: Entity) {
    let state = scanner_state(world, scanner);
    world.set_ui_state(scanner, SCANNER_UI_KEY, &state);
}

fn in_range(world: &World, a: Entity, b: Entity, range: f32) -> bool {
    match (world.map_coordinates(a), world.map_coordinates(b)) {
        (Some(a), Some(b)) => a.map == b.map && (a.position - b.position).length() <= range,
        _ => false,
    }
}

// Тик.

fn update(world: &mut World) {
    let current = now(world);
    // Дробилки.
    let crushers: Vec<Entity> = world
        .query::<(Entity, &ArtifactCrusher)>()
        .iter(world)
        .filter(|(_, c)| c.crushing)
        .map(|(e, _)| e)
        .collect();
    for crusher in crushers {
        let Some(c) = world.get::<ArtifactCrusher>(crusher).cloned() else {
            continue;
        };
        if c.next_second < current {
            for contained in storage_contents(world, crusher) {
                world.change_damage(contained, &c.crushing_damage, false, true, None);
            }
            if let Some(mut c) = world.get_mut::<ArtifactCrusher>(crusher) {
                c.next_second += 1.0;
            }
        }
        if c.crush_end_time < current {
            finish_crushing(world, crusher);
        }
    }
    // Сканеры: отцепить дальних, обновить окна.
    let scanners: Vec<(Entity, NodeScannerConnected)> = world
        .query::<(Entity, &NodeScannerConnected)>()
        .iter(world)
        .filter(|(_, c)| c.next_update <= current)
        .map(|(e, c)| (e, c.clone()))
        .collect();
    for (scanner, connected) in scanners {
        if let Some(mut c) = world.get_mut::<NodeScannerConnected>(scanner) {
            c.next_update = current + connected.link_update_interval;
        }
        let range = world
            .get::<NodeScanner>(scanner)
            .map_or(5.0, |s| s.max_linked_range as f32);
        if let Some(artifact) = connected.attached_to
            && !in_range(world, artifact, scanner, range)
        {
            world.remove_comp::<NodeScannerConnected>(scanner);
        }
    }
    // Окна раз в секунду: одинаковое состояние повторно не уходит.
    if world.resource::<GameTime>().tick.0.is_multiple_of(30) {
        let consoles: Vec<Entity> = world
            .query_filtered::<Entity, bevy_ecs::query::With<AnalysisConsole>>()
            .iter(world)
            .collect();
        for console in consoles {
            if has_viewers(world, console, CONSOLE_UI_KEY) {
                update_console_ui(world, console);
            }
        }
        let scanners: Vec<Entity> = world
            .query_filtered::<Entity, bevy_ecs::query::With<NodeScanner>>()
            .iter(world)
            .collect();
        for scanner in scanners {
            if has_viewers(world, scanner, SCANNER_UI_KEY) {
                update_scanner_ui(world, scanner);
            }
        }
    }
    // Вспышка срабатывания гаснет.
    let flashes: Vec<(Entity, f64, f64)> = world
        .query::<(Entity, &RandomArtifactSprite)>()
        .iter(world)
        .filter_map(|(e, s)| {
            s.activation_start
                .map(|start| (e, start, s.activation_time))
        })
        .collect();
    for (artifact, start, time) in flashes {
        // `TimeSpan.Seconds` — целые секунды.
        if (current - start).trunc() >= time {
            world.set_appearance(artifact, IS_ACTIVATED, false);
            if let Some(mut s) = world.get_mut::<RandomArtifactSprite>(artifact) {
                s.activation_start = None;
            }
        }
    }
}

fn console_by_analyzer(world: &World, analyzer: Entity) -> Option<Entity> {
    let console = world.get::<ArtifactAnalyzer>(analyzer)?.console?;
    world.get::<AnalysisConsole>(console).map(|_| console)
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<AnalysisConsole>();
    world.register_data_component::<ArtifactAnalyzer>();
    world.register_data_component::<ArtifactCrusher>();
    world.register_data_component::<NodeScanner>();
    world.register_data_component::<SuppressArtifactContainer>();
    world.register_data_component::<LaserProjectile>();
    world.register_data_component::<RandomArtifactSprite>();
    world.register_ui_message::<AnalysisConsoleExtract>();
    if !side.is_server() {
        return;
    }
    // Анализатор.
    world.subscribe::<ArtifactAnalyzer, ItemPlaced>(|world, analyzer, event| {
        let artifact = event.other_entity;
        if let Some(mut a) = world.get_mut::<ArtifactAnalyzer>(analyzer) {
            a.current_artifact = Some(artifact);
        }
        if let Some(console) = console_by_analyzer(world, analyzer) {
            update_console_ui(world, console);
        }
    });
    world.subscribe::<ArtifactAnalyzer, ItemRemoved>(|world, analyzer, event| {
        let removed = event.other_entity;
        if let Some(mut a) = world.get_mut::<ArtifactAnalyzer>(analyzer)
            && a.current_artifact == Some(removed)
        {
            a.current_artifact = None;
        }
        if let Some(console) = console_by_analyzer(world, analyzer) {
            update_console_ui(world, console);
        }
    });
    world.subscribe::<ArtifactAnalyzer, NewLink>(|world, analyzer, event| {
        let source = event.source;
        let matches = world
            .get::<ArtifactAnalyzer>(analyzer)
            .is_some_and(|a| a.linking_port == event.sink_port);
        if matches
            && world.get::<AnalysisConsole>(source).is_some()
            && let Some(mut a) = world.get_mut::<ArtifactAnalyzer>(analyzer)
        {
            a.console = Some(source);
        }
    });
    world.subscribe::<ArtifactAnalyzer, LinkAttempt>(|world, analyzer, event| {
        if world
            .get::<ArtifactAnalyzer>(analyzer)
            .is_some_and(|a| a.console.is_some())
        {
            event.cancelled = true;
        }
    });
    world.subscribe::<ArtifactAnalyzer, SinkPortDisconnected>(|world, analyzer, event| {
        if let Some(mut a) = world.get_mut::<ArtifactAnalyzer>(analyzer)
            && a.linking_port == event.port
        {
            a.console = None;
        }
    });
    // Консоль.
    world.subscribe::<AnalysisConsole, MapInit>(|world, console, _| {
        let Some(port) = world
            .get::<AnalysisConsole>(console)
            .map(|c| c.linking_port.clone())
        else {
            return;
        };
        for sink in linked_sinks(world, console, &port) {
            if world.get::<ArtifactAnalyzer>(sink).is_none() {
                continue;
            }
            if let Some(mut c) = world.get_mut::<AnalysisConsole>(console) {
                c.analyzer_entity = Some(sink);
            }
            if let Some(mut a) = world.get_mut::<ArtifactAnalyzer>(sink) {
                a.console = Some(console);
            }
            break;
        }
    });
    world.subscribe::<AnalysisConsole, NewLink>(|world, console, event| {
        let sink = event.sink;
        let matches = world
            .get::<AnalysisConsole>(console)
            .is_some_and(|c| c.linking_port == event.source_port);
        if matches
            && world.get::<ArtifactAnalyzer>(sink).is_some()
            && let Some(mut c) = world.get_mut::<AnalysisConsole>(console)
        {
            c.analyzer_entity = Some(sink);
        }
    });
    world.subscribe::<AnalysisConsole, LinkAttempt>(|world, console, event| {
        if world
            .get::<AnalysisConsole>(console)
            .is_some_and(|c| c.analyzer_entity.is_some())
        {
            event.cancelled = true;
        }
    });
    world.subscribe::<AnalysisConsole, SourcePortDisconnected>(|world, console, event| {
        if let Some(mut c) = world.get_mut::<AnalysisConsole>(console)
            && c.linking_port == event.port
        {
            c.analyzer_entity = None;
        }
    });
    world.subscribe::<AnalysisConsole, BoundUiOpened>(|world, console, _| {
        update_console_ui(world, console);
    });
    world.subscribe::<AnalysisConsole, BoundUiMessage<AnalysisConsoleExtract>>(
        |world, console, _| extract(world, console),
    );
    // Дробилка.
    world.subscribe::<ArtifactCrusher, crate::emag::GotEmagged>(|world, crusher, event| {
        if !crate::emag::interaction_applies(world, crusher, event) {
            return;
        }
        let Some(mut c) = world.get_mut::<ArtifactCrusher>(crusher) else {
            return;
        };
        if c.auto_lock {
            return;
        }
        c.auto_lock = true;
        event.handled = true;
    });
    world.subscribe::<ArtifactCrusher, ComponentStartup>(|world, crusher, _| {
        if let Some(name) = world
            .get::<ArtifactCrusher>(crusher)
            .map(|c| c.output_container_name.clone())
        {
            world.ensure_container(crusher, &name, ContainerKind::List);
        }
    });
    world.subscribe::<ArtifactCrusher, StorageAfterOpen>(|world, crusher, _| {
        stop_crushing(world, crusher, true);
        if let Some(name) = world
            .get::<ArtifactCrusher>(crusher)
            .map(|c| c.output_container_name.clone())
        {
            world.empty_container(crusher, &name);
        }
    });
    world.subscribe::<ArtifactCrusher, StorageOpenAttempt>(|world, crusher, event| {
        if world
            .get::<ArtifactCrusher>(crusher)
            .is_some_and(|c| c.auto_lock && c.crushing)
        {
            event.cancelled = true;
        }
    });
    world.subscribe::<ArtifactCrusher, Examined>(|world, crusher, event| {
        let auto_lock = world
            .get::<ArtifactCrusher>(crusher)
            .is_some_and(|c| c.auto_lock);
        let key = if auto_lock {
            "artifact-crusher-examine-autolocks"
        } else {
            "artifact-crusher-examine-no-autolocks"
        };
        event.push_markup(loc(world, key, &[]), 0);
    });
    world.subscribe::<ArtifactCrusher, GetVerbs>(|world, crusher, event| {
        if event.kind != VerbKind::Alternative
            || !event.can_access
            || !event.can_interact
            || world.get::<crate::hands::Hands>(event.user).is_none()
            || world
                .get::<ArtifactCrusher>(crusher)
                .is_none_or(|c| c.crushing)
            || storage_contents(world, crusher).is_empty()
            || !crate::power::is_powered(world, crusher)
        {
            return;
        }
        let text = loc(world, "artifact-crusher-verb-start-crushing", &[]);
        let mut verb = Verb::new(VerbKind::Alternative, text, move |world| {
            start_crushing(world, crusher);
        });
        verb.priority = 2;
        event.verbs.push(verb);
    });
    world.subscribe::<ArtifactCrusher, PowerChanged>(|world, crusher, event| {
        if !event.powered {
            stop_crushing(world, crusher, true);
        }
    });
    // Сканер узлов.
    world.subscribe::<NodeScannerConnected, XenoArtifactDestroyed>(|world, scanner, _| {
        world.remove_comp::<NodeScannerConnected>(scanner);
    });
    world.subscribe::<NodeScannerConnected, ComponentRemove>(|world, scanner, _| {
        let Some(artifact) = world
            .get::<NodeScannerConnected>(scanner)
            .and_then(|c| c.attached_to)
        else {
            return;
        };
        if world.get_entity(artifact).is_ok() {
            crate::xeno_artifact::try_detach_entity(world, artifact, scanner);
        }
    });
    world.subscribe::<NodeScanner, BeforeRangedInteract>(|world, scanner, event| {
        let Some(target) = event.target else {
            return;
        };
        if event.handled || !event.can_reach || world.get::<XenoArtifact>(target).is_none() {
            return;
        }
        let user = event.user;
        attach_scanner(world, scanner, target, user);
        event.handled = true;
    });
    world.subscribe::<NodeScanner, GetVerbs>(|world, scanner, event| {
        if event.kind != VerbKind::Utility
            || !event.can_access
            || event.using != Some(scanner)
            || world.get::<XenoArtifactUnlocking>(event.target).is_none()
        {
            return;
        }
        let (user, target) = (event.user, event.target);
        let text = loc(world, "node-scan-tooltip", &[]);
        event
            .verbs
            .push(Verb::new(VerbKind::Utility, text, move |world| {
                attach_scanner(world, scanner, target, user);
            }));
    });
    world.subscribe::<NodeScanner, BoundUiOpened>(|world, scanner, _| {
        update_scanner_ui(world, scanner);
    });
    // Подавители.
    world.subscribe::<SuppressArtifactContainer, astrocore_map::EntInsertedIntoContainer>(
        |world, _, event| {
            let entity = event.entity;
            if world.get::<XenoArtifact>(entity).is_some() {
                crate::xeno_artifact::set_suppressed(world, entity, true);
            }
        },
    );
    world.subscribe::<SuppressArtifactContainer, astrocore_map::EntRemovedFromContainer>(
        |world, _, event| {
            let entity = event.entity;
            if world.get::<XenoArtifact>(entity).is_some() {
                crate::xeno_artifact::set_suppressed(world, entity, false);
            }
        },
    );
    // Случайный вид.
    world.subscribe::<RandomArtifactSprite, MapInit>(|world, artifact, _| {
        let Some((min, max)) = world
            .get::<RandomArtifactSprite>(artifact)
            .map(|s| (s.min_sprite, s.max_sprite))
        else {
            return;
        };
        let index = crate::random::random(world).range(min, max + 1);
        world.set_appearance(artifact, SPRITE_INDEX, index);
        crate::item::set_held_prefix(world, artifact, Some(format!("ano{index:02}")));
    });
    world.subscribe::<RandomArtifactSprite, ArtifactUnlockingStarted>(|world, artifact, _| {
        world.set_appearance(artifact, IS_UNLOCKING, true);
    });
    world.subscribe::<RandomArtifactSprite, ArtifactUnlockingFinished>(|world, artifact, _| {
        world.set_appearance(artifact, IS_UNLOCKING, false);
    });
    world.subscribe::<RandomArtifactSprite, XenoArtifactActivated>(|world, artifact, _| {
        world.set_appearance(artifact, IS_ACTIVATED, true);
        let current = now(world);
        if let Some(mut s) = world.get_mut::<RandomArtifactSprite>(artifact) {
            s.activation_start = Some(current);
        }
    });
    world.add_game_systems(Update, update);
}

#[cfg(test)]
mod tests;
