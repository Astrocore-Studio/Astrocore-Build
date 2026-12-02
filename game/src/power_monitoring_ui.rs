//! Окно консоли мониторинга энергосети на клиенте: имя станции, суммы (выработка, расход
//! аккумуляторов — красным, если больше 10 % выработки, нагрузка — красным, если больше
//! выработки и аккумуляторов), предупреждение о потребителе-нарушителе или сбоях сети,
//! карта грида консоли (свои цвета, кабели по видам — высокое оранжево-красным, среднее
//! жёлтым, АПЦ зелёным со смещением, при выборе сеть выбранного ярко, прочее тусклее;
//! переключатели видов кабелей; отметки устройств цветом группы, не связанные с выбранным
//! тусклее, выбранное мигает; мигающая консоль), вкладки групп (источники, СМЭС,
//! подстанции, АПЦ) с устройствами по имени: мощность в ваттах, заряд; у выбранного —
//! его источники и нагрузки. Образец — `PowerMonitoringConsoleBoundUserInterface`,
//! `PowerMonitoringWindow` (с `.Widgets`), `PowerMonitoringConsoleNavMapControl` клиента
//! SS14 @ 2f4a2aad.
//!
//! Как в SS14: устаревшие строки другой группы не показываются; выбор ребёнка набора на
//! карте выбирает главное устройство.
//! Отличия: `POWERWATTS` считается в коде (деление на 1000 и ключ `zzzz-fmt-power-watts`);
//! отметки — точки, стрелок источников и нагрузок нет; прокрутки к
//! выбранному нет. Щелчок по отметке выбирает устройство и его вкладку.

use std::collections::HashSet;

use astrocore_client::{UiAction, UiStyle, WindowKinds, spawn_button, spawn_label};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::Transform;
use astrocore_math::Vec2;
use astrocore_net::NetEntity;
use astrocore_ui::{OpenUi, OpenUis, UiWorldExt};
use bevy::prelude::*;
use bevy_ecs::entity::Entity as GameEntity;
use bevy_ecs::world::World as GameWorld;

use crate::examine::loc;
use crate::nav_map::NavMap;
use crate::nav_map::render::{
    NavMapBlip, NavMapLayers, linear_to_srgb, map_center, multiply_color,
};
use crate::power_monitoring::components::{
    CABLE_CHUNK_SIZE, POWER_NET_ABNORMALITIES, ROGUE_POWER_CONSUMER, cable_flag,
    cable_tile_from_index,
};
use crate::power_monitoring::{
    POWER_MONITORING_UI_KEY, POWER_MONITORING_UI_KIND, PowerCableChunk,
    PowerMonitoringCableNetworks, PowerMonitoringConsole, PowerMonitoringConsoleEntry,
    PowerMonitoringConsoleGroup, PowerMonitoringConsoleMessage, PowerMonitoringConsoleState,
    PowerMonitoringDeviceMetaData,
};
use crate::station_map_ui::{
    NavMapCanvasContents, NavMapPick, change_view, row, spawn_map_canvas_with, spawn_view_controls,
};

const SELECTED: Color = Color::srgb(0.25, 0.55, 0.3);
/// Цвета карты (`TileColor`, `WallColor`).
const TILE: [u8; 4] = [30, 57, 67, 255];
const WALL: [u8; 4] = [102, 164, 217, 255];
/// Кабели по видам (`_powerCableColors`, `_powerCableOffsets`).
const CABLE_COLORS: [[u8; 4]; 3] = [[255, 69, 0, 255], [255, 255, 0, 255], [50, 205, 50, 255]];
const CABLE_OFFSETS: [(f32, f32); 3] = [(-0.2, -0.2), (0.0, 0.0), (0.2, 0.2)];
const DIM_GRAY: [u8; 4] = [105, 105, 105, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];
const CYAN: [u8; 4] = [0, 255, 255, 255];
const WARNING_RED: Color = Color::srgb_u8(180, 0, 0);
/// Цвета отметок групп (`_groupBlips`).
const GROUP_COLORS: [(PowerMonitoringConsoleGroup, [u8; 4]); 4] = [
    (PowerMonitoringConsoleGroup::Generator, [128, 0, 128, 255]),
    (PowerMonitoringConsoleGroup::SMES, [255, 69, 0, 255]),
    (PowerMonitoringConsoleGroup::Substation, [255, 255, 0, 255]),
    (PowerMonitoringConsoleGroup::APC, [50, 205, 50, 255]),
];
/// Картинка отметки группы (`_groupBlips`).
fn group_texture(group: PowerMonitoringConsoleGroup) -> &'static str {
    use crate::nav_map::render::{
        BEVELED_CIRCLE, BEVELED_HEXAGON, BEVELED_SQUARE, BEVELED_TRIANGLE,
    };
    match group {
        PowerMonitoringConsoleGroup::Generator => BEVELED_CIRCLE,
        PowerMonitoringConsoleGroup::SMES => BEVELED_HEXAGON,
        PowerMonitoringConsoleGroup::Substation => BEVELED_SQUARE,
        PowerMonitoringConsoleGroup::APC => BEVELED_TRIANGLE,
        // У потребителей отметки нет: для них нет и цвета группы.
        PowerMonitoringConsoleGroup::Consumer => BEVELED_CIRCLE,
    }
}

const TABS: [(PowerMonitoringConsoleGroup, &str); 4] = [
    (
        PowerMonitoringConsoleGroup::Generator,
        "power-monitoring-window-label-sources",
    ),
    (
        PowerMonitoringConsoleGroup::SMES,
        "power-monitoring-window-label-smes",
    ),
    (
        PowerMonitoringConsoleGroup::Substation,
        "power-monitoring-window-label-substation",
    ),
    (
        PowerMonitoringConsoleGroup::APC,
        "power-monitoring-window-label-apc",
    ),
];

/// Что выбрано в окне. Ресурс мира клиента.
#[derive(bevy_ecs::resource::Resource, Debug, Clone, Default)]
pub struct PowerMonitoringView {
    pub focus: Option<NetEntity>,
    pub tab: PowerMonitoringConsoleGroup,
    /// Скрытые виды кабелей (`HiddenLineGroups`).
    pub hidden: HashSet<usize>,
}

fn view(world: &GameWorld) -> PowerMonitoringView {
    world
        .get_resource::<PowerMonitoringView>()
        .cloned()
        .unwrap_or_default()
}

fn redraw(world: &mut GameWorld) {
    if let Some(mut open) = world.get_resource_mut::<OpenUis>() {
        open.revision += 1;
    }
}

/// Сообщить выбор серверу (`SendPowerMonitoringConsoleMessageAction`).
fn send(
    world: &mut GameWorld,
    console: GameEntity,
    focus: Option<NetEntity>,
    group: PowerMonitoringConsoleGroup,
) {
    world.send_ui_message(
        console,
        POWER_MONITORING_UI_KEY,
        &PowerMonitoringConsoleMessage {
            focus_device: focus,
            focus_group: group,
        },
    );
}

/// Мощность с приставкой (`POWERWATTS`): делить на 1000, пока больше 1000 (до 5 раз).
pub fn power_watts(world: &GameWorld, value: f64) -> String {
    let mut divided = value;
    let mut places = 0;
    while divided > 1000.0 && places < 5 {
        divided /= 1000.0;
        places += 1;
    }
    loc(
        world,
        "zzzz-fmt-power-watts",
        &[
            ("divided", LocArg::from(format!("{divided:.1}"))),
            ("places", LocArg::from(places as i64)),
        ],
    )
}

/// Целое число с разделителями тысяч (`ToString("N0")`).
pub fn thousands(value: f64) -> String {
    let rounded = value.round() as i64;
    let digits = rounded.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if rounded < 0 {
        out.insert(0, '-');
    }
    out
}

/// Линии кабелей (`GetDecodedPowerCableChunks`): слитые отрезки по видам, в координатах
/// карты (ось Y перевёрнута), со смещением вида.
pub fn decoded_cable_lines(
    chunks: &std::collections::BTreeMap<(i32, i32), PowerCableChunk>,
) -> Vec<(Vec2, Vec2, usize)> {
    let mut lines = Vec::new();
    for (kind, &(ox, oy)) in CABLE_OFFSETS.iter().enumerate() {
        let mut horizontal = std::collections::HashMap::new();
        let mut horizontal_rev = std::collections::HashMap::new();
        let mut vertical = std::collections::HashMap::new();
        let mut vertical_rev = std::collections::HashMap::new();
        for (origin, chunk) in chunks {
            let mask = chunk.power_cable_data[kind];
            for index in 0..(CABLE_CHUNK_SIZE * CABLE_CHUNK_SIZE) {
                if mask & (1 << index) == 0 {
                    continue;
                }
                let relative = cable_tile_from_index(index);
                let tile = (
                    origin.0 * CABLE_CHUNK_SIZE + relative.0,
                    -(origin.1 * CABLE_CHUNK_SIZE + relative.1),
                );
                // Восточный сосед.
                let east = if relative.0 == CABLE_CHUNK_SIZE - 1 {
                    chunks.get(&(origin.0 + 1, origin.1)).is_some_and(|c| {
                        c.power_cable_data[kind] & cable_flag((0, relative.1)) != 0
                    })
                } else {
                    mask & cable_flag((relative.0 + 1, relative.1)) != 0
                };
                if east {
                    crate::nav_map::geometry::add_line(
                        tile,
                        (tile.0 + 1, tile.1),
                        &mut horizontal,
                        &mut horizontal_rev,
                    );
                }
                // Северный сосед.
                let north = if relative.1 == CABLE_CHUNK_SIZE - 1 {
                    chunks.get(&(origin.0, origin.1 + 1)).is_some_and(|c| {
                        c.power_cable_data[kind] & cable_flag((relative.0, 0)) != 0
                    })
                } else {
                    mask & cable_flag((relative.0, relative.1 + 1)) != 0
                };
                if north {
                    crate::nav_map::geometry::add_line(
                        (tile.0, tile.1 - 1),
                        tile,
                        &mut vertical,
                        &mut vertical_rev,
                    );
                }
            }
        }
        let shift = Vec2::new(0.5 + ox, -0.5 + oy);
        let to_vec = |(x, y): (i32, i32)| Vec2::new(x as f32, y as f32) + shift;
        let mut merged: Vec<_> = horizontal.into_iter().chain(vertical).collect();
        merged.sort();
        lines.extend(
            merged
                .into_iter()
                .map(|(a, b)| (to_vec(a), to_vec(b), kind)),
        );
    }
    lines
}

fn cable_overlay(
    networks: Option<&PowerMonitoringCableNetworks>,
    hidden: &HashSet<usize>,
) -> Vec<(Vec2, Vec2, [u8; 4], f32)> {
    let Some(networks) = networks else {
        return Vec::new();
    };
    let focus = decoded_cable_lines(&networks.focus_chunks);
    let modulator = if focus.is_empty() { WHITE } else { DIM_GRAY };
    let mut out = Vec::new();
    for (lines, modulator) in [
        (decoded_cable_lines(&networks.all_chunks), modulator),
        (focus, WHITE),
    ] {
        for (a, b, kind) in lines {
            if hidden.contains(&kind) {
                continue;
            }
            let color = linear_to_srgb(multiply_color(CABLE_COLORS[kind], modulator));
            out.push((a, b, color, 0.1));
        }
    }
    out
}

/// Строки по имени устройства (`AlphabeticalSort`).
fn sorted_entries(
    entries: &[PowerMonitoringConsoleEntry],
    console: &PowerMonitoringConsole,
) -> Vec<(
    PowerMonitoringConsoleEntry,
    Option<PowerMonitoringDeviceMetaData>,
)> {
    let mut out: Vec<_> = entries
        .iter()
        .map(|e| {
            (
                e.clone(),
                console
                    .device_meta_data
                    .get(&u64::from(e.net_entity.0))
                    .cloned(),
            )
        })
        .collect();
    out.sort_by(|a, b| match (&a.1, &b.1) {
        (None, _) => std::cmp::Ordering::Less,
        (_, None) => std::cmp::Ordering::Greater,
        (Some(x), Some(y)) => x.entity_name.cmp(&y.entity_name),
    });
    out
}

/// Кнопка устройства (`UpdateWindowEntryButton`): имя, мощность, заряд.
#[allow(clippy::too_many_arguments)]
fn entry_button(
    commands: &mut Commands,
    parent: Entity,
    world: &GameWorld,
    style: &UiStyle,
    console: GameEntity,
    entry: &PowerMonitoringConsoleEntry,
    meta: Option<&PowerMonitoringDeviceMetaData>,
    view: &PowerMonitoringView,
    center: Vec2,
) {
    let Some(meta) = meta else {
        return;
    };
    let line = row(commands, parent);
    // Значок устройства (`SpritePath`, `SpriteState`).
    if !meta.sprite_path.is_empty() && !meta.sprite_state.is_empty() {
        commands.spawn((
            ChildOf(line),
            Node {
                width: Val::Px(32.0),
                height: Val::Px(32.0),
                ..default()
            },
            astrocore_client::UiTexture::rsi(&meta.sprite_path, &meta.sprite_state),
        ));
    }
    let net = entry.net_entity;
    let group = entry.group;
    let target = Vec2::new(meta.position.0, meta.position.1) - center;
    let pick = change_view(console, move |v| v.offset = target);
    let button = spawn_button(
        commands,
        line,
        style,
        &meta.entity_name,
        UiAction::new(move |world| {
            let mut power = world.get_resource_or_insert_with(PowerMonitoringView::default);
            if power.focus == Some(net) {
                power.focus = None;
                send(world, console, None, group);
                redraw(world);
                return;
            }
            power.focus = Some(net);
            power.tab = group;
            send(world, console, Some(net), group);
            (pick.0)(world);
        }),
    );
    if view.focus == Some(net) {
        commands.entity(button).insert(BackgroundColor(SELECTED));
    }
    spawn_label(
        commands,
        line,
        style,
        &loc(
            world,
            "power-monitoring-window-button-value",
            &[("value", LocArg::from(thousands(entry.power_value)))],
        ),
    );
    if let Some(level) = entry.battery_level {
        let label = spawn_label(commands, line, style, &format!("{:.0}%", level * 100.0));
        // Цвет по заряду (`Color.FromHsv(level × 0,33, 1, 1)`).
        let color = Color::hsv(level.clamp(0.0, 1.0) * 0.33 * 360.0, 1.0, 1.0);
        commands.entity(label).insert(TextColor(color));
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
    let Some(comp) = world.get::<PowerMonitoringConsole>(console) else {
        return;
    };
    let state = ui
        .state::<PowerMonitoringConsoleState>()
        .unwrap_or_default();
    let view = view(world);
    let grid = world.get::<Transform>(console).and_then(Transform::grid);
    let station_name = grid.map_or_else(
        || loc(world, "power-monitoring-window-unknown-location", &[]),
        |g| world.entity_name(g),
    );
    spawn_label(commands, content, style, &station_name);
    // Предупреждение (`UpdateWarningLabel`).
    let warning = if comp.flags & ROGUE_POWER_CONSUMER != 0 {
        Some("power-monitoring-window-rogue-power-consumer")
    } else if comp.flags & POWER_NET_ABNORMALITIES != 0 {
        Some("power-monitoring-window-power-net-abnormalities")
    } else {
        None
    };
    if let Some(key) = warning {
        let text = astrocore_loc::remove_markup(&loc(world, key, &[]));
        let label = spawn_label(commands, content, style, &text);
        commands.entity(label).insert(TextColor(WARNING_RED));
    }
    // Суммы.
    let (sources, battery, loads) = (
        state.total_sources,
        state.total_battery_usage,
        state.total_loads,
    );
    for (key, value, red) in [
        ("power-monitoring-window-total-sources", sources, false),
        (
            "power-monitoring-window-total-battery-usage",
            battery,
            sources * 0.1111 < battery,
        ),
        (
            "power-monitoring-window-total-loads",
            loads,
            sources + battery < loads
                && ((sources + battery) - loads).abs()
                    > 0.1 * (sources + battery).abs().max(loads.abs()),
        ),
    ] {
        let line = row(commands, content);
        spawn_label(commands, line, style, &loc(world, key, &[]));
        let label = spawn_label(commands, line, style, &power_watts(world, value));
        if red {
            commands.entity(label).insert(TextColor(WARNING_RED));
        }
    }
    let center = grid
        .and_then(|g| world.get::<NavMap>(g))
        .map(|nav| map_center(&crate::nav_map::geometry::build(nav)))
        .unwrap_or_default();
    // Карта.
    if let Some(grid) = grid {
        let mut interest: Vec<NetEntity> = Vec::new();
        if let Some(focus) = view.focus {
            interest.push(focus);
            interest.extend(state.focus_sources.iter().map(|e| e.net_entity));
            interest.extend(state.focus_loads.iter().map(|e| e.net_entity));
        }
        let mut blips = Vec::new();
        let mut picks = Vec::new();
        for (key, meta) in &comp.device_meta_data {
            let Some((_, color)) = GROUP_COLORS.iter().find(|(g, _)| *g == meta.group) else {
                continue;
            };
            let used = NetEntity(meta.collection_master.unwrap_or(*key) as u32);
            let mut color = *color;
            if view.focus.is_some_and(|f| f != used) && !interest.contains(&used) {
                color = multiply_color(color, DIM_GRAY);
            }
            let local = Vec2::new(meta.position.0, meta.position.1);
            blips.push(NavMapBlip::new(
                local,
                group_texture(meta.group),
                color,
                view.focus == Some(used),
            ));
            // Щелчок выбирает устройство (главное — вместо ребёнка набора) и его вкладку
            // (`SetTrackedEntityFromNavMap`).
            let group = meta.group;
            picks.push(NavMapPick {
                local,
                action: UiAction::new(move |world| {
                    let mut power = world.get_resource_or_insert_with(PowerMonitoringView::default);
                    power.focus = Some(used);
                    power.tab = group;
                    send(world, console, Some(used), group);
                    redraw(world);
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
                    regions: Vec::new(),
                    overlay_lines: cable_overlay(
                        world.get::<PowerMonitoringCableNetworks>(console),
                        &view.hidden,
                    ),
                },
                picks,
            },
        );
    }
    // Переключатели кабелей.
    let toggles = row(commands, content);
    spawn_label(
        commands,
        toggles,
        style,
        &loc(world, "power-monitoring-window-show-cable-networks", &[]),
    );
    for (kind, key) in [
        (0, "power-monitoring-window-show-hv-cable"),
        (1, "power-monitoring-window-show-mv-cable"),
        (2, "power-monitoring-window-show-lv-cable"),
    ] {
        let mark = if view.hidden.contains(&kind) {
            "[ ]"
        } else {
            "[x]"
        };
        spawn_button(
            commands,
            toggles,
            style,
            &format!("{mark} {}", loc(world, key, &[])),
            UiAction::new(move |world| {
                let mut power = world.get_resource_or_insert_with(PowerMonitoringView::default);
                if !power.hidden.remove(&kind) {
                    power.hidden.insert(kind);
                }
                redraw(world);
            }),
        );
    }
    // Вкладки групп.
    let tabs = row(commands, content);
    for (group, key) in TABS {
        let button = spawn_button(
            commands,
            tabs,
            style,
            &loc(world, key, &[]),
            UiAction::new(move |world| {
                let mut power = world.get_resource_or_insert_with(PowerMonitoringView::default);
                power.tab = group;
                let focus = power.focus;
                send(world, console, focus, group);
                redraw(world);
            }),
        );
        if view.tab == group {
            commands.entity(button).insert(BackgroundColor(SELECTED));
        }
    }
    // Устаревшие данные другой группы не показываются.
    if state
        .all_entries
        .first()
        .is_some_and(|e| e.group != view.tab)
    {
        return;
    }
    for (entry, meta) in sorted_entries(&state.all_entries, comp) {
        entry_button(
            commands,
            content,
            world,
            style,
            console,
            &entry,
            meta.as_ref(),
            &view,
            center,
        );
        if view.focus == Some(entry.net_entity) {
            for (list, label) in [
                (
                    &state.focus_sources,
                    "power-monitoring-window-label-sources",
                ),
                (&state.focus_loads, "power-monitoring-window-total-loads"),
            ] {
                if list.is_empty() {
                    continue;
                }
                spawn_label(commands, content, style, &loc(world, label, &[]));
                for (sub, sub_meta) in sorted_entries(list, comp) {
                    entry_button(
                        commands,
                        content,
                        world,
                        style,
                        console,
                        &sub,
                        sub_meta.as_ref(),
                        &view,
                        center,
                    );
                }
            }
        }
    }
    spawn_label(
        commands,
        content,
        style,
        &astrocore_loc::remove_markup(&loc(world, "power-monitoring-window-flavor-left", &[])),
    );
}

/// Окно консоли мониторинга энергосети.
pub struct PowerMonitoringUiPlugin;

impl Plugin for PowerMonitoringUiPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .resource_mut::<WindowKinds>()
            .register(POWER_MONITORING_UI_KIND, window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thousands_are_separated_like_n0() {
        assert_eq!(thousands(1234567.4), "1,234,567");
        assert_eq!(thousands(999.6), "1,000");
        assert_eq!(thousands(-2500.0), "-2,500");
    }

    #[test]
    fn neighbouring_cables_merge_across_chunks() {
        let mut chunks = std::collections::BTreeMap::new();
        let mut a = PowerCableChunk::new((0, 0));
        a.power_cable_data[0] = cable_flag((3, 0)) | cable_flag((4, 0));
        let mut b = PowerCableChunk::new((1, 0));
        b.power_cable_data[0] = cable_flag((0, 0));
        chunks.insert((0, 0), a);
        chunks.insert((1, 0), b);
        let lines = decoded_cable_lines(&chunks);
        assert_eq!(lines.len(), 1);
        let (start, end, kind) = lines[0];
        assert_eq!(kind, 0);
        assert_eq!((start.x.min(end.x), start.x.max(end.x)), (3.3, 5.3));
    }
}
