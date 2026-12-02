//! Окна камер наблюдения на клиенте. Монитор: вкладки «список» (подсети на выбор,
//! «обновить подсети», камеры «имя: адрес» по алфавиту, «обновить камеры») и «карта»
//! (метки камер грида монитора: выбранная, включённая, выключенная, без адреса — со своим
//! цветом; только видимые и только известных подсетей), «отключиться»; справа — состояние
//! и вид из выбранной камеры: после выбора 10 секунд «подключение», потом картинка.
//! Без выбранной подсети монитор сам просит первую. Настройка камеры и роутера: имя (у
//! роутера нет) и сеть из списка с кнопками «задать». Образец —
//! `SurveillanceCameraMonitorBoundUserInterface`, `SurveillanceCameraMonitorWindow`,
//! `SurveillanceCameraNavMapControl`, `SurveillanceCameraMonitorSystem` клиента,
//! `SurveillanceCameraSetupBoundUi`, `SurveillanceCameraSetupWindow` SS14 @ 2f4a2aad.
//!
//! Как в SS14: сети в окне настройки сортируются по прототипу, а номер в сообщении — место
//! в исходном списке; сеть без названия в прототипе не показывается.
//! Отличия: вид камеры — без помех (`CameraStatic`) на время подключения, чёрный фон;
//! метки карты — цветные точки вместо треугольника, круга и квадрата. Щелчок по метке
//! включённой камеры с адресом переключает на неё (и на её подсеть).

use std::collections::{HashMap, HashSet};

use astrocore_client::{
    Game, UiAction, UiStyle, WindowKinds, spawn_button, spawn_entity_viewport, spawn_label,
};
use astrocore_loc::LocArg;
use astrocore_net::{NetEntities, NetEntity};
use astrocore_ui::{OpenUi, OpenUis, UiWorldExt};
use bevy::prelude::*;
use bevy_ecs::entity::Entity as GameEntity;
use bevy_ecs::world::World as GameWorld;

use crate::device_network::address_string;
use crate::examine::loc;
use crate::nav_map::render::NavMapBlip;
use crate::station_map_ui::{
    NavMapCanvasContents, NavMapPick, row, spawn_map_canvas_with, spawn_view_controls,
};
use crate::surveillance_camera::router::frequency_name;
use crate::surveillance_camera::{
    CameraMapUpdates, CameraMarker, MONITOR_UI_KEY, MONITOR_UI_KIND, SETUP_ROUTER_UI_KEY,
    SETUP_UI_KIND, SurveillanceCameraMonitorMessage, SurveillanceCameraMonitorUiState,
    SurveillanceCameraSetupMessage, SurveillanceCameraSetupUiState,
};

/// Сколько секунд идёт подключение к камере (`ActiveSurveillanceCameraMonitorVisuals.TimeLeft`).
pub const SWITCH_TIME: f32 = 10.0;
/// Размер вида камеры (`ViewportSize`).
const VIEW_SIZE: u32 = 500;
const SELECTED: Color = Color::srgb(0.25, 0.45, 0.7);
const NAME_FIELD: &str = "SurveillanceCameraSetupName";

/// Цвета меток (`CameraActiveColor`, `CameraSelectedColor`, `CameraInactiveColor`,
/// `CameraInvalidColor`).
const ACTIVE: [u8; 4] = [0xFF, 0x00, 0xFF, 0xFF];
const SELECTED_MARKER: [u8; 4] = [0xFB, 0xFF, 0x19, 0xFF];
const INACTIVE: [u8; 4] = [0xA0, 0x9F, 0x9F, 0xFF];
const INVALID: [u8; 4] = [0xFA, 0x1F, 0x1F, 0xFF];

/// Вид из камеры в окне монитора. Ресурс мира клиента.
#[derive(Debug, Clone)]
pub struct MonitorScreen {
    pub camera: GameEntity,
    pub image: Handle<Image>,
    /// Секунд до конца подключения.
    pub time_left: f32,
}

/// Виды из камер открытых мониторов. Ресурс мира клиента.
#[derive(bevy_ecs::resource::Resource, Debug, Default)]
pub struct MonitorScreens(pub HashMap<GameEntity, MonitorScreen>);

/// Мониторы, у которых открыта вкладка карты. Ресурс мира клиента.
#[derive(bevy_ecs::resource::Resource, Debug, Default)]
pub struct MonitorMapTabs(pub HashSet<GameEntity>);

/// Выбранная сеть и последнее показанное имя в окнах настройки. Ресурс мира клиента.
#[derive(bevy_ecs::resource::Resource, Debug, Default)]
pub struct SetupChoices {
    pub network: HashMap<GameEntity, i32>,
    pub shown_name: HashMap<GameEntity, String>,
}

/// Камеры вида монитора в мире отрисовки.
#[derive(Resource, Default)]
struct MonitorViewports(HashMap<GameEntity, Entity>);

fn redraw(world: &mut GameWorld) {
    if let Some(mut open) = world.get_resource_mut::<OpenUis>() {
        open.revision += 1;
    }
}

fn send_monitor(monitor: GameEntity, message: SurveillanceCameraMonitorMessage) -> UiAction {
    UiAction::new(move |world| world.send_ui_message(monitor, MONITOR_UI_KEY, &message))
}

/// Строки списка камер (`PopulateCameraList`): «имя: адрес» по алфавиту.
pub fn camera_rows(state: &SurveillanceCameraMonitorUiState) -> Vec<(String, i32)> {
    let mut rows: Vec<(String, i32)> = state
        .cameras
        .iter()
        .map(|(address, name)| (format!("{name}: {}", address_string(*address)), *address))
        .collect();
    rows.sort();
    rows
}

/// Метки карты (`UpdateCameraMarkers`): видимые камеры известных подсетей и их цвета.
pub fn marker_blips(
    markers: &[(NetEntity, CameraMarker)],
    state: &SurveillanceCameraMonitorUiState,
) -> Vec<NavMapBlip> {
    markers
        .iter()
        .filter(|(_, m)| m.visible && state.subnets.contains(&m.subnet))
        .map(|(_, m)| {
            use crate::nav_map::render::{BEVELED_CIRCLE, BEVELED_SQUARE, BEVELED_TRIANGLE};
            // Выбранная — та же картинка, что у включённой (`_selectedTexture = _activeTexture`).
            let (color, texture) = if m.address == 0 {
                (INVALID, BEVELED_SQUARE)
            } else if m.address == state.active_address {
                (SELECTED_MARKER, BEVELED_TRIANGLE)
            } else if m.active {
                (ACTIVE, BEVELED_TRIANGLE)
            } else {
                (INACTIVE, BEVELED_CIRCLE)
            };
            NavMapBlip::new(
                astrocore_math::Vec2::new(m.position.0, m.position.1),
                texture,
                color,
                false,
            )
        })
        .collect()
}

fn subnet_name(world: &GameWorld, subnet: &str) -> String {
    frequency_name(world, subnet).unwrap_or_else(|| subnet.to_owned())
}

fn tab_button(
    commands: &mut Commands,
    parent: Entity,
    style: &UiStyle,
    text: &str,
    selected: bool,
    action: UiAction,
) {
    let button = spawn_button(commands, parent, style, text, action);
    if selected {
        commands.entity(button).insert(BackgroundColor(SELECTED));
    }
}

fn list_tab(
    commands: &mut Commands,
    panel: Entity,
    world: &GameWorld,
    style: &UiStyle,
    monitor: GameEntity,
    state: &SurveillanceCameraMonitorUiState,
) {
    let subnets = row(commands, panel);
    if state.subnets.is_empty() {
        spawn_label(
            commands,
            subnets,
            style,
            &loc(world, "surveillance-camera-monitor-ui-no-subnets", &[]),
        );
    }
    for subnet in &state.subnets {
        tab_button(
            commands,
            subnets,
            style,
            &subnet_name(world, subnet),
            state.active_subnet.as_ref() == Some(subnet),
            send_monitor(
                monitor,
                SurveillanceCameraMonitorMessage::SubnetRequest(subnet.clone()),
            ),
        );
    }
    spawn_button(
        commands,
        panel,
        style,
        &loc(world, "surveillance-camera-monitor-ui-refresh-subnets", &[]),
        send_monitor(monitor, SurveillanceCameraMonitorMessage::RefreshSubnets),
    );
    if state.active_subnet.is_some() {
        for (text, address) in camera_rows(state) {
            spawn_button(
                commands,
                panel,
                style,
                &text,
                send_monitor(
                    monitor,
                    SurveillanceCameraMonitorMessage::Switch {
                        address,
                        camera_subnet: None,
                    },
                ),
            );
        }
    }
    spawn_button(
        commands,
        panel,
        style,
        &loc(world, "surveillance-camera-monitor-ui-refresh-cameras", &[]),
        send_monitor(monitor, SurveillanceCameraMonitorMessage::RefreshCameras),
    );
}

fn legend(commands: &mut Commands, panel: Entity, world: &GameWorld, style: &UiStyle) {
    let line = row(commands, panel);
    for (color, key) in [
        (ACTIVE, "surveillance-camera-monitor-ui-legend-active"),
        (
            SELECTED_MARKER,
            "surveillance-camera-monitor-ui-legend-selected",
        ),
        (INACTIVE, "surveillance-camera-monitor-ui-legend-inactive"),
        (INVALID, "surveillance-camera-monitor-ui-legend-invalid"),
    ] {
        let mark = commands.spawn((ChildOf(line), style.text("●", 14.0))).id();
        commands
            .entity(mark)
            .insert(TextColor(Color::srgb_u8(color[0], color[1], color[2])));
        spawn_label(commands, line, style, &loc(world, key, &[]));
    }
}

fn map_tab(
    commands: &mut Commands,
    panel: Entity,
    world: &GameWorld,
    style: &UiStyle,
    monitor: GameEntity,
    state: &SurveillanceCameraMonitorUiState,
) {
    let update = world.get::<NetEntity>(monitor).and_then(|net| {
        world
            .get_resource::<CameraMapUpdates>()?
            .0
            .get(net)
            .cloned()
    });
    let grid = update
        .as_ref()
        .and_then(|u| u.map)
        .and_then(|net| world.get_resource::<NetEntities>()?.entity(net));
    if let (Some(grid), Some(update)) = (grid, update) {
        spawn_view_controls(commands, panel, world, style, monitor);
        let blips = marker_blips(&update.markers, state);
        // Щелчок по метке включённой камеры с адресом переключает на неё
        // (`OnCameraMapSelected`).
        let picks = update
            .markers
            .iter()
            .filter(|(_, m)| m.visible && state.subnets.contains(&m.subnet))
            .map(|(_, m)| {
                let (active, address, subnet) = (m.active, m.address, m.subnet.clone());
                NavMapPick {
                    local: astrocore_math::Vec2::new(m.position.0, m.position.1),
                    action: UiAction::new(move |world| {
                        if !active || address == 0 {
                            return;
                        }
                        world.send_ui_message(
                            monitor,
                            MONITOR_UI_KEY,
                            &SurveillanceCameraMonitorMessage::Switch {
                                address,
                                camera_subnet: Some(subnet.clone()),
                            },
                        );
                    }),
                }
            })
            .collect();
        spawn_map_canvas_with(
            commands,
            panel,
            monitor,
            grid,
            NavMapCanvasContents {
                blips,
                picks,
                ..Default::default()
            },
        );
    }
    legend(commands, panel, world, style);
    spawn_button(
        commands,
        panel,
        style,
        &loc(world, "surveillance-camera-monitor-ui-refresh-subnets", &[]),
        send_monitor(monitor, SurveillanceCameraMonitorMessage::RefreshSubnets),
    );
}

fn status_text(world: &GameWorld, key: &str, address: i32) -> String {
    loc(
        world,
        "surveillance-camera-monitor-ui-status",
        &[
            ("status", LocArg::from(loc(world, key, &[]))),
            ("address", LocArg::from(address_string(address))),
        ],
    )
}

fn monitor_window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let monitor = ui.entity;
    let state = ui
        .state::<SurveillanceCameraMonitorUiState>()
        .unwrap_or_default();
    // Без выбранной подсети — открыть первую (`UpdateState`).
    if state.active_subnet.is_none()
        && let Some(first) = state.subnets.iter().next().cloned()
    {
        commands.queue(move |bevy: &mut World| {
            if let Some(mut game) = bevy.get_resource_mut::<Game>() {
                game.0.send_ui_message(
                    monitor,
                    MONITOR_UI_KEY,
                    &SurveillanceCameraMonitorMessage::SubnetRequest(first),
                );
            }
        });
    }
    let columns = commands
        .spawn((
            ChildOf(content),
            Node {
                column_gap: Val::Px(10.0),
                ..default()
            },
        ))
        .id();
    let panel = commands
        .spawn((
            ChildOf(columns),
            Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(4.0),
                min_width: Val::Px(350.0),
                ..default()
            },
        ))
        .id();
    let map_open = world
        .get_resource::<MonitorMapTabs>()
        .is_some_and(|t| t.0.contains(&monitor));
    let tabs = row(commands, panel);
    for (key, map) in [
        ("surveillance-camera-monitor-ui-tab-list", false),
        ("surveillance-camera-monitor-ui-tab-map", true),
    ] {
        tab_button(
            commands,
            tabs,
            style,
            &loc(world, key, &[]),
            map_open == map,
            UiAction::new(move |world| {
                let mut tabs = world.get_resource_or_insert_with(MonitorMapTabs::default);
                if map {
                    tabs.0.insert(monitor);
                } else {
                    tabs.0.remove(&monitor);
                }
                redraw(world);
            }),
        );
    }
    if map_open {
        map_tab(commands, panel, world, style, monitor, &state);
    } else {
        list_tab(commands, panel, world, style, monitor, &state);
    }
    if state.active_camera.is_some() {
        spawn_button(
            commands,
            panel,
            style,
            &loc(world, "surveillance-camera-monitor-ui-disconnect", &[]),
            send_monitor(monitor, SurveillanceCameraMonitorMessage::Disconnect),
        );
    }
    let view = commands
        .spawn((
            ChildOf(columns),
            Node {
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ))
        .id();
    let screen = world
        .get_resource::<MonitorScreens>()
        .and_then(|s| s.0.get(&monitor).cloned());
    let status = match (&state.active_camera, &screen) {
        (None, _) | (_, None) => loc(
            world,
            "surveillance-camera-monitor-ui-status-disconnected",
            &[],
        ),
        (Some(_), Some(screen)) if screen.time_left > 0.0 => status_text(
            world,
            "surveillance-camera-monitor-ui-status-connecting",
            state.active_address,
        ),
        (Some(_), Some(_)) => status_text(
            world,
            "surveillance-camera-monitor-ui-status-connected",
            state.active_address,
        ),
    };
    spawn_label(commands, view, style, &status);
    let size = Val::Px(VIEW_SIZE as f32);
    let node = Node {
        width: size,
        height: size,
        margin: UiRect::all(Val::Px(5.0)),
        ..default()
    };
    match screen {
        Some(screen) if state.active_camera.is_some() && screen.time_left <= 0.0 => {
            commands.spawn((ChildOf(view), node, ImageNode::new(screen.image)));
        }
        _ => {
            commands.spawn((ChildOf(view), node, BackgroundColor(Color::BLACK)));
        }
    }
}

/// Сети окна настройки (`LoadAvailableNetworks`): (номер в списке, название, частота),
/// по прототипу.
pub fn setup_networks(world: &GameWorld, networks: &[String]) -> Vec<(i32, String, Option<u32>)> {
    let mut indexed: Vec<(i32, &String)> = networks
        .iter()
        .enumerate()
        .map(|(i, n)| (i as i32, n))
        .collect();
    indexed.sort_by(|a, b| a.1.cmp(b.1));
    indexed
        .into_iter()
        .filter_map(|(i, id)| {
            let name = frequency_name(world, id)?;
            Some((i, name, crate::device_network::frequency_of(world, id)))
        })
        .collect()
}

fn send_setup(
    entity: GameEntity,
    key: String,
    message: SurveillanceCameraSetupMessage,
) -> UiAction {
    UiAction::new(move |world| world.send_ui_message(entity, &key, &message))
}

fn setup_window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let entity = ui.entity;
    let Some(state) = ui.state::<SurveillanceCameraSetupUiState>() else {
        return;
    };
    // Имя (у роутера нет): поле заполняется именем из состояния (`UpdateState`).
    if ui.key != SETUP_ROUTER_UI_KEY {
        let shown = world
            .get_resource::<SetupChoices>()
            .and_then(|c| c.shown_name.get(&entity).cloned());
        if shown.as_deref() != Some(state.name.as_str()) {
            let name = state.name.clone();
            commands.queue(move |bevy: &mut World| {
                if let Some(mut game) = bevy.get_resource_mut::<Game>() {
                    crate::text_field_ui::set_text(&mut game.0, NAME_FIELD, &name);
                    game.0
                        .get_resource_or_insert_with(SetupChoices::default)
                        .shown_name
                        .insert(entity, name);
                }
            });
        }
        let line = row(commands, content);
        if state.name_disabled {
            spawn_label(commands, line, style, &state.name);
        } else {
            crate::text_field_ui::spawn_text_field_in(
                commands,
                line,
                world,
                style,
                NAME_FIELD,
                SETUP_UI_KIND,
                "",
            );
            let key = ui.key.clone();
            spawn_button(
                commands,
                line,
                style,
                &loc(world, "surveillance-camera-setup-ui-set", &[]),
                UiAction::new(move |world| {
                    let name = crate::text_field_ui::field(world, NAME_FIELD).text;
                    world.send_ui_message(
                        entity,
                        &key,
                        &SurveillanceCameraSetupMessage::SetName(name),
                    );
                }),
            );
        }
    }
    let networks = setup_networks(world, &state.networks);
    if networks.is_empty() {
        return;
    }
    let chosen = world
        .get_resource::<SetupChoices>()
        .and_then(|c| c.network.get(&entity).copied())
        .or_else(|| {
            networks
                .iter()
                .find(|(_, _, f)| *f == Some(state.network))
                .map(|(i, _, _)| *i)
        })
        .unwrap_or(networks[0].0);
    let line = row(commands, content);
    for (index, name, _) in &networks {
        let index = *index;
        if state.network_disabled {
            if index == chosen {
                spawn_label(commands, line, style, name);
            }
            continue;
        }
        tab_button(
            commands,
            line,
            style,
            name,
            index == chosen,
            UiAction::new(move |world| {
                world
                    .get_resource_or_insert_with(SetupChoices::default)
                    .network
                    .insert(entity, index);
                redraw(world);
            }),
        );
    }
    if !state.network_disabled {
        spawn_button(
            commands,
            content,
            style,
            &loc(world, "surveillance-camera-setup-ui-set", &[]),
            send_setup(
                entity,
                ui.key.clone(),
                SurveillanceCameraSetupMessage::SetNetwork(chosen),
            ),
        );
    }
}

/// Виды из камер открытых мониторов: новая камера — новый вид и 10 секунд подключения.
fn sync_screens(
    mut commands: Commands,
    mut game: ResMut<Game>,
    mut images: ResMut<Assets<Image>>,
    mut viewports: ResMut<MonitorViewports>,
    time: Res<Time>,
) {
    let world = &mut game.0;
    let wanted: HashMap<GameEntity, Option<GameEntity>> = world
        .get_resource::<OpenUis>()
        .map(|open| {
            open.list
                .iter()
                .filter(|ui| ui.kind == MONITOR_UI_KIND)
                .map(|ui| {
                    let camera = ui
                        .state::<SurveillanceCameraMonitorUiState>()
                        .and_then(|s| s.active_camera)
                        .and_then(|net| world.get_resource::<NetEntities>()?.entity(net));
                    (ui.entity, camera)
                })
                .collect()
        })
        .unwrap_or_default();
    let mut screens =
        std::mem::take(&mut world.get_resource_or_insert_with(MonitorScreens::default).0);
    let mut changed = false;
    screens.retain(|monitor, screen| {
        let keep = wanted.get(monitor).copied().flatten() == Some(screen.camera);
        if !keep {
            if let Some(viewport) = viewports.0.remove(monitor) {
                commands.entity(viewport).despawn();
            }
            changed = true;
        }
        keep
    });
    for (monitor, camera) in &wanted {
        let Some(camera) = camera else {
            continue;
        };
        if screens.contains_key(monitor) {
            continue;
        }
        let (viewport, image) =
            spawn_entity_viewport(&mut commands, &mut images, *camera, UVec2::splat(VIEW_SIZE));
        viewports.0.insert(*monitor, viewport);
        screens.insert(
            *monitor,
            MonitorScreen {
                camera: *camera,
                image,
                time_left: SWITCH_TIME,
            },
        );
        changed = true;
    }
    for screen in screens.values_mut() {
        if screen.time_left > 0.0 {
            screen.time_left -= time.delta_secs();
            if screen.time_left <= 0.0 {
                changed = true;
            }
        }
    }
    world.resource_mut::<MonitorScreens>().0 = screens;
    if changed {
        redraw(world);
    }
}

/// Окна мониторов и настройки камер.
pub struct SurveillanceCameraUiPlugin;

impl Plugin for SurveillanceCameraUiPlugin {
    fn build(&self, app: &mut App) {
        let mut kinds = app.world_mut().resource_mut::<WindowKinds>();
        kinds.register(MONITOR_UI_KIND, monitor_window);
        kinds.register(SETUP_UI_KIND, setup_window);
        app.init_resource::<MonitorViewports>();
        app.add_systems(Update, sync_screens);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marker(
        address: i32,
        active: bool,
        visible: bool,
        subnet: &str,
    ) -> (NetEntity, CameraMarker) {
        (
            NetEntity(address as u32),
            CameraMarker {
                position: (1.0, 2.0),
                active,
                address,
                subnet: subnet.into(),
                visible,
            },
        )
    }

    #[test]
    fn cameras_are_listed_by_name_then_address() {
        let state = SurveillanceCameraMonitorUiState {
            cameras: [(2, "Бар".to_owned()), (1, "Арсенал".to_owned())]
                .into_iter()
                .collect(),
            ..Default::default()
        };
        assert_eq!(
            camera_rows(&state),
            vec![
                ("Арсенал: 0000-0001".to_owned(), 1),
                ("Бар: 0000-0002".to_owned(), 2)
            ]
        );
    }

    #[test]
    fn map_markers_show_known_visible_cameras_by_state() {
        let state = SurveillanceCameraMonitorUiState {
            subnets: ["Sec".to_owned()].into_iter().collect(),
            active_address: 2,
            ..Default::default()
        };
        let markers = [
            marker(0, true, true, "Sec"),
            marker(2, true, true, "Sec"),
            marker(3, true, true, "Sec"),
            marker(4, false, true, "Sec"),
            marker(5, true, false, "Sec"),
            marker(6, true, true, "Eng"),
        ];
        let colors: Vec<[u8; 4]> = marker_blips(&markers, &state)
            .into_iter()
            .map(|b| b.color)
            .collect();
        assert_eq!(colors, vec![INVALID, SELECTED_MARKER, ACTIVE, INACTIVE]);
    }
}
