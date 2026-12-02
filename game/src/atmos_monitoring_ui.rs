//! Окно консоли мониторинга атмосферы на клиенте: имя станции, карта грида консоли с
//! цветами консоли, трубы — линиями цвета трубы × светло-серый по слоям (у выбранной
//! сети остальные тусклее; соседние отрезки сливаются), отметки устройств по прототипам
//! `navMapBlip` (у датчиков — цвет прототипа, у прочих — × цвет трубы; со смещением слоя,
//! где задано) и мигающая консоль; переключатели «трубы» и «датчики»; список сетей по
//! датчикам труб: подпись (этикетка или имя и адрес), у выбранной — температура,
//! давление, моли и доли газов (без питания — «нет данных»); выбор наводит карту и
//! выделяет сеть. Образец — `AtmosMonitoringConsoleBoundUserInterface`,
//! `AtmosMonitoringConsoleWindow`, `AtmosMonitoringConsoleNavMapControl`,
//! `AtmosMonitoringEntryContainer` клиента SS14 @ 2f4a2aad.
//!
//! Как в SS14: цвет линий труб переводится из линейного в sRGB; подпись без адреса
//! проходит через перевод как ключ.
//! Щелчок по отметке датчика выбирает его сеть.
//! Отличия: отметки — цветные точки без размера прототипа; прокрутки к выбранному нет.

use std::collections::HashMap;

use astrocore_client::{UiAction, UiStyle, WindowKinds, spawn_button, spawn_label};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::Transform;
use astrocore_math::Vec2;
use astrocore_net::NetEntity;
use astrocore_ui::{OpenUi, OpenUis};
use bevy::prelude::*;
use bevy_ecs::world::World as GameWorld;

use crate::atmos_monitoring::components::PIPE_CHUNK_SIZE;
use crate::atmos_monitoring::{
    ATMOS_MONITORING_UI_KIND, AtmosDeviceNavMapData, AtmosMonitoringConsole,
    AtmosMonitoringConsoleEntry, AtmosMonitoringConsoleState,
};
use crate::examine::loc;
use crate::nav_map::NavMap;
use crate::nav_map::render::{
    NavMapBlip, NavMapLayers, linear_to_srgb, map_center, multiply_color,
};
use crate::station_map_ui::{
    NavMapCanvasContents, NavMapPick, change_view, row, spawn_map_canvas_with, spawn_view_controls,
};

const SELECTED: Color = Color::srgb(0.25, 0.55, 0.3);
/// Прототип отметки датчика (`_gasPipeSensorProtoId`) и консоли (`_navMapConsoleProtoId`).
const SENSOR_BLIP: &str = "GasPipeSensor";
const CONSOLE_BLIP: &str = "NavMapConsole";
/// Цвета (`_basePipeNetColor`, `_unfocusedPipeNetColor`, `_unfocusedDeviceColor`).
const LIGHT_GRAY: [u8; 4] = [211, 211, 211, 255];
const DIM_GRAY: [u8; 4] = [105, 105, 105, 255];
/// Доли клетки слоёв (`_layerFraction`) и смещения слоёв у отметок (`_pipeLayerOffsets`).
const LAYER_FRACTION: [f32; 3] = [0.5, 0.75, 0.25];
const LAYER_OFFSETS: [(f32, f32); 3] = [(0.0, 0.0), (0.25, 0.25), (-0.25, -0.25)];
/// Полутолщина линии трубы вблизи (`LineThickness`).
const LINE_THICKNESS: f32 = 0.05;
/// Масштаб для слияния отрезков (`ScaleModifier`).
const SCALE_MODIFIER: f32 = 4.0;

/// Что выбрано в окне. Ресурс мира клиента.
#[derive(bevy_ecs::resource::Resource, Debug, Clone)]
pub struct AtmosMonitoringView {
    pub focus: Option<(NetEntity, i32)>,
    pub show_pipes: bool,
    pub show_sensors: bool,
}

impl Default for AtmosMonitoringView {
    fn default() -> Self {
        Self {
            focus: None,
            show_pipes: true,
            show_sensors: true,
        }
    }
}

fn view(world: &GameWorld) -> AtmosMonitoringView {
    world
        .get_resource::<AtmosMonitoringView>()
        .cloned()
        .unwrap_or_default()
}

fn change(f: impl Fn(&mut AtmosMonitoringView) + Send + Sync + 'static) -> UiAction {
    UiAction::new(move |world| {
        f(&mut world.get_resource_or_insert_with(AtmosMonitoringView::default));
        if let Some(mut open) = world.get_resource_mut::<OpenUis>() {
            open.revision += 1;
        }
    })
}

/// Линии труб консоли (`GetDecodedAtmosPipeChunks`): слитые отрезки в координатах карты
/// (ось Y перевёрнута) с цветом.
pub fn decoded_pipe_lines(
    console: &AtmosMonitoringConsole,
    focus_net: Option<i32>,
) -> Vec<(Vec2, Vec2, [u8; 4], f32)> {
    type Lines = HashMap<(i32, i32), (i32, i32)>;
    let mut horizontal: std::collections::BTreeMap<[u8; 4], (Lines, Lines)> = Default::default();
    let mut vertical: std::collections::BTreeMap<[u8; 4], (Lines, Lines)> = Default::default();
    let (north, south, west, east) = (1u64, 2u64, 4u64, 8u64);
    let scaled = |v: Vec2| {
        (
            (v.x * SCALE_MODIFIER).round() as i32,
            (v.y * SCALE_MODIFIER).round() as i32,
        )
    };
    for chunk in console.atmos_pipe_chunks.values() {
        for (subnet, &data) in &chunk.atmos_pipe_data {
            let mut color = multiply_color(subnet.color, LIGHT_GRAY);
            if focus_net.is_some_and(|f| f != subnet.net_id) {
                color = multiply_color(color, DIM_GRAY);
            }
            let fraction = LAYER_FRACTION[usize::from(subnet.pipe_layer).min(2)];
            let origin = Vec2::new(fraction, -fraction);
            let (h_lookup, h_reversed) = horizontal.entry(color).or_default();
            for tile_index in 0..(PIPE_CHUNK_SIZE * PIPE_CHUNK_SIZE) {
                if data == 0 {
                    continue;
                }
                let shift = tile_index * 4;
                if data & (0b1111 << shift) == 0 {
                    continue;
                }
                let relative = (tile_index / PIPE_CHUNK_SIZE, tile_index % PIPE_CHUNK_SIZE);
                let tile = Vec2::new(
                    (chunk.origin.0 * PIPE_CHUNK_SIZE + relative.0) as f32,
                    -((chunk.origin.1 * PIPE_CHUNK_SIZE + relative.1) as f32),
                );
                let has = |mask: u64| data & (mask << shift) > 0;
                let vert_origin = if has(north) {
                    Vec2::new(fraction, -1.0)
                } else {
                    origin
                };
                let vert_terminus = if has(south) {
                    Vec2::new(fraction, 0.0)
                } else {
                    origin
                };
                let horiz_origin = if has(east) {
                    Vec2::new(1.0, -fraction)
                } else {
                    origin
                };
                let horiz_terminus = if has(west) {
                    Vec2::new(0.0, -fraction)
                } else {
                    origin
                };
                crate::nav_map::geometry::add_line(
                    scaled(tile + horiz_origin),
                    scaled(tile + horiz_terminus),
                    h_lookup,
                    h_reversed,
                );
                let (v_lookup, v_reversed) = vertical.entry(color).or_default();
                crate::nav_map::geometry::add_line(
                    scaled(tile + vert_origin),
                    scaled(tile + vert_terminus),
                    v_lookup,
                    v_reversed,
                );
            }
        }
    }
    let unscale = |(x, y): (i32, i32)| Vec2::new(x as f32, y as f32) / SCALE_MODIFIER;
    let mut lines = Vec::new();
    for map in [horizontal, vertical] {
        for (color, (lookup, _)) in map {
            let srgb = linear_to_srgb(color);
            let mut sorted: Vec<_> = lookup.into_iter().collect();
            sorted.sort();
            for (origin, terminus) in sorted {
                lines.push((unscale(origin), unscale(terminus), srgb, LINE_THICKNESS));
            }
        }
    }
    lines
}

/// Прототип отметки (`NavMapBlipPrototype`): цвет, мигает ли, смещение слоя.
/// Запись отметки (`NavMapBlipPrototype`): цвет, мигает ли, со сдвигом слоя, картинки
/// по сторонам, масштаб.
struct BlipPrototype {
    color: [u8; 4],
    blinks: bool,
    offset: bool,
    textures: Vec<String>,
    scale: f32,
}

fn blip_prototype(world: &GameWorld, id: &str) -> Option<BlipPrototype> {
    let node = world
        .get_resource::<astrocore_prototypes::Prototypes>()?
        .resolved_node("navMapBlip", id)?;
    let color = node
        .get("color")
        .and_then(|c| c.as_str())
        .and_then(astrocore_math::Color::parse)
        .map_or([255, 255, 255, 255], astrocore_math::Color::to_bytes);
    let blinks = node
        .get("blinks")
        .and_then(|b| b.as_str())
        .is_some_and(|b| b.eq_ignore_ascii_case("true"));
    let offset = node
        .get("placement")
        .and_then(|p| p.as_str())
        .is_some_and(|p| p == "Offset");
    let textures = node
        .get("texturePaths")
        .and_then(|t| t.as_seq())
        .map(|list| {
            list.iter()
                .filter_map(|t| t.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let scale = node
        .get("scale")
        .and_then(|s| s.as_str())
        .and_then(|s| s.parse().ok())
        .unwrap_or(1.0);
    Some(BlipPrototype {
        color,
        blinks,
        offset,
        textures,
        scale,
    })
}

/// Отметка устройства (`AddTrackedEntityToNavMap`).
fn device_blip(
    world: &GameWorld,
    net: NetEntity,
    device: &AtmosDeviceNavMapData,
    view: &AtmosMonitoringView,
) -> Option<NavMapBlip> {
    let proto = blip_prototype(world, &device.nav_map_blip)?;
    // Картинка по стороне света: юг, восток, север, запад (`(int)Direction / 2`).
    let index = usize::from(device.direction / 2).min(proto.textures.len().checked_sub(1)?);
    let texture = proto.textures[index].clone();
    let (proto_color, proto_blinks, offset) = (proto.color, proto.blinks, proto.offset);
    let sensor = device.nav_map_blip == SENSOR_BLIP;
    let mut color = if sensor {
        proto_color
    } else {
        multiply_color(proto_color, device.pipe_color)
    };
    if view.focus.is_some_and(|(_, focus)| focus != device.net_id) {
        color = multiply_color(color, DIM_GRAY);
    }
    let mut local = Vec2::new(device.position.0, device.position.1);
    if offset && device.pipe_layer > 0 {
        let (dx, dy) = LAYER_OFFSETS[usize::from(device.pipe_layer).min(2)];
        local += Vec2::new(dx, dy);
    }
    Some(NavMapBlip {
        local,
        texture,
        color,
        blinks: proto_blinks || view.focus.is_some_and(|(f, _)| f == net),
        scale: proto.scale,
    })
}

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

/// Подпись сети (`UpdateEntry`): с адресом — «имя (адрес)», иначе имя через перевод.
pub fn entry_label(world: &GameWorld, entry: &AtmosMonitoringConsoleEntry) -> String {
    if entry.address.is_empty() {
        loc(world, &entry.entity_name, &[])
    } else {
        loc(
            world,
            "atmos-alerts-window-alarm-label",
            &[
                ("name", LocArg::from(entry.entity_name.clone())),
                ("address", LocArg::from(entry.address.clone())),
            ],
        )
    }
}

fn entry_details(
    commands: &mut Commands,
    parent: Entity,
    world: &GameWorld,
    style: &UiStyle,
    entry: &AtmosMonitoringConsoleEntry,
) {
    if !entry.is_powered {
        spawn_label(
            commands,
            parent,
            style,
            &loc(world, "atmos-alerts-window-no-data-available", &[]),
        );
        return;
    }
    let not_vacuum = entry.total_mol > 1e-6;
    let temperature = if not_vacuum {
        loc(
            world,
            "atmos-alerts-window-temperature-value",
            &[
                ("valueInC", LocArg::from(fixed(entry.temperature - 273.15))),
                ("valueInK", LocArg::from(fixed(entry.temperature))),
            ],
        )
    } else {
        loc(world, "atmos-alerts-window-invalid-value", &[])
    };
    for (label, value) in [
        ("atmos-alerts-window-temperature-label", temperature),
        (
            "atmos-alerts-window-pressure-label",
            loc(
                world,
                "atmos-alerts-window-pressure-value",
                &[("value", LocArg::from(fixed(entry.pressure)))],
            ),
        ),
        (
            "atmos-alerts-window-total-mol-label",
            loc(
                world,
                "atmos-alerts-window-total-mol-value",
                &[("value", LocArg::from(fixed(entry.total_mol)))],
            ),
        ),
    ] {
        let line = row(commands, parent);
        spawn_label(commands, line, style, &loc(world, label, &[]));
        spawn_label(commands, line, style, &value);
    }
    spawn_label(
        commands,
        parent,
        style,
        &loc(world, "atmos-monitoring-window-label-gases", &[]),
    );
    let line = row(commands, parent);
    if entry.gas_data.is_empty() {
        spawn_label(
            commands,
            line,
            style,
            &loc(world, "atmos-alerts-window-other-gases-value-nil", &[]),
        );
    }
    let mut gases: Vec<(&String, &f32)> = entry.gas_data.iter().collect();
    gases.sort_by_key(|(g, _)| crate::atmos::gas::gas_index(g));
    for (gas, percent) in gases {
        let text = loc(
            world,
            "atmos-alerts-window-other-gases-value",
            &[
                ("shorthand", LocArg::from(gas_abbreviation(world, gas))),
                ("value", LocArg::from(fixed(percent * 100.0))),
            ],
        );
        spawn_label(commands, line, style, &text);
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
    let Some(comp) = world.get::<AtmosMonitoringConsole>(console) else {
        return;
    };
    let state = ui
        .state::<AtmosMonitoringConsoleState>()
        .unwrap_or_default();
    let mut view = view(world);
    // Выбранное устройство пропало — снять выбор; сеть выбранного могла смениться.
    if let Some((focus, _)) = view.focus {
        match comp.atmos_devices.get(&u64::from(focus.0)) {
            Some(device) => view.focus = Some((focus, device.net_id)),
            None => view.focus = None,
        }
    }
    let grid = world.get::<Transform>(console).and_then(Transform::grid);
    let station_name = grid.map_or_else(
        || loc(world, "atmos-monitoring-window-unknown-location", &[]),
        |g| world.entity_name(g),
    );
    spawn_label(commands, content, style, &station_name);
    let center = grid
        .and_then(|g| world.get::<NavMap>(g))
        .map(|nav| map_center(&crate::nav_map::geometry::build(nav)))
        .unwrap_or_default();
    if let Some(grid) = grid {
        let mut blips = Vec::new();
        let mut picks = Vec::new();
        for (key, device) in &comp.atmos_devices {
            let sensor = device.nav_map_blip == SENSOR_BLIP;
            if (sensor && !view.show_sensors) || (!sensor && !view.show_pipes) {
                continue;
            }
            let net = NetEntity(*key as u32);
            if let Some(blip) = device_blip(world, net, device, &view) {
                // Выбрать щелчком можно только датчик (`SetTrackedEntityFromNavMap`).
                if sensor {
                    let net_id = device.net_id;
                    picks.push(NavMapPick {
                        local: blip.local,
                        action: change(move |v| v.focus = Some((net, net_id))),
                    });
                }
                blips.push(blip);
            }
        }
        if let (Some(at), Some(grid_at), Some(proto)) = (
            astrocore_map::TransformWorldExt::world_transform(world, console),
            astrocore_map::TransformWorldExt::world_transform(world, grid),
            blip_prototype(world, CONSOLE_BLIP),
        ) && let Some(texture) = proto.textures.first()
        {
            blips.push(NavMapBlip::new(
                grid_at.to_local(at.position),
                texture,
                proto.color,
                proto.blinks,
            ));
        }
        let overlay_lines = if view.show_pipes {
            decoded_pipe_lines(comp, view.focus.map(|(_, net)| net))
        } else {
            Vec::new()
        };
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
                    wall_color: comp.nav_map_wall_color.to_bytes(),
                    tile_color: comp.nav_map_tile_color.to_bytes(),
                    regions: Vec::new(),
                    overlay_lines,
                },
                picks,
            },
        );
    }
    let toggles = row(commands, content);
    spawn_label(
        commands,
        toggles,
        style,
        &loc(world, "atmos-monitoring-window-toggle-overlays", &[]),
    );
    for (key, pressed, sensors) in [
        (
            "atmos-monitoring-window-show-pipe-network",
            view.show_pipes,
            false,
        ),
        (
            "atmos-monitoring-window-show-gas-pipe-sensors",
            view.show_sensors,
            true,
        ),
    ] {
        let mark = if pressed { "[x]" } else { "[ ]" };
        spawn_button(
            commands,
            toggles,
            style,
            &format!("{mark} {}", loc(world, key, &[])),
            change(move |v| {
                if sensors {
                    v.show_sensors = !v.show_sensors;
                } else {
                    v.show_pipes = !v.show_pipes;
                }
            }),
        );
    }
    spawn_label(
        commands,
        content,
        style,
        &loc(world, "atmos-monitoring-window-tab-networks", &[]),
    );
    for entry in &state.atmos_networks {
        let line = row(commands, content);
        let [r, g, b, _] = entry.color;
        commands.spawn((
            ChildOf(line),
            Node {
                width: Val::Px(6.0),
                height: Val::Px(18.0),
                ..default()
            },
            BackgroundColor(Color::srgb_u8(r, g, b)),
        ));
        let net = entry.net_entity;
        let net_id = entry.net_id;
        let target = Vec2::new(entry.position.0, entry.position.1) - center;
        let pick = change_view(console, move |v| v.offset = target);
        let focused = view.focus.is_some_and(|(f, _)| f == net);
        let button = spawn_button(
            commands,
            line,
            style,
            &entry_label(world, entry),
            UiAction::new(move |world| {
                let mut monitoring =
                    world.get_resource_or_insert_with(AtmosMonitoringView::default);
                if monitoring.focus.is_some_and(|(f, _)| f == net) {
                    monitoring.focus = None;
                    if let Some(mut open) = world.get_resource_mut::<OpenUis>() {
                        open.revision += 1;
                    }
                } else {
                    monitoring.focus = Some((net, net_id));
                    (pick.0)(world);
                }
            }),
        );
        if focused {
            commands.entity(button).insert(BackgroundColor(SELECTED));
            entry_details(commands, content, world, style, entry);
        }
    }
    spawn_label(
        commands,
        content,
        style,
        &loc(world, "atmos-monitoring-window-flavor-left", &[]),
    );
}

/// Окно консоли мониторинга атмосферы.
pub struct AtmosMonitoringUiPlugin;

impl Plugin for AtmosMonitoringUiPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .resource_mut::<WindowKinds>()
            .register(ATMOS_MONITORING_UI_KIND, window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::atmos_monitoring::{AtmosMonitoringConsoleSubnet, AtmosPipeChunk};

    #[test]
    fn straight_pipes_merge_into_one_line_and_dim_out_of_focus() {
        let mut console = AtmosMonitoringConsole::default();
        let subnet = AtmosMonitoringConsoleSubnet {
            net_id: 1,
            pipe_layer: 0,
            color: [255, 255, 255, 255],
        };
        // Клетки (0, 0) и (1, 0): восток и запад.
        let data = 12u64 | (12u64 << (PIPE_CHUNK_SIZE * 4));
        console.atmos_pipe_chunks.insert(
            (0, 0),
            AtmosPipeChunk {
                origin: (0, 0),
                atmos_pipe_data: [(subnet, data)].into_iter().collect(),
                last_update: Default::default(),
            },
        );
        let lines = decoded_pipe_lines(&console, None);
        assert_eq!(lines.len(), 1);
        let (a, b, color, _) = lines[0];
        assert_eq!((a.x.min(b.x), a.x.max(b.x)), (0.0, 2.0));
        assert_eq!(a.y, -0.5);
        assert_eq!(color, linear_to_srgb(LIGHT_GRAY));
        let dimmed = decoded_pipe_lines(&console, Some(2));
        assert_eq!(
            dimmed[0].2,
            linear_to_srgb(multiply_color(LIGHT_GRAY, DIM_GRAY))
        );
    }
}
