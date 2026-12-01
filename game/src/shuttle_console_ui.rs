//! Консоль шаттла на клиенте: пока игрок пилот, действует контекст ввода `shuttle` (клавиши
//! движения управляют шаттлом), иначе — `human`; окно консоли и радара — дальность и гриды в
//! её пределах с расстоянием на момент открытия; у консоли ещё стадия прыжка и, пока прыжок
//! доступен, кнопки прыжка к маякам. Образец — `ShuttleConsoleSystem` клиента,
//! `ShuttleConsoleBoundUserInterface`, `RadarConsoleBoundUserInterface`, `MapScreen`
//! (`UpdateState`, `IsFTLBlocked`), `DockingScreen` SS14 @ 2f4a2aad.
//!
//! Шлюзы своего грида — кнопками «View» (картинка 8 м вокруг шлюза, `shuttles/dock_view.rs`),
//! «Undock» у состыкованных и «Dock» к чужим шлюзам, к которым можно пристыковаться
//! (`DockingScreen`).
//! Гриды, скрытые IFF совсем, в списке не видны, без метки — без имени (`GetIFFLabel`).
//! Радар — картинка (`shuttles/radar.rs`), перерисовывается пять раз в секунду, метки
//! гридов поверх; под ним — список гридов текстом.
//! Экран карты с прыжком щелчком — `shuttle_map_ui.rs`; маяки ещё и кнопками быстрого
//! прыжка с поворотом 0.
//! Радар, список гридов, шлюзы и карта — вокруг консоли из состояния окна: у консоли дрона
//! это консоль управляемого шаттла.
//! Отличие: лёгкие гриды не отбрасываются (масса гридов считается на сервере); кнопки
//! стыковки — под картинкой, а не у шлюзов на ней (`ShuttleDockControl`).

use astrocore_client::{Bindings, Game, UiAction, UiStyle, WindowKinds, spawn_button, spawn_label};
use astrocore_map::{MapGrid, Transform, TransformWorldExt};
use astrocore_net::ClientNet;
use astrocore_ui::{OpenUi, UiWorldExt};
use bevy::prelude::*;
use bevy_ecs::entity::Entity as GameEntity;
use bevy_ecs::world::World as GameWorld;

use crate::docking::can_dock_at;
use crate::examine::loc;
use crate::shuttles::FtlState;
use crate::shuttles::Pilot;
use crate::shuttles::console::{
    NavUiState, RADAR_CONSOLE_UI_KIND, SHUTTLE_CONSOLE_UI_KEY, SHUTTLE_CONSOLE_UI_KIND,
    ShuttleConsoleUiState,
};
use crate::shuttles::console_dock::{DockRequest, DockingPortState, DockingUiState, UndockRequest};
use crate::shuttles::console_ftl::ShuttleConsoleFtlBeacon;
use crate::shuttles::dock_view::render_dock_view;
use crate::shuttles::iff::{Iff, flags as iff_flags, get_iff_label};
use crate::shuttles::radar::render_radar;
use astrocore_math::{Angle, Vec2};
use astrocore_net::{NetEntities, NetEntity};

/// Контекст ввода по пилоту (`OnHandleState`, `HandlePilotShutdown`).
fn switch_context(game: Res<Game>, mut bindings: ResMut<Bindings>) {
    let world = &game.0;
    let piloting = world
        .resource::<ClientNet>()
        .attached
        .is_some_and(|entity| world.get::<Pilot>(entity).is_some());
    let active = bindings.contexts.active().to_owned();
    if piloting && active != "shuttle" {
        bindings.contexts.set_active("shuttle");
    } else if !piloting && active == "shuttle" {
        bindings.contexts.set_active("human");
    }
}

/// Гриды в пределах дальности от консоли: имя и расстояние, ближние первыми.
pub fn grids_in_range(world: &GameWorld, console: GameEntity, range: f32) -> Vec<(String, f32)> {
    let Some(origin) = world.world_transform(console) else {
        return Vec::new();
    };
    let own = world.get::<Transform>(console).and_then(Transform::grid);
    let mut grids: Vec<(String, f32)> = world
        .try_query::<(GameEntity, &MapGrid)>()
        .map(|mut q| q.iter(world).map(|(e, _)| e).collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .filter(|grid| Some(*grid) != own)
        // Скрытые совсем не видны, без метки — без имени (`CanDraw`, `GetIFFLabel`).
        .filter(|grid| {
            world
                .get::<Iff>(*grid)
                .is_none_or(|iff| iff.flags & iff_flags::HIDE == 0)
        })
        .filter_map(|grid| {
            let at = world.world_transform(grid)?;
            let distance = at.position.distance(origin.position);
            let label = get_iff_label(world, grid, false).unwrap_or_default();
            (distance <= range).then_some((label, distance))
        })
        .collect();
    grids.sort_by(|a, b| a.1.total_cmp(&b.1));
    grids
}

fn radar_window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let state = ui.state::<NavUiState>().unwrap_or_default();
    let console = shown_console(world, ui, &state);
    radar_canvas(commands, content, console, &state);
    nav_lines(commands, content, console, world, style, &state);
}

/// Сторона картинки радара, пикселей.
const RADAR_SIZE: u32 = 320;

/// Место радара в окне (`ShuttleNavControl`): консоль, дальность (`WorldRange` 256 в
/// пределах дальности консоли), вращение.
#[derive(Component)]
struct RadarCanvas {
    console: GameEntity,
    range: f32,
    rotate: bool,
}

/// Метка поверх рисованной картинки (радар, карта станции).
#[derive(Component)]
pub(crate) struct RadarLabelNode;

/// Консоль, вокруг которой окно (`NavInterfaceState.Coordinates`): из состояния, иначе открытая.
fn shown_console(world: &GameWorld, ui: &OpenUi, state: &NavUiState) -> GameEntity {
    state
        .console
        .and_then(|net| world.get_resource::<NetEntities>()?.entity(net))
        .unwrap_or(ui.entity)
}

fn radar_canvas(commands: &mut Commands, content: Entity, console: GameEntity, state: &NavUiState) {
    let range = state.max_range.min(256.0);
    commands.spawn((
        ChildOf(content),
        Node {
            width: Val::Px(RADAR_SIZE as f32),
            height: Val::Px(RADAR_SIZE as f32),
            margin: UiRect::top(Val::Px(6.0)),
            ..default()
        },
        BackgroundColor(Color::BLACK),
        RadarCanvas {
            console,
            range,
            rotate: state.rotate_with_entity,
        },
    ));
}

/// Перерисовать радары открытых окон пять раз в секунду.
#[allow(clippy::too_many_arguments)]
fn draw_radars(
    mut commands: Commands,
    mut game: ResMut<Game>,
    mut images: ResMut<Assets<Image>>,
    canvases: Query<(Entity, &RadarCanvas, Option<&ImageNode>, Option<&Children>)>,
    labels: Query<(), With<RadarLabelNode>>,
    style: Res<UiStyle>,
    time: Res<Time>,
    mut since: Local<f32>,
) {
    *since += time.delta_secs();
    if *since < 0.2 {
        return;
    }
    *since = 0.0;
    for (entity, canvas, image, children) in &canvases {
        let frame = render_radar(
            &mut game.0,
            canvas.console,
            canvas.range,
            canvas.rotate,
            RADAR_SIZE,
        );
        show_frame(
            &mut commands,
            &mut images,
            &style,
            (entity, image, children),
            &labels,
            frame,
        );
    }
}

/// Показать кадр в узле окна: картинка (тот же образ, если он уже есть) и метки поверх.
pub(crate) fn show_frame(
    commands: &mut Commands,
    images: &mut Assets<Image>,
    style: &UiStyle,
    (entity, image, children): (Entity, Option<&ImageNode>, Option<&Children>),
    labels: &Query<(), With<RadarLabelNode>>,
    frame: crate::shuttles::radar::RadarFrame,
) {
    use bevy::asset::RenderAssetUsages;
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
    let picture = Image::new(
        Extent3d {
            width: frame.size,
            height: frame.size,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        frame.pixels,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    let existing = image.map(|node| node.image.clone());
    match existing {
        Some(handle) if images.contains(&handle) => {
            let _ = images.insert(&handle, picture);
        }
        _ => {
            let handle = images.add(picture);
            commands.entity(entity).insert(ImageNode::new(handle));
        }
    }
    for child in children.into_iter().flatten() {
        if labels.get(*child).is_ok() {
            commands.entity(*child).despawn();
        }
    }
    for label in frame.labels {
        let [r, g, b, a] = label.color;
        commands.spawn((
            ChildOf(entity),
            RadarLabelNode,
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(label.x),
                top: Val::Px(label.y),
                ..default()
            },
            style.text(label.text, 11.0),
            TextColor(Color::srgba_u8(r, g, b, a)),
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
    let state = ui.state::<ShuttleConsoleUiState>().unwrap_or_default();
    let console = shown_console(world, ui, &state.nav);
    radar_canvas(commands, content, console, &state.nav);
    nav_lines(commands, content, console, world, style, &state.nav);
    dock_lines(commands, content, ui, console, world, style, &state.dock);
    let map = &state.map;
    let label = loc(world, "shuttle-console-ftl-label", &[]);
    let ftl_state = loc(
        world,
        &format!("shuttle-console-ftl-state-{:?}", map.ftl_state),
        &[],
    );
    spawn_label(commands, content, style, &format!("{label}: {ftl_state}"));
    crate::shuttle_map_ui::map_screen(commands, content, ui, console, world, style, map);
    // Прыгать можно только из доступного состояния (`IsFTLBlocked`).
    if map.ftl_state != FtlState::Available {
        return;
    }
    let uid = ui.entity;
    let button = loc(world, "shuttle-console-ftl-button", &[]);
    for beacon in &map.destinations {
        let Some(target) = beacon.entity else {
            continue;
        };
        let message = ShuttleConsoleFtlBeacon {
            beacon: target,
            angle: 0.0,
        };
        spawn_button(
            commands,
            content,
            style,
            &format!("{button}: {}", beacon.name),
            UiAction::new(move |world| {
                world.send_ui_message(uid, SHUTTLE_CONSOLE_UI_KEY, &message);
            }),
        );
    }
}

/// Место и поворот шлюза на карте по его записи (`DockingPortState`).
fn port_placement(
    world: &GameWorld,
    grid: NetEntity,
    port: &DockingPortState,
) -> Option<(GameEntity, Vec2, Angle)> {
    let grid = world.get_resource::<NetEntities>()?.entity(grid)?;
    let map = world.get::<Transform>(grid)?.map()?;
    let at = world.world_transform(grid)?;
    Some((
        map,
        at.to_world(port.position),
        Angle(at.rotation.0 + port.angle),
    ))
}

/// Экран стыковки (`DockingScreen`): шлюзы своего грида, расстыковка, стыковка с чужими
/// шлюзами, к которым можно пристыковаться (`CanDock`).
fn dock_lines(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    console: GameEntity,
    world: &GameWorld,
    style: &UiStyle,
    state: &DockingUiState,
) {
    let uid = ui.entity;
    let Some(own_grid) = world
        .get::<Transform>(console)
        .and_then(Transform::grid)
        .and_then(|grid| world.get::<NetEntity>(grid).copied())
    else {
        return;
    };
    let Some(own) = state.docks.get(&own_grid) else {
        return;
    };
    let label = loc(world, "shuttle-console-docks-label", &[]);
    spawn_label(commands, content, style, &label);
    let dock_text = loc(world, "shuttle-console-dock", &[]);
    let undock_text = loc(world, "shuttle-console-undock", &[]);
    let view_text = loc(world, "shuttle-console-view", &[]);
    let resolve = |net: NetEntity| world.get_resource::<NetEntities>()?.entity(net);
    let own_grid_entity = resolve(own_grid);
    let viewed = world
        .get_resource::<DockScreen>()
        .and_then(|screen| screen.viewed)
        .filter(|dock| {
            own.iter()
                .any(|p| p.entity.and_then(resolve) == Some(*dock))
        });
    for port in own {
        let Some(port_entity) = port.entity else {
            continue;
        };
        // Посмотреть шлюз (`OnViewDock`).
        if let Some(local) = resolve(port_entity) {
            let button = spawn_button(
                commands,
                content,
                style,
                &format!("{view_text}: {}", port.name),
                UiAction::new(move |world| {
                    world
                        .get_resource_or_insert_with(DockScreen::default)
                        .viewed = Some(local);
                    if let Some(mut open) = world.get_resource_mut::<astrocore_ui::OpenUis>() {
                        open.revision += 1;
                    }
                }),
            );
            if viewed == Some(local) {
                commands
                    .entity(button)
                    .insert(BackgroundColor(Color::srgba(0.20, 0.45, 0.25, 0.5)));
            }
        }
        if port.connected() {
            let message = UndockRequest {
                dock_entity: port_entity,
            };
            spawn_button(
                commands,
                content,
                style,
                &format!("{undock_text}: {}", port.name),
                UiAction::new(move |world| {
                    world.send_ui_message(uid, SHUTTLE_CONSOLE_UI_KEY, &message);
                }),
            );
            continue;
        }
        let Some((map, position, rotation)) = port_placement(world, own_grid, port) else {
            continue;
        };
        for (grid, ports) in &state.docks {
            if *grid == own_grid {
                continue;
            }
            for other in ports.iter().filter(|other| !other.connected()) {
                let (Some(target), Some((other_map, other_position, other_rotation))) =
                    (other.entity, port_placement(world, *grid, other))
                else {
                    continue;
                };
                if !can_dock_at(
                    map,
                    position,
                    rotation,
                    other_map,
                    other_position,
                    other_rotation,
                ) {
                    continue;
                }
                let message = DockRequest {
                    dock_entity: port_entity,
                    target_dock_entity: target,
                };
                spawn_button(
                    commands,
                    content,
                    style,
                    &format!("{dock_text}: {} — {}", port.name, other.name),
                    UiAction::new(move |world| {
                        world.send_ui_message(uid, SHUTTLE_CONSOLE_UI_KEY, &message);
                    }),
                );
            }
        }
    }
    if let (Some(grid), Some(dock)) = (own_grid_entity, viewed) {
        dock_canvas(commands, content, grid, dock);
    }
}

/// Выбранный шлюз экрана стыковки у клиента.
#[derive(bevy_ecs::resource::Resource, Debug, Clone, Default)]
pub struct DockScreen {
    pub viewed: Option<GameEntity>,
}

/// Картинка экрана стыковки.
#[derive(Component)]
struct DockCanvas {
    grid: GameEntity,
    dock: GameEntity,
}

fn dock_canvas(commands: &mut Commands, content: Entity, grid: GameEntity, dock: GameEntity) {
    commands.spawn((
        ChildOf(content),
        Node {
            width: Val::Px(RADAR_SIZE as f32 / 1.6),
            height: Val::Px(RADAR_SIZE as f32 / 1.6),
            margin: UiRect::top(Val::Px(6.0)),
            ..default()
        },
        BackgroundColor(Color::BLACK),
        DockCanvas { grid, dock },
    ));
}

/// Перерисовать экраны стыковки пять раз в секунду.
fn draw_dock_views(
    mut commands: Commands,
    mut game: ResMut<Game>,
    mut images: ResMut<Assets<Image>>,
    canvases: Query<(Entity, &DockCanvas, Option<&ImageNode>)>,
    time: Res<Time>,
    mut since: Local<f32>,
) {
    use bevy::asset::RenderAssetUsages;
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
    *since += time.delta_secs();
    if *since < 0.2 {
        return;
    }
    *since = 0.0;
    for (entity, canvas, image) in &canvases {
        let size = (RADAR_SIZE as f32 / 1.6) as u32;
        let frame = render_dock_view(&mut game.0, canvas.grid, canvas.dock, size);
        let picture = Image::new(
            Extent3d {
                width: frame.size,
                height: frame.size,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            frame.pixels,
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::default(),
        );
        match image.map(|node| node.image.clone()) {
            Some(handle) if images.contains(&handle) => {
                let _ = images.insert(&handle, picture);
            }
            _ => {
                let handle = images.add(picture);
                commands.entity(entity).insert(ImageNode::new(handle));
            }
        }
    }
}

fn nav_lines(
    commands: &mut Commands,
    content: Entity,
    console: GameEntity,
    world: &GameWorld,
    style: &UiStyle,
    state: &NavUiState,
) {
    let range = state.max_range;
    spawn_label(commands, content, style, &format!("{range:.0} m"));
    for (name, distance) in grids_in_range(world, console, range) {
        spawn_label(
            commands,
            content,
            style,
            format!("{name} — {distance:.0} m").trim_start_matches(" — "),
        );
    }
}

/// Консоль шаттла и радар.
pub struct ShuttleConsoleUiPlugin;

impl Plugin for ShuttleConsoleUiPlugin {
    fn build(&self, app: &mut App) {
        let mut kinds = app.world_mut().resource_mut::<WindowKinds>();
        kinds.register(SHUTTLE_CONSOLE_UI_KIND, console_window);
        kinds.register(RADAR_CONSOLE_UI_KIND, radar_window);
        app.add_systems(Update, (switch_context, draw_radars, draw_dock_views));
        crate::shuttle_map_ui::add_systems(app);
    }
}
