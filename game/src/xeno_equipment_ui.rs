//! Ксеноархеология на клиенте. Окно консоли анализа: слева сведения о выбранном узле (имя,
//! класс, заперт/открыт/активен, прочность, эффект, триггеры) и кнопки «серверы» и
//! «извлечь» (3 с показывается список извлечённых очков), справа граф узлов артефакта по
//! сегментам и глубине; узел выбирается щелчком. Окно сканера узлов: подключён ли,
//! состояние артефакта, сработавшие узлы. Вид артефакта: номер спрайта, свечение при
//! разблокировке, вспышка срабатывания. Образец — `AnalysisConsoleBoundUserInterface`,
//! `AnalysisConsoleMenu`, `XenoArtifactGraphControl`, `NodeScannerBoundUserInterface`,
//! `NodeScannerDisplay`, `RandomArtifactSpriteSystem` (клиент) SS14 @ 2f4a2aad.
//!
//! Как в SS14: раскладка графа — те же отступы и зажимы (радиус узла 25, ряды по глубине
//! снизу вверх, сегменты слева направо); цвета узлов: активный — сливовый, открытый —
//! белый, доступный для разблокировки — серо-синий, запертый — серый; ребро белое, если
//! открыт его исходный узел; сумма в списке извлечения всегда 0 (`_extractionSum` в SS14
//! не растёт); триггеры без сведений подписаны строкой эффекта. Отличие: данные приходят
//! состоянием окна от сервера ([`crate::xeno_equipment::AnalysisConsoleState`]); граф
//! рисуется узлами интерфейса в поле постоянного размера; наведённый узел не подсвечивается
//! заливкой. Вид артефакта — слева сверху, 128×128 на тёмной панели (`ArtifactView`).

use astrocore_audio::{AudioWorldExt, SoundSource, SoundSpecifier};
use astrocore_client::{Sprite, UiAction, UiSpriteView, UiStyle, WindowKinds};
use astrocore_ecs::{EventWorldExt, GameTime};
use astrocore_loc::LocArg;
use astrocore_math::Vec2;
use astrocore_net::{AppearanceChange, AppearanceValue, AppearanceWorldExt, NetEntities};
use astrocore_ui::{OpenUi, OpenUis, UiWorldExt};
use bevy::prelude::*;
use bevy::ui::DeprecatedInteraction as Interaction;
use bevy_ecs::entity::Entity as GameEntity;
use bevy_ecs::world::World as GameWorld;

use crate::cargo_ui::{button, column, redraw, row, text};
use crate::research::ConsoleServerSelection;
use crate::xeno_equipment::{
    AnalysisConsole, AnalysisConsoleExtract, AnalysisConsoleState, AnalysisNodeInfo, ArtifactState,
    CONSOLE_UI_KEY, IS_ACTIVATED, IS_UNLOCKING, NodeScannerState, RandomArtifactSprite,
    SPRITE_INDEX,
};

const CONSOLE_KIND: &str = "AnalysisConsoleBoundUserInterface";
const SCANNER_KIND: &str = "NodeScannerBoundUserInterface";
/// Сколько показывается список извлечения (`ExtractInfoDisplayForDuration`), секунды.
const EXTRACT_INFO_DURATION: f64 = 3.0;

/// Поле графа: ширина и высота.
pub const GRAPH_SIZE: Vec2 = Vec2::new(640.0, 440.0);
const NODE_RADIUS: f32 = 25.0;
const NODE_DIAMETER: f32 = NODE_RADIUS * 2.0;
const MIN_Y_SPACING: f32 = NODE_DIAMETER * 0.75;
const MAX_Y_SPACING: f32 = NODE_DIAMETER * 1.5;
const MIN_X_SPACING: f32 = NODE_DIAMETER * 0.33;
const MAX_X_SPACING: f32 = NODE_DIAMETER;
const MIN_X_SEGMENT_SPACING: f32 = NODE_DIAMETER * 0.5;
const MAX_X_SEGMENT_SPACING: f32 = NODE_DIAMETER * 3.0;

const LOCKED: Color = Color::srgb(
    0x77 as f32 / 255.0,
    0x77 as f32 / 255.0,
    0x77 as f32 / 255.0,
);
const ACTIVE: Color = Color::srgb(221.0 / 255.0, 160.0 / 255.0, 221.0 / 255.0);
const UNLOCKED: Color = Color::WHITE;
const UNLOCKABLE: Color = Color::srgb(119.0 / 255.0, 136.0 / 255.0, 153.0 / 255.0);
const SELECTED_FILL: Color = Color::srgb(105.0 / 255.0, 105.0 / 255.0, 105.0 / 255.0);

/// Выбор в окне консоли. Ресурс мира клиента.
#[derive(bevy_ecs::resource::Resource, Debug, Default, Clone)]
pub struct AnalysisMenu {
    pub console: Option<GameEntity>,
    pub selected: Option<u32>,
    /// До какого времени показывать список извлечения и его строки.
    pub extract_until: Option<f64>,
    pub extract_lines: Vec<String>,
}

/// Узел на поле графа: номер вершины и центр (пиксели от левого верхнего угла).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlacedNode {
    pub index: u32,
    pub center: Vec2,
}

/// Узлы сегмента по глубине в порядке сегмента (`GetDepthOrderedNodes`).
fn depth_ordered<'a>(nodes: &[&'a AnalysisNodeInfo]) -> Vec<(i32, Vec<&'a AnalysisNodeInfo>)> {
    let mut out: Vec<(i32, Vec<&AnalysisNodeInfo>)> = Vec::new();
    for node in nodes {
        match out.iter_mut().find(|(d, _)| *d == node.depth) {
            Some((_, list)) => list.push(node),
            None => out.push((node.depth, vec![node])),
        }
    }
    out
}

fn biggest_tier(ordered: &[(i32, Vec<&AnalysisNodeInfo>)]) -> usize {
    ordered.iter().map(|(_, l)| l.len()).max().unwrap_or(0)
}

/// Ширина сегмента (`GetBiggestWidth`).
fn biggest_width(ordered: &[(i32, Vec<&AnalysisNodeInfo>)]) -> f32 {
    let num = biggest_tier(ordered) as f32;
    NODE_DIAMETER * num + MIN_X_SPACING * (num - 1.0)
}

/// `Math.Clamp` C#: `NaN` проходит как есть.
fn clamp(value: f32, min: f32, max: f32) -> f32 {
    if value < min {
        min
    } else if value > max {
        max
    } else {
        value
    }
}

/// Раскладка графа (`XenoArtifactGraphControl.Draw`, `GetNodePos`) в поле `size`.
pub fn graph_layout(state: &AnalysisConsoleState, size: Vec2) -> Vec<PlacedNode> {
    let by_index = |i: u32| state.nodes.iter().find(|n| n.index == i);
    let segments: Vec<Vec<&AnalysisNodeInfo>> = state
        .segments
        .iter()
        .map(|s| s.iter().filter_map(|i| by_index(*i)).collect::<Vec<_>>())
        .filter(|s| !s.is_empty())
        .collect();
    if segments.is_empty() {
        return Vec::new();
    }
    let max_depth = state.nodes.iter().map(|n| n.depth).max().unwrap_or(0) as f32;
    let mut bottom_left = Vec2::new(NODE_RADIUS, size.y - NODE_RADIUS);
    let control_height = bottom_left.y;
    let control_width = size.x - NODE_RADIUS;
    let y_spacing = if max_depth != 0.0 {
        clamp(
            (control_height - (max_depth + 1.0) * NODE_DIAMETER) / max_depth,
            MIN_Y_SPACING,
            MAX_Y_SPACING,
        )
    } else {
        0.0
    };
    let ordered: Vec<_> = segments.iter().map(|s| depth_ordered(s)).collect();
    let segment_widths: f32 = ordered.iter().map(|o| biggest_width(o)).sum();
    let count = segments.len() as f32;
    let segment_spacing = if count > 1.0 {
        clamp(
            (control_width - segment_widths) / (count - 1.0),
            MIN_X_SEGMENT_SPACING,
            MAX_X_SEGMENT_SPACING,
        )
    } else {
        0.0
    };
    let segment_offset =
        ((control_width - segment_widths - segment_spacing * (count - 1.0)) / 2.0).max(0.0);
    bottom_left.x += segment_offset;
    bottom_left.y -=
        (control_height - y_spacing * max_depth - NODE_DIAMETER * (max_depth + 1.0)) / 2.0;
    let mut placed = Vec::new();
    for ordered in &ordered {
        let tier = biggest_tier(ordered) as f32;
        let widest = (NODE_DIAMETER + MIN_X_SPACING) * tier;
        for (depth, layer) in ordered {
            let in_layer = layer.len() as f32;
            let x_spacing = if in_layer > 1.0 {
                clamp(
                    (widest - NODE_DIAMETER * in_layer) / (in_layer - 1.0),
                    MIN_X_SPACING,
                    MAX_X_SPACING,
                )
            } else {
                MAX_X_SPACING
            };
            let layer_offset =
                (widest - x_spacing * (in_layer - 1.0) - NODE_DIAMETER * in_layer) / 2.0;
            for (i, node) in layer.iter().enumerate() {
                let i = i as f32;
                let x = NODE_DIAMETER * i + x_spacing * i + layer_offset;
                let y = -(NODE_DIAMETER + y_spacing) * *depth as f32;
                placed.push(PlacedNode {
                    index: node.index,
                    center: bottom_left + Vec2::new(x, y),
                });
            }
        }
        bottom_left.x += biggest_width(ordered) + segment_spacing;
    }
    placed
}

/// Цвет узла (`Draw`).
pub fn node_color(node: &AnalysisNodeInfo) -> Color {
    if node.active {
        ACTIVE
    } else if !node.locked {
        UNLOCKED
    } else if node.unlockable {
        UNLOCKABLE
    } else {
        LOCKED
    }
}

/// Строки сведений об узле (`SetSelectedNode`): пары «подпись — значение».
pub fn node_lines(world: &GameWorld, node: &AnalysisNodeInfo) -> Vec<(String, String)> {
    let state = if node.active {
        2
    } else if node.locked {
        0
    } else {
        1
    };
    let percent = node.durability as f32 / node.max_durability.max(1) as f32;
    let color = if percent >= 0.75 {
        "lime"
    } else if percent >= 0.5 {
        "yellow"
    } else {
        "red"
    };
    let has_info = if node.has_info { "true" } else { "false" };
    let triggers = if node.has_info {
        let list: Vec<String> = node
            .triggers
            .iter()
            .map(|t| format!("- {}", text(world, t, &[])))
            .collect();
        text(
            world,
            "analysis-console-info-triggered-value",
            &[("triggers", LocArg::from(list.join("\n")))],
        )
    } else {
        text(
            world,
            "analysis-console-info-effect-value",
            &[("state", LocArg::from("false"))],
        )
    };
    let class = text(
        world,
        &format!("artifact-node-class-{}", (node.predecessors + 1).min(6)),
        &[],
    );
    vec![
        (
            text(world, "analysis-console-info-id", &[]),
            text(
                world,
                "analysis-console-info-id-value",
                &[("id", LocArg::from(node.id.clone()))],
            ),
        ),
        (
            text(world, "analysis-console-info-class", &[]),
            text(
                world,
                "analysis-console-info-class-value",
                &[("class", LocArg::from(class))],
            ),
        ),
        (
            text(world, "analysis-console-info-locked", &[]),
            text(
                world,
                "analysis-console-info-locked-value",
                &[("state", LocArg::from(state))],
            ),
        ),
        (
            text(world, "analysis-console-info-durability", &[]),
            text(
                world,
                "analysis-console-info-durability-value",
                &[
                    ("color", LocArg::from(color)),
                    ("current", LocArg::from(node.durability)),
                    ("max", LocArg::from(node.max_durability)),
                ],
            ),
        ),
        (
            text(world, "analysis-console-info-effect", &[]),
            text(
                world,
                "analysis-console-info-effect-value",
                &[
                    ("state", LocArg::from(has_info)),
                    ("info", LocArg::from(node.effect.clone())),
                ],
            ),
        ),
        (text(world, "analysis-console-info-trigger", &[]), triggers),
    ]
}

/// Строки списка извлечения (`StartExtract`).
pub fn extract_lines(world: &GameWorld, state: &AnalysisConsoleState) -> Vec<String> {
    let mut lines: Vec<String> = state
        .nodes
        .iter()
        .filter(|n| n.research_value > 0)
        .map(|n| {
            text(
                world,
                "analysis-console-extract-value",
                &[
                    ("id", LocArg::from(n.id.clone())),
                    ("value", LocArg::from(n.research_value)),
                ],
            )
        })
        .collect();
    if lines.is_empty() {
        lines.push(text(world, "analysis-console-extract-none", &[]));
    }
    lines
}

fn now(world: &GameWorld) -> f64 {
    world
        .get_resource::<GameTime>()
        .map_or(0.0, |t| t.cur_time().as_secs_f64())
}

fn start_extract(world: &mut GameWorld, console: GameEntity) {
    let state = world
        .get_resource::<OpenUis>()
        .and_then(|o| {
            o.list
                .iter()
                .find(|u| u.entity == console && u.kind == CONSOLE_KIND)
        })
        .and_then(|u| u.state::<AnalysisConsoleState>());
    let Some(state) = state.filter(|s| s.artifact.is_some()) else {
        return;
    };
    let lines = extract_lines(world, &state);
    let until = now(world) + EXTRACT_INFO_DURATION;
    {
        let mut menu = world.get_resource_or_insert_with(AnalysisMenu::default);
        menu.extract_lines = lines;
        menu.extract_until = Some(until);
    }
    let sound = world
        .get::<AnalysisConsole>(console)
        .and_then(|c| c.scan_finished_sound.clone())
        .unwrap_or_else(|| SoundSpecifier::path("/Audio/Machines/scan_finish.ogg"));
    world.play_local(&sound, SoundSource::Global);
    world.send_ui_message(console, CONSOLE_UI_KEY, &AnalysisConsoleExtract);
    redraw(world);
}

fn select(world: &mut GameWorld, index: u32) {
    world
        .get_resource_or_insert_with(AnalysisMenu::default)
        .selected = Some(index);
    redraw(world);
}

fn graph(
    commands: &mut Commands,
    parent: Entity,
    state: &AnalysisConsoleState,
    selected: Option<u32>,
    world: &GameWorld,
    style: &UiStyle,
) {
    let field = commands
        .spawn((
            ChildOf(parent),
            Node {
                width: Val::Px(GRAPH_SIZE.x),
                height: Val::Px(GRAPH_SIZE.y),
                margin: UiRect::all(Val::Px(10.0)),
                ..default()
            },
            BackgroundColor(Color::BLACK),
        ))
        .id();
    if state.artifact.is_none() {
        let key = if state.has_analyzer {
            "analysis-console-info-no-artifact"
        } else {
            "analysis-console-info-no-scanner"
        };
        commands.spawn((
            ChildOf(field),
            Node {
                margin: UiRect::all(Val::Auto),
                ..default()
            },
            style.text(text(world, key, &[]), 14.0),
        ));
        return;
    }
    let placed = graph_layout(state, GRAPH_SIZE);
    let center_of = |i: u32| placed.iter().find(|p| p.index == i).map(|p| p.center);
    // Рёбра: от верха узла к низу последователя.
    for node in &state.nodes {
        let Some(from) = center_of(node.index).map(|c| c - Vec2::new(0.0, NODE_RADIUS)) else {
            continue;
        };
        let color = if node.locked { LOCKED } else { UNLOCKED };
        for successor in &node.successors {
            let Some(to) = center_of(*successor).map(|c| c + Vec2::new(0.0, NODE_RADIUS)) else {
                continue;
            };
            let delta = to - from;
            let length = delta.length();
            let middle = (from + to) / 2.0;
            commands.spawn((
                ChildOf(field),
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(middle.x - length / 2.0),
                    top: Val::Px(middle.y - 1.0),
                    width: Val::Px(length),
                    height: Val::Px(2.0),
                    ..default()
                },
                UiTransform {
                    rotation: Rot2::radians(delta.y.atan2(delta.x)),
                    ..default()
                },
                BackgroundColor(color),
            ));
        }
    }
    for node in &state.nodes {
        let Some(center) = center_of(node.index) else {
            continue;
        };
        let color = node_color(node);
        let index = node.index;
        let fill = if selected == Some(index) {
            SELECTED_FILL
        } else {
            Color::NONE
        };
        commands.spawn((
            ChildOf(field),
            Interaction::default(),
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(center.x - NODE_RADIUS),
                top: Val::Px(center.y - NODE_RADIUS),
                width: Val::Px(NODE_DIAMETER),
                height: Val::Px(NODE_DIAMETER),
                border: UiRect::all(Val::Px(2.0)),
                border_radius: BorderRadius::MAX,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            BorderColor::all(color),
            BackgroundColor(fill),
            UiAction::new(move |world| select(world, index)),
            children![(style.text(node.id.clone(), 16.0), TextColor(color))],
        ));
    }
}

fn console_window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let console = ui.entity;
    let state = ui.state::<AnalysisConsoleState>().unwrap_or_default();
    let menu = world
        .get_resource::<AnalysisMenu>()
        .filter(|m| m.console == Some(console))
        .cloned()
        .unwrap_or_default();
    // Выбранный узел пропал — снять выбор.
    let selected = menu
        .selected
        .filter(|i| state.nodes.iter().any(|n| n.index == *i));
    let body = row(commands, content);
    let left = commands
        .spawn((
            ChildOf(body),
            Node {
                flex_direction: FlexDirection::Column,
                width: Val::Px(240.0),
                margin: UiRect::all(Val::Px(10.0)),
                row_gap: Val::Px(4.0),
                ..default()
            },
        ))
        .id();
    // Вид артефакта (`ArtifactView`, масштаб 4).
    let back = commands
        .spawn((
            ChildOf(left),
            Node {
                width: Val::Px(128.0),
                height: Val::Px(128.0),
                align_self: AlignSelf::Center,
                ..default()
            },
            BackgroundColor(Color::srgb_u8(0x1b, 0x1b, 0x1e)),
        ))
        .id();
    if let Some(artifact) = state
        .artifact
        .and_then(|net| world.get_resource::<NetEntities>()?.entity(net))
        .filter(|e| world.get_entity(*e).is_ok())
    {
        commands.spawn((
            ChildOf(back),
            Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                ..default()
            },
            UiSpriteView {
                entity: artifact,
                direction: 0,
            },
        ));
    }
    let extracting = menu.extract_until.is_some_and(|until| now(world) < until);
    if extracting {
        let list = column(commands, left);
        for line in &menu.extract_lines {
            commands.spawn((ChildOf(list), style.text(line.clone(), 12.0)));
        }
        commands.spawn((
            ChildOf(left),
            style.text(
                text(
                    world,
                    "analysis-console-extract-sum",
                    &[("value", LocArg::from(0))],
                ),
                12.0,
            ),
        ));
    } else {
        match selected.and_then(|i| state.nodes.iter().find(|n| n.index == i)) {
            Some(node) => {
                for (label, value) in node_lines(world, node) {
                    let line = row(commands, left);
                    commands.spawn((ChildOf(line), style.text(label, 12.0)));
                    commands.spawn((ChildOf(line), style.text(value, 12.0)));
                }
            }
            None if state.artifact.is_some() => {
                commands.spawn((
                    ChildOf(left),
                    style.text(text(world, "analysis-console-no-node", &[]), 13.0),
                ));
            }
            None => {}
        }
        let buttons = row(commands, left);
        button(
            commands,
            buttons,
            style,
            &text(world, "analysis-console-server-list-button", &[]),
            true,
            UiAction::new(move |world| {
                world.send_ui_message(console, CONSOLE_UI_KEY, &ConsoleServerSelection);
            }),
        );
        button(
            commands,
            buttons,
            style,
            &text(world, "analysis-console-extract-button", &[]),
            state.artifact.is_some(),
            UiAction::new(move |world| start_extract(world, console)),
        );
    }
    graph(commands, body, &state, selected, world, style);
}

/// Строки окна сканера (`NodeScannerDisplay.Update`).
pub fn scanner_lines(world: &GameWorld, state: &NodeScannerState) -> (String, String) {
    let artifact = match state.state {
        ArtifactState::None => "\u{2800}".to_owned(),
        ArtifactState::Ready => text(world, "node-scanner-artifact-state-ready", &[]),
        ArtifactState::Unlocking => text(world, "node-scanner-artifact-state-unlocking", &[]),
        ArtifactState::Cooldown => text(world, "node-scanner-artifact-state-cooldown", &[]),
    };
    let connected = text(
        world,
        if state.connected {
            "node-scanner-artifact-connected"
        } else {
            "node-scanner-artifact-non-connected"
        },
        &[],
    );
    (artifact, connected)
}

fn scanner_window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let Some(state) = ui.state::<NodeScannerState>() else {
        return;
    };
    let (artifact, connected) = scanner_lines(world, &state);
    let list = column(commands, content);
    commands.spawn((ChildOf(list), style.text(connected, 14.0)));
    commands.spawn((ChildOf(list), style.text(artifact, 14.0)));
    if state.triggered.is_empty() {
        commands.spawn((
            ChildOf(list),
            style.text(text(world, "node-scan-no-data", &[]), 13.0),
        ));
        return;
    }
    let nodes = row(commands, list);
    for id in &state.triggered {
        button(commands, nodes, style, id, false, UiAction::new(|_| {}));
    }
}

/// Список извлечения истёк — перерисовать.
fn tick_extract(mut game: ResMut<astrocore_client::Game>) {
    let world = &mut game.0;
    let current = now(world);
    let expired = world
        .get_resource::<AnalysisMenu>()
        .and_then(|m| m.extract_until)
        .is_some_and(|until| current >= until);
    if expired {
        if let Some(mut menu) = world.get_resource_mut::<AnalysisMenu>() {
            menu.extract_until = None;
        }
        redraw(world);
    }
}

/// Меню консоли: другая консоль — заново.
fn track_console(mut game: ResMut<astrocore_client::Game>) {
    let world = &mut game.0;
    let console = world.get_resource::<OpenUis>().and_then(|o| {
        o.list
            .iter()
            .find(|u| u.kind == CONSOLE_KIND)
            .map(|u| u.entity)
    });
    let Some(console) = console else {
        return;
    };
    let mut menu = world.get_resource_or_insert_with(AnalysisMenu::default);
    if menu.console != Some(console) {
        *menu = AnalysisMenu {
            console: Some(console),
            ..AnalysisMenu::default()
        };
    }
}

// Вид артефакта.

fn appearance_bool(world: &GameWorld, entity: GameEntity, key: &str) -> bool {
    matches!(
        world.appearance(entity, key),
        Some(AppearanceValue::Bool(true))
    )
}

/// Слои по виду (`RandomArtifactSpriteSystem.OnAppearanceChange`).
fn on_appearance(world: &mut GameWorld, entity: GameEntity) {
    let Some(AppearanceValue::Int(index)) = world.appearance(entity, SPRITE_INDEX).cloned() else {
        return;
    };
    let unlocking = appearance_bool(world, entity, IS_UNLOCKING);
    let activated = appearance_bool(world, entity, IS_ACTIVATED);
    let Some(mut sprite) = world.get::<Sprite>(entity).cloned() else {
        return;
    };
    let state = format!("ano{index:02}");
    let Some(base) = sprite.layer_index("enum.ArtifactsVisualLayers.Base") else {
        return;
    };
    match sprite.layer_index("enum.ArtifactsVisualLayers.UnlockingEffect") {
        Some(effect) => {
            sprite.layers[base].state = Some(state.clone());
            sprite.layers[effect].state = Some(format!("{state}_on"));
            sprite.layers[effect].visible = unlocking;
            if let Some(flash) = sprite.layer_index("enum.ArtifactsVisualLayers.ActivationEffect") {
                sprite.layers[flash].state = Some("artifact-activation".into());
                sprite.layers[flash].visible = activated;
            }
        }
        None => {
            let suffix = if unlocking { "_on" } else { "" };
            sprite.layers[base].state = Some(format!("{state}{suffix}"));
        }
    }
    if let Some(mut current) = world.get_mut::<Sprite>(entity)
        && *current != sprite
    {
        *current = sprite;
    }
}

pub(crate) fn install(world: &mut GameWorld) {
    world.subscribe::<RandomArtifactSprite, AppearanceChange>(|world, entity, _| {
        on_appearance(world, entity)
    });
}

/// Окна консоли анализа и сканера узлов.
pub struct XenoEquipmentUiPlugin;

impl Plugin for XenoEquipmentUiPlugin {
    fn build(&self, app: &mut App) {
        let mut kinds = app.world_mut().resource_mut::<WindowKinds>();
        kinds.register(CONSOLE_KIND, console_window);
        kinds.register(SCANNER_KIND, scanner_window);
        app.add_systems(Update, (track_console, tick_extract));
    }
}

#[cfg(test)]
mod tests;
