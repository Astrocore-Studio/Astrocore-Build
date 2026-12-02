//! Окно консоли тревог атмосферы на клиенте: имя станции, карта грида консоли (свои
//! цвета стен и пола, мигающая консоль, отметки тревог по уровню — с переключателями
//! «нет данных», «норма», «внимание», «опасность», области датчиков цветом уровня; не
//! выбранные при выборе тускнеют, выбранная мигает и всегда видна), вкладки «тревоги»
//! (активные незаглушённые, с числом), «воздушные», «пожарные»; строка — уровень, имя и
//! адрес; нажатие выбирает тревогу и наводит карту, у выбранной воздушной — температура,
//! давление, кислород и прочие газы с уровнями; флажок заглушает тревогу на этой консоли
//! (2,5 с «заглушается…», пока строка ещё во вкладке тревог). Образец —
//! `AtmosAlertsComputerBoundUserInterface`, `AtmosAlertsComputerWindow`,
//! `AtmosAlarmEntryContainer` клиента SS14 @ 2f4a2aad.
//!
//! Как в SS14: окно, получив показания не той тревоги, что выбрана, снова сообщает выбор
//! и показаний не рисует; после конца заглушения выбор снимается, если заглушалась
//! выбранная.
//! Щелчок по отметке выбирает тревогу и, если нужно, её вкладку.
//! Отличия: отметки — цветные точки вместо круга, треугольника и квадрата; прокрутки к
//! выбранному нет.

use std::collections::HashMap;

use astrocore_client::{Game, UiAction, UiStyle, WindowKinds, spawn_button, spawn_label};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::Transform;
use astrocore_net::NetEntity;
use astrocore_ui::{OpenUi, OpenUis, UiWorldExt};
use bevy::prelude::*;
use bevy_ecs::entity::Entity as GameEntity;
use bevy_ecs::world::World as GameWorld;

use crate::atmos_alarms::AtmosAlarmType;
use crate::atmos_alerts::{
    ATMOS_ALERTS_UI_KEY, ATMOS_ALERTS_UI_KIND, AtmosAlertsComputer, AtmosAlertsComputerEntry,
    AtmosAlertsComputerGroup, AtmosAlertsComputerMessage, AtmosAlertsComputerState,
    AtmosAlertsFocusDeviceData,
};
use crate::examine::loc;
use crate::nav_map::NavMap;
use crate::nav_map::regions::region_overlays;
use crate::nav_map::render::{NavMapBlip, NavMapLayers, map_center, multiply_color};
use crate::station_map_ui::{
    NavMapCanvasContents, NavMapPick, change_view, row, spawn_map_canvas_with, spawn_view_controls,
};

/// Сколько секунд идёт заглушение (`SilencingDuration`).
pub const SILENCING_DURATION: f32 = 2.5;

const SELECTED: Color = Color::srgb(0.25, 0.55, 0.3);
/// Цвета (`_wallColor`, `_tileColor`, `_regionBaseColor`, `_inactiveColor`, `_goodColor`,
/// `_warningColor`, `_dangerColor`, `_untrackedEntColor`).
const WALL: [u8; 4] = [64, 64, 64, 255];
const TILE: [u8; 4] = [28, 28, 28, 255];
const REGION_BASE: [u8; 4] = [154, 154, 154, 255];
const INACTIVE: [u8; 4] = [0x55, 0x55, 0x55, 255];
const GOOD: [u8; 4] = [50, 205, 50, 255];
const WARNING: [u8; 4] = [255, 182, 72, 255];
const DANGER: [u8; 4] = [255, 67, 67, 255];
const DIM_GRAY: [u8; 4] = [105, 105, 105, 255];
const CYAN: [u8; 4] = [0, 255, 255, 255];
/// Цвета текста уровней (`Palettes.Status`, `Palettes.Neutral`).
const STATUS_GOOD: [u8; 3] = [0x3c, 0x85, 0x4a];
const STATUS_WARNING: [u8; 3] = [0xc1, 0x8e, 0x36];
const STATUS_CRITICAL: [u8; 3] = [0xb6, 0x21, 0x24];
const NEUTRAL: [u8; 3] = [0x55, 0x55, 0x55];

/// Что выбрано в окне консоли. Ресурс мира клиента.
#[derive(bevy_ecs::resource::Resource, Debug, Clone)]
pub struct AtmosAlertsView {
    pub tab: usize,
    pub tracked: Option<NetEntity>,
    /// Показывать ли на карте: нет данных, норма, внимание, опасность.
    pub show: [bool; 4],
    /// Заглушаемые: сколько секунд осталось.
    pub silencing: HashMap<NetEntity, f32>,
}

impl Default for AtmosAlertsView {
    fn default() -> Self {
        Self {
            tab: 0,
            tracked: None,
            show: [false, false, true, true],
            silencing: HashMap::new(),
        }
    }
}

fn view(world: &GameWorld) -> AtmosAlertsView {
    world
        .get_resource::<AtmosAlertsView>()
        .cloned()
        .unwrap_or_default()
}

fn change(f: impl Fn(&mut AtmosAlertsView) + Send + Sync + 'static) -> UiAction {
    UiAction::new(move |world| {
        f(&mut world.get_resource_or_insert_with(AtmosAlertsView::default));
        if let Some(mut open) = world.get_resource_mut::<OpenUis>() {
            open.revision += 1;
        }
    })
}

/// Цвет отметки уровня (`GetBlipTexture`); у «взломана» отметки нет.
/// Картинка отметки по тревоге (`GetBlipTexture`).
pub fn blip_texture(state: AtmosAlarmType) -> Option<&'static str> {
    use crate::nav_map::render::{BEVELED_CIRCLE, BEVELED_SQUARE, BEVELED_TRIANGLE};
    match state {
        AtmosAlarmType::Invalid | AtmosAlarmType::Normal => Some(BEVELED_CIRCLE),
        AtmosAlarmType::Warning => Some(BEVELED_TRIANGLE),
        AtmosAlarmType::Danger => Some(BEVELED_SQUARE),
        AtmosAlarmType::Emagged => None,
    }
}

pub fn blip_color(state: AtmosAlarmType) -> Option<[u8; 4]> {
    match state {
        AtmosAlarmType::Invalid => Some(INACTIVE),
        AtmosAlarmType::Normal => Some(GOOD),
        AtmosAlarmType::Warning => Some(WARNING),
        AtmosAlarmType::Danger => Some(DANGER),
        AtmosAlarmType::Emagged => None,
    }
}

/// Цвет области (`TryGetSensorRegionColor`): уровень × основу, не выбранные — тусклее.
pub fn region_color(
    state: AtmosAlarmType,
    owner: NetEntity,
    tracked: Option<NetEntity>,
) -> Option<[u8; 4]> {
    let mut color = multiply_color(blip_color(state)?, REGION_BASE);
    if tracked.is_some_and(|t| t != owner) {
        color = multiply_color(color, DIM_GRAY);
    }
    Some(color)
}

/// Активные тревоги (`_activeAlarms`): хуже нормы и не заглушённые (или заглушаемые).
pub fn active_alarms(
    state: &AtmosAlertsComputerState,
    silenced: &std::collections::BTreeSet<NetEntity>,
    silencing: &HashMap<NetEntity, f32>,
) -> Vec<AtmosAlertsComputerEntry> {
    state
        .air_alarms
        .iter()
        .chain(&state.fire_alarms)
        .filter(|e| {
            e.alarm_state > AtmosAlarmType::Normal
                && (!silenced.contains(&e.net_entity) || silencing.contains_key(&e.net_entity))
        })
        .cloned()
        .collect()
}

fn alarm_state_of(state: &AtmosAlertsComputerState, net: NetEntity) -> AtmosAlarmType {
    state
        .air_alarms
        .iter()
        .chain(&state.fire_alarms)
        .find(|e| e.net_entity == net)
        .map_or(AtmosAlarmType::Invalid, |e| e.alarm_state)
}

fn state_text_color(state: AtmosAlarmType) -> Color {
    let [r, g, b] = match state {
        AtmosAlarmType::Normal => STATUS_GOOD,
        AtmosAlarmType::Warning => STATUS_WARNING,
        AtmosAlarmType::Danger => STATUS_CRITICAL,
        _ => NEUTRAL,
    };
    Color::srgb_u8(r, g, b)
}

fn state_key(state: AtmosAlarmType) -> &'static str {
    match state {
        AtmosAlarmType::Normal => "atmos-alerts-window-normal-state",
        AtmosAlarmType::Warning => "atmos-alerts-window-warning-state",
        AtmosAlarmType::Danger => "atmos-alerts-window-danger-state",
        _ => "atmos-alerts-window-invalid-state",
    }
}

fn colored(commands: &mut Commands, parent: Entity, style: &UiStyle, text: &str, color: Color) {
    let label = spawn_label(commands, parent, style, text);
    commands.entity(label).insert(TextColor(color));
}

/// Число с двумя знаками, как `FixedPoint2`.
fn fixed(value: f32) -> String {
    crate::fixed_point::FixedPoint2::from_f32(value).to_string()
}

fn gas_abbreviation(world: &GameWorld, gas: &str) -> String {
    world
        .get_resource::<astrocore_prototypes::Prototypes>()
        .and_then(|p| p.resolved_node("gas", gas))
        .and_then(|n| n.get("abbreviation")?.as_str().map(str::to_owned))
        .map_or_else(|| gas.to_owned(), |key| loc(world, &key, &[]))
}

/// Показания выбранной воздушной тревоги (`UpdateEntry`, фокус).
fn focus_details(
    commands: &mut Commands,
    parent: Entity,
    world: &GameWorld,
    style: &UiStyle,
    entry: &AtmosAlertsComputerEntry,
    focus: Option<&AtmosAlertsFocusDeviceData>,
) {
    if entry.alarm_state == AtmosAlarmType::Invalid {
        spawn_label(
            commands,
            parent,
            style,
            &loc(world, "atmos-alerts-window-no-data-available", &[]),
        );
        return;
    }
    let Some(focus) = focus else {
        return;
    };
    let (kelvin, temperature_state) = focus.temperature;
    let line = row(commands, parent);
    spawn_label(
        commands,
        line,
        style,
        &loc(world, "atmos-alerts-window-temperature-label", &[]),
    );
    let text = loc(
        world,
        "atmos-alerts-window-temperature-value",
        &[
            ("valueInC", LocArg::from(fixed(kelvin - 273.15))),
            ("valueInK", LocArg::from(fixed(kelvin))),
        ],
    );
    colored(
        commands,
        line,
        style,
        &text,
        state_text_color(temperature_state),
    );
    let line = row(commands, parent);
    spawn_label(
        commands,
        line,
        style,
        &loc(world, "atmos-alerts-window-pressure-label", &[]),
    );
    let text = loc(
        world,
        "atmos-alerts-window-pressure-value",
        &[("value", LocArg::from(fixed(focus.pressure.0)))],
    );
    colored(
        commands,
        line,
        style,
        &text,
        state_text_color(focus.pressure.1),
    );
    let (oxygen, oxygen_state) = focus
        .gases
        .get("Oxygen")
        .map_or((0.0, AtmosAlarmType::Invalid), |g| (g.1 * 100.0, g.2));
    let line = row(commands, parent);
    spawn_label(
        commands,
        line,
        style,
        &loc(world, "atmos-alerts-window-oxygenation-label", &[]),
    );
    let text = loc(
        world,
        "atmos-alerts-window-oxygenation-value",
        &[("value", LocArg::from(fixed(oxygen)))],
    );
    colored(commands, line, style, &text, state_text_color(oxygen_state));
    spawn_label(
        commands,
        parent,
        style,
        &loc(world, "atmos-alerts-window-other-gases-label", &[]),
    );
    let line = row(commands, parent);
    let mut others: Vec<(&String, &(f32, f32, AtmosAlarmType))> =
        focus.gases.iter().filter(|(g, _)| *g != "Oxygen").collect();
    others.sort_by_key(|(g, _)| crate::atmos::gas::gas_index(g));
    if others.is_empty() {
        let [r, g, b] = NEUTRAL;
        colored(
            commands,
            line,
            style,
            &loc(world, "atmos-alerts-window-other-gases-value-nil", &[]),
            Color::srgb_u8(r, g, b),
        );
    }
    for (gas, (_, percent, state)) in others {
        let text = loc(
            world,
            "atmos-alerts-window-other-gases-value",
            &[
                ("shorthand", LocArg::from(gas_abbreviation(world, gas))),
                ("value", LocArg::from(fixed(percent * 100.0))),
            ],
        );
        colored(commands, line, style, &text, state_text_color(*state));
    }
}

#[allow(clippy::too_many_arguments)]
fn entry_row(
    commands: &mut Commands,
    parent: Entity,
    world: &GameWorld,
    style: &UiStyle,
    console: GameEntity,
    entry: &AtmosAlertsComputerEntry,
    view: &AtmosAlertsView,
    silenced: &std::collections::BTreeSet<NetEntity>,
    focus: Option<&AtmosAlertsFocusDeviceData>,
    center: astrocore_math::Vec2,
    alerts_tab: bool,
) {
    let line = row(commands, parent);
    colored(
        commands,
        line,
        style,
        &loc(world, state_key(entry.alarm_state), &[]),
        state_text_color(entry.alarm_state),
    );
    let name = loc(
        world,
        "atmos-alerts-window-alarm-label",
        &[
            ("name", LocArg::from(entry.entity_name.clone())),
            ("address", LocArg::from(entry.address.clone())),
        ],
    );
    let net = entry.net_entity;
    let target = astrocore_math::Vec2::new(entry.position.0, entry.position.1) - center;
    let pick = change_view(console, move |v| v.offset = target);
    let tracked = view.tracked == Some(net);
    let button = spawn_button(
        commands,
        line,
        style,
        &name,
        UiAction::new(move |world| {
            let mut alerts = world.get_resource_or_insert_with(AtmosAlertsView::default);
            alerts.tracked = if alerts.tracked == Some(net) {
                None
            } else {
                Some(net)
            };
            let tracked = alerts.tracked;
            world.send_ui_message(
                console,
                ATMOS_ALERTS_UI_KEY,
                &AtmosAlertsComputerMessage::FocusChange(tracked),
            );
            if tracked.is_some() {
                (pick.0)(world);
            } else if let Some(mut open) = world.get_resource_mut::<OpenUis>() {
                open.revision += 1;
            }
        }),
    );
    if tracked {
        commands.entity(button).insert(BackgroundColor(SELECTED));
    }
    // Флажок заглушения.
    let checked = silenced.contains(&net) || view.silencing.contains_key(&net);
    let mark = if checked { "[x]" } else { "[ ]" };
    spawn_button(
        commands,
        line,
        style,
        &format!(
            "{mark} {}",
            loc(world, "atmos-alerts-window-silence-alerts", &[])
        ),
        UiAction::new(move |world| {
            let mut alerts = world.get_resource_or_insert_with(AtmosAlertsView::default);
            let silence = !checked;
            if silence {
                alerts.silencing.insert(net, SILENCING_DURATION);
            } else {
                alerts.silencing.remove(&net);
            }
            world.send_ui_message(
                console,
                ATMOS_ALERTS_UI_KEY,
                &AtmosAlertsComputerMessage::DeviceSilenced {
                    device: net,
                    silence,
                },
            );
            if let Some(mut open) = world.get_resource_mut::<OpenUis>() {
                open.revision += 1;
            }
        }),
    );
    if alerts_tab && view.silencing.contains_key(&net) {
        spawn_label(
            commands,
            parent,
            style,
            &loc(world, "atmos-alerts-window-alerts-being-silenced", &[]),
        );
    }
    if tracked && entry.group == AtmosAlertsComputerGroup::AirAlarm {
        focus_details(commands, parent, world, style, entry, focus);
    }
}

fn window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let console = ui.entity;
    let state = ui.state::<AtmosAlertsComputerState>().unwrap_or_default();
    let Some(comp) = world.get::<AtmosAlertsComputer>(console) else {
        return;
    };
    let view = view(world);
    // Показания не той тревоги — снова сообщить выбор (`UpdateUI`).
    let mut focus = state.focus.clone();
    if view.tracked != focus.as_ref().map(|f| f.net_entity) {
        let tracked = view.tracked;
        commands.queue(move |bevy: &mut World| {
            if let Some(mut game) = bevy.get_resource_mut::<Game>() {
                game.0.send_ui_message(
                    console,
                    ATMOS_ALERTS_UI_KEY,
                    &AtmosAlertsComputerMessage::FocusChange(tracked),
                );
            }
        });
        focus = None;
    }
    let grid = world.get::<Transform>(console).and_then(Transform::grid);
    let station_name = grid.map_or_else(
        || loc(world, "atmos-alerts-window-unknown-location", &[]),
        |g| world.entity_name(g),
    );
    spawn_label(commands, content, style, &station_name);
    let center = grid
        .and_then(|g| world.get::<NavMap>(g))
        .map(|nav| map_center(&crate::nav_map::geometry::build(nav)))
        .unwrap_or_default();
    // Карта.
    if let Some(grid) = grid {
        let mut blips = Vec::new();
        let mut picks = Vec::new();
        let active_nets: Vec<NetEntity> =
            active_alarms(&state, &comp.silenced_devices, &view.silencing)
                .into_iter()
                .map(|e| e.net_entity)
                .collect();
        for (key, device) in &comp.atmos_devices {
            let net = NetEntity(*key as u32);
            let alarm = alarm_state_of(&state, net);
            if view.tracked != Some(net) {
                let index = match alarm {
                    AtmosAlarmType::Invalid => Some(0),
                    AtmosAlarmType::Normal => Some(1),
                    AtmosAlarmType::Warning => Some(2),
                    AtmosAlarmType::Danger => Some(3),
                    AtmosAlarmType::Emagged => None,
                };
                if index.is_some_and(|i| !view.show[i]) {
                    continue;
                }
            }
            let (Some(mut color), Some(texture)) = (blip_color(alarm), blip_texture(alarm)) else {
                continue;
            };
            if view.tracked.is_some_and(|t| t != net) {
                color = multiply_color(color, DIM_GRAY);
            }
            let local = astrocore_math::Vec2::new(device.position.0, device.position.1);
            blips.push(NavMapBlip::new(
                local,
                texture,
                color,
                view.tracked == Some(net),
            ));
            // Щелчок по отметке выбирает тревогу и её вкладку (`SetTrackedEntityFromNavMap`).
            let switch_tab = view.tab != 0 || !active_nets.contains(&net);
            let group = device.group;
            picks.push(NavMapPick {
                local,
                action: UiAction::new(move |world| {
                    let mut alerts = world.get_resource_or_insert_with(AtmosAlertsView::default);
                    alerts.tracked = Some(net);
                    if switch_tab {
                        match group {
                            AtmosAlertsComputerGroup::AirAlarm => alerts.tab = 1,
                            AtmosAlertsComputerGroup::FireAlarm => alerts.tab = 2,
                            AtmosAlertsComputerGroup::Invalid => {}
                        }
                    }
                    world.send_ui_message(
                        console,
                        ATMOS_ALERTS_UI_KEY,
                        &AtmosAlertsComputerMessage::FocusChange(Some(net)),
                    );
                    if let Some(mut open) = world.get_resource_mut::<OpenUis>() {
                        open.revision += 1;
                    }
                }),
            });
        }
        if let (Some(at), Some(grid_at)) = (
            astrocore_map::TransformWorldExt::world_transform(world, console),
            astrocore_map::TransformWorldExt::world_transform(world, grid),
        ) {
            blips.push(NavMapBlip::new(
                grid_at.to_local(at.position),
                crate::nav_map::render::BEVELED_CIRCLE,
                CYAN,
                true,
            ));
        }
        let mut regions: Vec<(i32, crate::nav_map::regions::NavMapRegionOverlay)> = Vec::new();
        if let Some(nav) = world.get::<NavMap>(grid) {
            for (owner, mut overlay) in region_overlays(nav, ATMOS_ALERTS_UI_KEY) {
                let owner = NetEntity(owner as u32);
                let alarm = alarm_state_of(&state, owner);
                let Some(color) = region_color(alarm, owner, view.tracked) else {
                    continue;
                };
                overlay.color = color;
                let priority = if view.tracked == Some(owner) {
                    999
                } else {
                    alarm as i32
                };
                regions.push((priority, overlay));
            }
        }
        regions.sort_by_key(|(priority, _)| *priority);
        spawn_view_controls(commands, content, world, style, console);
        spawn_map_canvas_with(
            commands,
            content,
            console,
            grid,
            NavMapCanvasContents {
                tracked: None,
                blips,
                layers: NavMapLayers {
                    wall_color: WALL,
                    tile_color: TILE,
                    regions: regions.into_iter().map(|(_, o)| o).collect(),
                    overlay_lines: Vec::new(),
                },
                picks,
            },
        );
    }
    // Легенда и переключатели.
    let toggles = row(commands, content);
    spawn_label(
        commands,
        toggles,
        style,
        &loc(world, "atmos-alerts-window-toggle-overlays", &[]),
    );
    for (index, state_type) in [
        AtmosAlarmType::Invalid,
        AtmosAlarmType::Normal,
        AtmosAlarmType::Warning,
        AtmosAlarmType::Danger,
    ]
    .into_iter()
    .enumerate()
    {
        let mark = if view.show[index] { "[x]" } else { "[ ]" };
        let button = spawn_button(
            commands,
            toggles,
            style,
            &format!("{mark} {}", loc(world, state_key(state_type), &[])),
            change(move |v| v.show[index] = !v.show[index]),
        );
        if let Some([r, g, b, _]) = blip_color(state_type) {
            commands
                .entity(button)
                .insert(BorderColor::all(Color::srgb_u8(r, g, b)));
        }
    }
    // Вкладки.
    let active = active_alarms(&state, &comp.silenced_devices, &view.silencing);
    let tabs = row(commands, content);
    let alerts_title = if active.is_empty() {
        loc(world, "atmos-alerts-window-tab-no-alerts", &[])
    } else {
        loc(
            world,
            "atmos-alerts-window-tab-alerts",
            &[("value", LocArg::from(active.len() as i64))],
        )
    };
    for (index, title) in [
        alerts_title,
        loc(world, "atmos-alerts-window-tab-air-alarms", &[]),
        loc(world, "atmos-alerts-window-tab-fire-alarms", &[]),
    ]
    .into_iter()
    .enumerate()
    {
        let button = spawn_button(
            commands,
            tabs,
            style,
            &title,
            change(move |v| v.tab = index),
        );
        if view.tab == index {
            commands.entity(button).insert(BackgroundColor(SELECTED));
        }
    }
    let list = match view.tab {
        1 => state.air_alarms.clone(),
        2 => state.fire_alarms.clone(),
        _ => active,
    };
    for entry in &list {
        entry_row(
            commands,
            content,
            world,
            style,
            console,
            entry,
            &view,
            &comp.silenced_devices,
            focus.as_ref(),
            center,
            view.tab == 0,
        );
    }
    if view.tab == 0 && list.is_empty() {
        let [r, g, b] = STATUS_GOOD;
        let text = astrocore_loc::remove_markup(&loc(
            world,
            "atmos-alerts-window-no-active-alerts",
            &[("color", LocArg::from(format!("#{r:02X}{g:02X}{b:02X}")))],
        ));
        spawn_label(commands, content, style, &text);
    }
    spawn_label(
        commands,
        content,
        style,
        &loc(world, "atmos-alerts-window-flavor-left", &[]),
    );
}

/// Ход заглушения (`FrameUpdate`): по окончании выбор снимается, если заглушалась
/// выбранная.
fn tick_silencing(mut game: ResMut<Game>, time: Res<Time>) {
    let world = &mut game.0;
    let Some(mut alerts) = world.get_resource_mut::<AtmosAlertsView>() else {
        return;
    };
    if alerts.silencing.is_empty() {
        return;
    }
    let delta = time.delta_secs();
    let mut finished = Vec::new();
    for (device, left) in alerts.silencing.iter_mut() {
        *left -= delta;
        if *left <= 0.0 {
            finished.push(*device);
        }
    }
    for device in &finished {
        alerts.silencing.remove(device);
        if alerts.tracked == Some(*device) {
            alerts.tracked = None;
        }
    }
    if !finished.is_empty()
        && let Some(mut open) = world.get_resource_mut::<OpenUis>()
    {
        open.revision += 1;
    }
}

/// Окно консоли тревог атмосферы.
pub struct AtmosAlertsUiPlugin;

impl Plugin for AtmosAlertsUiPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .resource_mut::<WindowKinds>()
            .register(ATMOS_ALERTS_UI_KIND, window);
        app.add_systems(Update, tick_silencing);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(net: u32, state: AtmosAlarmType) -> AtmosAlertsComputerEntry {
        AtmosAlertsComputerEntry {
            net_entity: NetEntity(net),
            position: (0.0, 0.0),
            group: AtmosAlertsComputerGroup::AirAlarm,
            alarm_state: state,
            entity_name: String::new(),
            address: String::new(),
        }
    }

    #[test]
    fn active_alarms_skip_normal_and_silenced_unless_silencing() {
        let state = AtmosAlertsComputerState {
            air_alarms: vec![
                entry(1, AtmosAlarmType::Normal),
                entry(2, AtmosAlarmType::Warning),
                entry(3, AtmosAlarmType::Danger),
            ],
            ..Default::default()
        };
        let silenced = [NetEntity(3)].into_iter().collect();
        let mut silencing = HashMap::new();
        let nets = |list: Vec<AtmosAlertsComputerEntry>| -> Vec<u32> {
            list.into_iter().map(|e| e.net_entity.0).collect()
        };
        assert_eq!(nets(active_alarms(&state, &silenced, &silencing)), vec![2]);
        silencing.insert(NetEntity(3), 1.0);
        assert_eq!(
            nets(active_alarms(&state, &silenced, &silencing)),
            vec![2, 3]
        );
    }

    #[test]
    fn region_colors_follow_the_level_and_dim_when_another_is_tracked() {
        assert_eq!(
            region_color(AtmosAlarmType::Danger, NetEntity(1), None),
            Some([154, 40, 40, 255])
        );
        assert_eq!(
            region_color(AtmosAlarmType::Danger, NetEntity(1), Some(NetEntity(2))),
            Some([63, 16, 16, 255])
        );
        assert_eq!(
            region_color(AtmosAlarmType::Emagged, NetEntity(1), None),
            None
        );
    }
}
