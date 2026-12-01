//! Экран карты консоли шаттла на клиенте: кнопки карт (своя и открытые назначения), картинка
//! карты (`shuttles/map_view.rs`), кнопка режима прыжка и поворот прибытия на ±15°; в режиме
//! прыжка щелчок по карте прыгает в точку, а на карте «только маяки» — к маяку под курсором;
//! после щелчка режим выключается. Образец — `MapScreen` (`UpdateState`, `OnMapObjectPress`,
//! `SetFTLAllowed`), `ShuttleMapControl` (`KeyBindUp`, `MouseWheel`) SS14 @ 2f4a2aad.
//!
//! Отличие: угол меняется кнопками, а не колесом; вид — 512 м вокруг шаттла на своей карте и
//! вокруг начала на чужой, без перетаскивания.
//! Нет пока: списка объектов карты по картам с переходом к ним, кнопки «искать объекты»
//! (`IsPingBlocked`), координат под курсором.

use astrocore_client::{Game, UiAction, UiStyle, spawn_button, spawn_label};
use astrocore_loc::EntityNameWorldExt;
use astrocore_map::{Map, Transform, TransformWorldExt};
use astrocore_math::Vec2;
use astrocore_net::{NetEntities, NetEntity};
use astrocore_ui::{OpenUi, OpenUis, UiWorldExt};
use bevy::prelude::*;
use bevy::ui::DeprecatedInteraction as Interaction;
use bevy::ui::RelativeCursorPosition;
use bevy_ecs::entity::Entity as GameEntity;
use bevy_ecs::world::World as GameWorld;

use crate::examine::loc;
use crate::shuttles::FtlDestination;
use crate::shuttles::console::SHUTTLE_CONSOLE_UI_KEY;
use crate::shuttles::console_ftl::{
    MapUiState, ShuttleConsoleFtlBeacon, ShuttleConsoleFtlPosition,
};
use crate::shuttles::map_view::{MapView, beacon_at, render_map};
use crate::shuttles::{FtlState, ftl_destinations};

/// Сторона картинки карты, пикселей.
const MAP_SIZE: u32 = 320;
/// Полуразмер вида, м (`WorldRange` экрана карты).
const MAP_RANGE: f32 = 512.0;

/// Состояние экрана карты у клиента: какая карта, режим прыжка, угол прибытия.
#[derive(bevy_ecs::resource::Resource, Debug, Clone, Default)]
pub struct MapScreen {
    pub viewing_map: Option<GameEntity>,
    pub ftl_mode: bool,
    pub angle: f32,
}

/// Картинка карты в окне: `console` — открытая консоль (ей идут сообщения), `shown` —
/// консоль, вокруг которой карта (у консоли дрона — консоль управляемого шаттла).
#[derive(Component, Clone)]
struct MapCanvas {
    console: GameEntity,
    shown: GameEntity,
    map: GameEntity,
    view: MapView,
    state: MapUiState,
    ftl_mode: bool,
    angle: f32,
}

#[derive(Component)]
struct MapLabelNode;

fn redraw(world: &mut GameWorld) {
    if let Some(mut open) = world.get_resource_mut::<OpenUis>() {
        open.revision += 1;
    }
}

fn screen(world: &mut GameWorld) -> bevy_ecs::world::Mut<'_, MapScreen> {
    world.get_resource_or_insert_with(MapScreen::default)
}

fn grid_of(world: &GameWorld, entity: GameEntity) -> Option<GameEntity> {
    world.get::<Transform>(entity).and_then(Transform::grid)
}

/// Экран карты под строкой стадии прыжка; `shown` — консоль, вокруг которой карта.
pub fn map_screen(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    shown: GameEntity,
    world: &GameWorld,
    style: &UiStyle,
    state: &MapUiState,
) {
    let console = ui.entity;
    let own_map = world.get::<Transform>(shown).and_then(Transform::map);
    let current = world
        .get_resource::<MapScreen>()
        .cloned()
        .unwrap_or_default();
    let viewing = current
        .viewing_map
        .filter(|m| world.get::<Map>(*m).is_some())
        .or(own_map);
    // Карты: своя и открытые назначения.
    let mut maps: Vec<GameEntity> = world
        .try_query::<(GameEntity, &Map, &FtlDestination)>()
        .map(|mut q| {
            q.iter(world)
                .filter(|(_, _, d)| d.enabled)
                .map(|(e, _, _)| e)
                .collect()
        })
        .unwrap_or_default();
    if let Some(own) = own_map
        && !maps.contains(&own)
    {
        maps.insert(0, own);
    }
    maps.sort();
    let row = commands
        .spawn((
            ChildOf(content),
            Node {
                flex_wrap: FlexWrap::Wrap,
                column_gap: Val::Px(6.0),
                ..default()
            },
        ))
        .id();
    for map in maps {
        let mut name = world.entity_name(map);
        if name.is_empty() {
            name = loc(world, "shuttle-console-unknown", &[]);
        }
        let button = spawn_button(
            commands,
            row,
            style,
            &name,
            UiAction::new(move |world| {
                screen(world).viewing_map = Some(map);
                redraw(world);
            }),
        );
        if Some(map) == viewing {
            commands
                .entity(button)
                .insert(BackgroundColor(Color::srgba(0.20, 0.45, 0.25, 0.5)));
        }
    }
    let Some(map) = viewing else {
        return;
    };
    // Прыгать можно только из доступного состояния (`SetFTLAllowed`).
    let allowed = state.ftl_state == FtlState::Available;
    let ftl_mode = current.ftl_mode && allowed;
    let controls = commands
        .spawn((
            ChildOf(content),
            Node {
                column_gap: Val::Px(6.0),
                ..default()
            },
        ))
        .id();
    if allowed {
        let label = loc(world, "shuttle-console-ftl-button", &[]);
        let ftl = spawn_button(
            commands,
            controls,
            style,
            &label,
            UiAction::new(|world| {
                let mut screen = screen(world);
                screen.ftl_mode = !screen.ftl_mode;
                redraw(world);
            }),
        );
        if ftl_mode {
            commands
                .entity(ftl)
                .insert(BackgroundColor(Color::srgba(0.6, 0.5, 0.1, 0.6)));
        }
        for (text, delta) in [("⟲ 15°", 15f32), ("⟳ 15°", -15f32)] {
            spawn_button(
                commands,
                controls,
                style,
                text,
                UiAction::new(move |world| {
                    let mut screen = screen(world);
                    screen.angle =
                        (screen.angle + delta.to_radians()).rem_euclid(std::f32::consts::TAU);
                    redraw(world);
                }),
            );
        }
        spawn_label(
            commands,
            controls,
            style,
            &format!("{:.0}°", current.angle.to_degrees()),
        );
    }
    let center = if Some(map) == own_map {
        grid_of(world, shown)
            .and_then(|grid| world.world_transform(grid))
            .map_or(Vec2::ZERO, |at| at.position)
    } else {
        Vec2::ZERO
    };
    commands.spawn((
        ChildOf(content),
        Node {
            width: Val::Px(MAP_SIZE as f32),
            height: Val::Px(MAP_SIZE as f32),
            margin: UiRect::top(Val::Px(6.0)),
            ..default()
        },
        BackgroundColor(Color::BLACK),
        Interaction::default(),
        RelativeCursorPosition::default(),
        MapCanvas {
            console,
            shown,
            map,
            view: MapView {
                center,
                range: MAP_RANGE,
                size: MAP_SIZE,
            },
            state: state.clone(),
            ftl_mode,
            angle: current.angle,
        },
    ));
}

fn resolve(world: &GameWorld, net: NetEntity) -> Option<GameEntity> {
    world.get_resource::<NetEntities>()?.entity(net)
}

/// Перерисовать карты открытых окон дважды в секунду.
#[allow(clippy::too_many_arguments)]
fn draw_maps(
    mut commands: Commands,
    mut game: ResMut<Game>,
    mut images: ResMut<Assets<Image>>,
    canvases: Query<(Entity, &MapCanvas, Option<&ImageNode>, Option<&Children>)>,
    labels: Query<(), With<MapLabelNode>>,
    style: Res<UiStyle>,
    time: Res<Time>,
    mut since: Local<f32>,
) {
    use bevy::asset::RenderAssetUsages;
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
    *since += time.delta_secs();
    if *since < 0.5 {
        return;
    }
    *since = 0.0;
    for (entity, canvas, image, children) in &canvases {
        let world = &mut game.0;
        let shuttle = grid_of(world, canvas.shown);
        let frame = render_map(
            world,
            canvas.map,
            canvas.view,
            shuttle,
            &canvas.state.destinations,
            &canvas.state.exclusions,
            canvas.ftl_mode,
            resolve,
        );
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
        for child in children.into_iter().flatten() {
            if labels.get(*child).is_ok() {
                commands.entity(*child).despawn();
            }
        }
        for label in frame.labels {
            let [r, g, b, a] = label.color;
            commands.spawn((
                ChildOf(entity),
                MapLabelNode,
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(label.x),
                    top: Val::Px(label.y),
                    ..default()
                },
                style.text(label.text, 10.0),
                TextColor(Color::srgba_u8(r, g, b, a)),
            ));
        }
    }
}

/// Щелчок по карте в режиме прыжка (`ShuttleMapControl.KeyBindUp`).
fn click_map(
    mut game: ResMut<Game>,
    canvases: Query<(&Interaction, &RelativeCursorPosition, &MapCanvas), Changed<Interaction>>,
) {
    for (interaction, cursor, canvas) in &canvases {
        if *interaction != Interaction::Pressed || !canvas.ftl_mode {
            continue;
        }
        let Some(normalized) = cursor.normalized else {
            continue;
        };
        let world = &mut game.0;
        let beacons_only = ftl_destinations::is_beacon_map(world, canvas.map);
        if beacons_only {
            let pixel = (Vec2::new(normalized.x, normalized.y) + Vec2::splat(0.5))
                * canvas.view.size as f32;
            if let Some(beacon) = beacon_at(&canvas.state.destinations, canvas.view, pixel)
                && let Some(target) = beacon.entity
            {
                let message = ShuttleConsoleFtlBeacon {
                    beacon: target,
                    angle: canvas.angle,
                };
                world.send_ui_message(canvas.console, SHUTTLE_CONSOLE_UI_KEY, &message);
            }
        } else if let Some(map) = world.get::<NetEntity>(canvas.map).copied() {
            let position = canvas.view.map_point(Vec2::new(normalized.x, normalized.y));
            let message = ShuttleConsoleFtlPosition {
                map,
                position,
                angle: canvas.angle,
            };
            world.send_ui_message(canvas.console, SHUTTLE_CONSOLE_UI_KEY, &message);
        }
        screen(world).ftl_mode = false;
        redraw(world);
    }
}

/// Системы экрана карты.
pub(crate) fn add_systems(app: &mut App) {
    app.add_systems(Update, (draw_maps, click_map));
}
