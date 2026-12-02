//! Окна карты станции и маяка на клиенте. Карта: имя грида, «приближение N×», кнопки
//! «+», «−», сдвига, «по центру» и «показывать отделы», рисованная карта (своё место
//! мигает, если карта его показывает), поиск маяков и кнопки маяков (по цвету, затем по
//! надписи) — нажатие наводит карту на маяк. Маяк: надпись (не длиннее
//! `ic.name_length`), «виден / не виден», цвет из набора, «применить» — только если
//! что-то изменилось. Образец — `StationMapBoundUserInterface`, `StationMapWindow`,
//! `StationMapBeaconControl`, `NavMapControl` (масштаб, «по центру», «отделы»),
//! `NavMapBeaconBoundUserInterface`, `NavMapBeaconWindow` клиента SS14 @ 2f4a2aad.
//!
//! Отличия: карта двигается и приближается кнопками, а не мышью и колесом; цвет маяка —
//! из набора цветов, а не ползунками.
//! Щелчок по карте окна выбирает ближайшую выбираемую отметку не дальше 10 пикселей
//! (`KeyBindUp`, `TrackedEntitySelectedAction`) — окно задаёт, что при этом сделать.

use std::collections::HashMap;

use astrocore_client::{
    Game, GameResources, Textures, UiAction, UiStyle, UiTexture, WindowKinds, spawn_button,
    spawn_label,
};
use astrocore_console::ConfigWorldExt;
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::Transform;
use astrocore_ui::{OpenUi, OpenUis, UiWorldExt};
use bevy::prelude::*;
use bevy::ui::DeprecatedInteraction as Interaction;
use bevy::ui::RelativeCursorPosition;
use bevy_ecs::entity::Entity as GameEntity;
use bevy_ecs::world::World as GameWorld;

use crate::examine::loc;
use crate::nav_map::render::{
    BlipImage, BlipImages, DEFAULT_DISPLAYED_RANGE, MAX_DISPLAYED_RANGE, MIN_DISPLAYED_RANGE,
    NavMapBlip, NavMapLayers, NavMapView, map_center, render_nav_map,
};
use crate::nav_map::{
    NAV_MAP_BEACON_UI_KEY, NavMap, NavMapBeacon, NavMapBeaconConfigure, NavMapBeaconData,
    STATION_MAP_UI_KIND, StationMap,
};
use crate::shuttle_console_ui::{RadarLabelNode, show_frame};

/// Вид окна маяка.
const BEACON_UI_KIND: &str = "NavMapBeaconBoundUserInterface";
/// Поле поиска маяков.
const FILTER_FIELD: &str = "StationMapFilter";
/// Поле надписи маяка.
const LABEL_FIELD: &str = "NavMapBeaconLabel";
/// Сторона картинки карты, пикселей.
const MAP_SIZE: u32 = 400;
const SELECTED: Color = Color::srgb(0.25, 0.45, 0.7);
/// Цвета маяка на выбор.
const BEACON_COLORS: [&str; 8] = [
    "#FFA500", "#FF0000", "#FFFF00", "#00FF00", "#00FFFF", "#0000FF", "#FF00FF", "#FFFFFF",
];

/// Вид карт открытых окон по сущности окна. Ресурс мира клиента.
#[derive(bevy_ecs::resource::Resource, Debug, Default)]
pub struct NavMapViews(HashMap<GameEntity, NavMapView>);

/// Набираемая настройка маяка: видимость и цвет. Ресурс мира клиента.
#[derive(bevy_ecs::resource::Resource, Debug, Clone, Default)]
pub struct BeaconDraft(Option<(GameEntity, bool, String)>);

/// Отметка, которую можно выбрать щелчком (`NavMapBlip.Selectable`,
/// `TrackedEntitySelectedAction`): место на гриде карты и что сделать.
#[derive(Clone)]
pub(crate) struct NavMapPick {
    pub local: astrocore_math::Vec2,
    pub action: UiAction,
}

/// Что показать на карте окна.
#[derive(Clone, Default)]
pub(crate) struct NavMapCanvasContents {
    /// Мигающее своё место.
    pub tracked: Option<GameEntity>,
    pub blips: Vec<NavMapBlip>,
    pub layers: NavMapLayers,
    pub picks: Vec<NavMapPick>,
}

/// Место карты в окне.
#[derive(Component)]
pub(crate) struct NavMapCanvas {
    owner: GameEntity,
    grid: GameEntity,
    contents: NavMapCanvasContents,
}

/// Дальше этого от отметки щелчок её не выбирает, пикселей (`MaxSelectableDistance`).
const MAX_SELECTABLE_DISTANCE: f32 = 10.0;

/// Какая отметка под щелчком (`KeyBindUp`): ближайшая выбираемая не дальше 10 пикселей.
/// `normalized` — место щелчка от −0,5 до 0,5 по ширине и высоте карты (ось Y вниз).
pub(crate) fn pick_at(
    view: &NavMapView,
    center: astrocore_math::Vec2,
    normalized: (f32, f32),
    picks: &[NavMapPick],
) -> Option<usize> {
    let size = MAP_SIZE as f32;
    let scale = size / (view.range.max(1.0) * 2.0);
    let offset = view.offset + center;
    let local = astrocore_math::Vec2::new(
        normalized.0 * size / scale + offset.x,
        -normalized.1 * size / scale + offset.y,
    );
    picks
        .iter()
        .enumerate()
        .map(|(i, p)| (i, p.local.distance(local)))
        .filter(|(_, d)| d * scale <= MAX_SELECTABLE_DISTANCE)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

fn redraw(world: &mut GameWorld) {
    if let Some(mut open) = world.get_resource_mut::<OpenUis>() {
        open.revision += 1;
    }
}

fn view_of(world: &GameWorld, owner: GameEntity) -> NavMapView {
    world
        .get_resource::<NavMapViews>()
        .and_then(|v| v.0.get(&owner).copied())
        .unwrap_or_default()
}

pub(crate) fn change_view(
    owner: GameEntity,
    change: impl Fn(&mut NavMapView) + Send + Sync + 'static,
) -> UiAction {
    UiAction::new(move |world| {
        let mut views = world.get_resource_or_insert_with(NavMapViews::default);
        change(views.0.entry(owner).or_default());
        redraw(world);
    })
}

/// Грид карты (`Open`): выбранный, иначе тот, где стоит карта.
pub fn map_grid(world: &GameWorld, owner: GameEntity) -> Option<GameEntity> {
    world
        .get::<StationMap>(owner)
        .and_then(|c| c.target_grid)
        .or_else(|| world.get::<Transform>(owner).and_then(Transform::grid))
}

/// Маяки по порядку кнопок (`StationMapBeaconControl.CompareTo`): по цвету, затем по
/// надписи; с поиском без учёта регистра.
pub fn sorted_beacons(nav: &NavMap, filter: &str) -> Vec<NavMapBeaconData> {
    let filter = filter.to_lowercase();
    let mut beacons: Vec<NavMapBeaconData> = nav
        .beacons
        .values()
        .filter(|b| filter.is_empty() || b.text.to_lowercase().contains(&filter))
        .cloned()
        .collect();
    let argb = |c: &str| {
        astrocore_math::Color::parse(c).map_or(0, |c| {
            let [r, g, b, a] = c.to_bytes();
            i32::from_be_bytes([a, r, g, b])
        })
    };
    beacons.sort_by(|a, b| {
        argb(&a.color)
            .cmp(&argb(&b.color))
            .then_with(|| a.text.cmp(&b.text))
    });
    beacons
}

pub(crate) fn row(commands: &mut Commands, parent: Entity) -> Entity {
    commands
        .spawn((
            ChildOf(parent),
            Node {
                column_gap: Val::Px(6.0),
                flex_wrap: FlexWrap::Wrap,
                ..default()
            },
        ))
        .id()
}

/// Кнопки вида карты: приближение, сдвиг, «по центру», «отделы».
pub(crate) fn spawn_view_controls(
    commands: &mut Commands,
    content: Entity,
    world: &GameWorld,
    style: &UiStyle,
    owner: GameEntity,
) {
    let view = view_of(world, owner);
    let controls = row(commands, content);
    spawn_label(
        commands,
        controls,
        style,
        &loc(
            world,
            "navmap-zoom",
            &[(
                "value",
                LocArg::from(format!("{:.1}", DEFAULT_DISPLAYED_RANGE / view.range)),
            )],
        ),
    );
    spawn_button(
        commands,
        controls,
        style,
        "+",
        change_view(owner, |v| {
            v.range = (v.range / 1.5).max(MIN_DISPLAYED_RANGE)
        }),
    );
    spawn_button(
        commands,
        controls,
        style,
        "−",
        change_view(owner, |v| {
            v.range = (v.range * 1.5).min(MAX_DISPLAYED_RANGE)
        }),
    );
    for (text, dx, dy) in [
        ("←", -1.0, 0.0),
        ("↑", 0.0, 1.0),
        ("↓", 0.0, -1.0),
        ("→", 1.0, 0.0),
    ] {
        spawn_button(
            commands,
            controls,
            style,
            text,
            change_view(owner, move |v| {
                let step = v.range / 4.0;
                v.offset += astrocore_math::Vec2::new(dx * step, dy * step);
            }),
        );
    }
    if view.offset != astrocore_math::Vec2::ZERO {
        spawn_button(
            commands,
            controls,
            style,
            &loc(world, "navmap-recenter", &[]),
            change_view(owner, |v| v.offset = astrocore_math::Vec2::ZERO),
        );
    }
    let beacons_button = spawn_button(
        commands,
        controls,
        style,
        &loc(world, "navmap-toggle-beacons", &[]),
        change_view(owner, |v| v.show_beacons = !v.show_beacons),
    );
    if view.show_beacons {
        commands
            .entity(beacons_button)
            .insert(BackgroundColor(SELECTED));
    }
}

/// Место карты в окне: грид, мигающее своё место, отметки.
pub(crate) fn spawn_map_canvas(
    commands: &mut Commands,
    content: Entity,
    owner: GameEntity,
    grid: GameEntity,
    tracked: Option<GameEntity>,
    blips: Vec<NavMapBlip>,
) {
    spawn_map_canvas_with(
        commands,
        content,
        owner,
        grid,
        NavMapCanvasContents {
            tracked,
            blips,
            ..default()
        },
    );
}

/// Место карты в окне со своими цветами, областями, линиями и выбором щелчком.
pub(crate) fn spawn_map_canvas_with(
    commands: &mut Commands,
    content: Entity,
    owner: GameEntity,
    grid: GameEntity,
    contents: NavMapCanvasContents,
) {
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
        NavMapCanvas {
            owner,
            grid,
            contents,
        },
    ));
}

fn station_map_window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let owner = ui.entity;
    let grid = map_grid(world, owner);
    if let Some(grid) = grid {
        spawn_label(commands, content, style, &world.entity_name(grid));
    }
    spawn_view_controls(commands, content, world, style, owner);
    let Some(grid) = grid else {
        return;
    };
    let tracked = world
        .get::<StationMap>(owner)
        .is_some_and(|c| c.show_location)
        .then_some(owner);
    spawn_map_canvas(commands, content, owner, grid, tracked, Vec::new());
    crate::text_field_ui::spawn_text_field_in(
        commands,
        content,
        world,
        style,
        FILTER_FIELD,
        STATION_MAP_UI_KIND,
        "",
    );
    let Some(nav) = world.get::<NavMap>(grid) else {
        return;
    };
    let center = map_center(&crate::nav_map::geometry::build(nav));
    let filter = crate::text_field_ui::field(world, FILTER_FIELD).text;
    let buttons = row(commands, content);
    for beacon in sorted_beacons(nav, &filter) {
        let target = astrocore_math::Vec2::new(beacon.position.0, beacon.position.1) - center;
        let button = spawn_button(
            commands,
            buttons,
            style,
            &beacon.text,
            change_view(owner, move |v| v.offset = target),
        );
        if let Some(color) = astrocore_math::Color::parse(&beacon.color) {
            let [r, g, b, _] = color.to_bytes();
            commands
                .entity(button)
                .insert(BorderColor::all(Color::srgb_u8(r, g, b)));
        }
    }
}

/// Щелчок по карте выбирает отметку (`TrackedEntitySelectedAction`).
fn click_maps(
    mut game: ResMut<Game>,
    canvases: Query<(&Interaction, &RelativeCursorPosition, &NavMapCanvas), Changed<Interaction>>,
) {
    for (interaction, cursor, canvas) in &canvases {
        if *interaction != Interaction::Pressed {
            continue;
        }
        let Some(normalized) = cursor.normalized else {
            continue;
        };
        let world = &mut game.0;
        let view = view_of(world, canvas.owner);
        let center = world
            .get::<NavMap>(canvas.grid)
            .map(|nav| map_center(&crate::nav_map::geometry::build(nav)))
            .unwrap_or_default();
        if let Some(index) = pick_at(
            &view,
            center,
            (normalized.x, normalized.y),
            &canvas.contents.picks,
        ) {
            (canvas.contents.picks[index].action.0)(world);
        }
    }
}

/// Залить области карт: по одной за кадр на карту.
fn flood_regions(mut game: ResMut<Game>) {
    crate::nav_map::regions::update_client(&mut game.0);
}

/// Картинки отметок: пиксели RGBA из загрузчика текстур клиента (`Frame0`).
fn load_blip_images(
    blips: &[NavMapBlip],
    loaded: &mut BlipImages,
    resources: &GameResources,
    textures: &mut Textures,
    images: &mut Assets<Image>,
) {
    for blip in blips {
        if loaded.contains_key(&blip.texture) {
            continue;
        }
        let UiTexture::Path(path) = UiTexture::path(&blip.texture) else {
            continue;
        };
        let Some((handle, _)) = textures.single(&resources.0, images, &path) else {
            continue;
        };
        let Some(image) = images.get(&handle) else {
            continue;
        };
        let Some(rgba) = image.data.clone() else {
            continue;
        };
        loaded.insert(
            blip.texture.clone(),
            BlipImage {
                width: image.width(),
                height: image.height(),
                rgba,
            },
        );
    }
}

/// Перерисовать карты открытых окон четыре раза в секунду.
#[allow(clippy::too_many_arguments)]
fn draw_maps(
    mut commands: Commands,
    game: Res<Game>,
    mut images: ResMut<Assets<Image>>,
    canvases: Query<(Entity, &NavMapCanvas, Option<&ImageNode>, Option<&Children>)>,
    labels: Query<(), With<RadarLabelNode>>,
    style: Res<UiStyle>,
    time: Res<Time>,
    mut since: Local<f32>,
    resources: Option<Res<GameResources>>,
    mut textures: ResMut<Textures>,
    mut loaded: Local<BlipImages>,
) {
    *since += time.delta_secs();
    if *since < 0.25 {
        return;
    }
    *since = 0.0;
    let lit = time.elapsed_secs() % 1.0 > 0.5;
    for (entity, canvas, image, children) in &canvases {
        if let Some(resources) = &resources {
            load_blip_images(
                &canvas.contents.blips,
                &mut loaded,
                resources,
                &mut textures,
                &mut images,
            );
        }
        let view = view_of(&game.0, canvas.owner);
        let frame = render_nav_map(
            &game.0,
            canvas.grid,
            MAP_SIZE,
            &view,
            canvas.contents.tracked,
            &canvas.contents.blips,
            &loaded,
            &canvas.contents.layers,
            lit,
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

fn beacon_window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let entity = ui.entity;
    let Some(beacon) = world.get::<NavMapBeacon>(entity).cloned() else {
        return;
    };
    let (enabled, color) = match world
        .get_resource::<BeaconDraft>()
        .and_then(|d| d.0.clone())
    {
        Some((e, enabled, color)) if e == entity => (enabled, color),
        _ => (beacon.enabled, beacon.color.clone()),
    };
    spawn_label(
        commands,
        content,
        style,
        &loc(world, "nav-beacon-text-label", &[]),
    );
    let typed = crate::text_field_ui::field(world, LABEL_FIELD);
    if typed.text.is_empty() && !typed.focused {
        // Поле ещё не трогали — в нём надпись маяка (`SetEntity`).
        let text = beacon.text.clone().unwrap_or_default();
        commands.queue(move |bevy: &mut World| {
            if let Some(mut game) = bevy.get_resource_mut::<Game>() {
                crate::text_field_ui::set_text(&mut game.0, LABEL_FIELD, &text);
            }
        });
    }
    crate::text_field_ui::spawn_text_field_in(
        commands,
        content,
        world,
        style,
        LABEL_FIELD,
        BEACON_UI_KIND,
        "",
    );
    let draft = move |enabled: bool, color: String| {
        UiAction::new(move |world| {
            world.insert_resource(BeaconDraft(Some((entity, enabled, color.clone()))));
            redraw(world);
        })
    };
    spawn_button(
        commands,
        content,
        style,
        &loc(
            world,
            if enabled {
                "nav-beacon-toggle-visible"
            } else {
                "nav-beacon-toggle-invisible"
            },
            &[],
        ),
        draft(!enabled, color.clone()),
    );
    let colors = row(commands, content);
    for choice in BEACON_COLORS {
        let button = spawn_button(commands, colors, style, "  ", draft(enabled, choice.into()));
        if let Some(c) = astrocore_math::Color::parse(choice) {
            let [r, g, b, _] = c.to_bytes();
            commands
                .entity(button)
                .insert(BackgroundColor(Color::srgb_u8(r, g, b)));
        }
        if crate::nav_map::beacons::hex_no_alpha(&color).eq_ignore_ascii_case(choice) {
            commands
                .entity(button)
                .insert(BorderColor::all(Color::WHITE));
        }
    }
    let max = world.cvar(&crate::profiles::IC_NAME_LENGTH).max(0) as usize;
    let text: String = typed.text.chars().take(max).collect();
    let changed = text != beacon.text.clone().unwrap_or_default()
        || enabled != beacon.enabled
        || !crate::nav_map::beacons::hex_no_alpha(&color)
            .eq_ignore_ascii_case(&crate::nav_map::beacons::hex_no_alpha(&beacon.color));
    let apply = loc(world, "nav-beacon-button-apply", &[]);
    if !changed {
        spawn_label(commands, content, style, &apply);
        return;
    }
    spawn_button(
        commands,
        content,
        style,
        &apply,
        UiAction::new(move |world| {
            let message = NavMapBeaconConfigure {
                text: (!text.is_empty()).then(|| text.clone()),
                enabled,
                color: color.clone(),
            };
            world.send_ui_message(entity, NAV_MAP_BEACON_UI_KEY, &message);
        }),
    );
}

/// Окна карты станции и маяка.
pub struct StationMapUiPlugin;

impl Plugin for StationMapUiPlugin {
    fn build(&self, app: &mut App) {
        let mut kinds = app.world_mut().resource_mut::<WindowKinds>();
        kinds.register(STATION_MAP_UI_KIND, station_map_window);
        kinds.register(BEACON_UI_KIND, beacon_window);
        app.add_systems(Update, (flood_regions, draw_maps, click_maps));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_picks_the_nearest_blip_within_ten_pixels() {
        let view = NavMapView::default();
        let pick = |x: f32, y: f32| NavMapPick {
            local: astrocore_math::Vec2::new(x, y),
            action: UiAction::new(|_| {}),
        };
        let picks = [pick(0.0, 0.0), pick(4.0, 0.0)];
        // Середина карты — точка (0, 0); 400 пикселей на 96 м — 4,17 пикселя на метр.
        assert_eq!(
            pick_at(&view, Default::default(), (0.0, 0.0), &picks),
            Some(0)
        );
        let right = 4.0 * 400.0 / 96.0 / 400.0;
        assert_eq!(
            pick_at(&view, Default::default(), (right, 0.0), &picks),
            Some(1)
        );
        // Щелчок на 10 м выше середины — дальше 10 пикселей от обеих.
        let up = -10.0 * 400.0 / 96.0 / 400.0;
        assert_eq!(pick_at(&view, Default::default(), (0.0, up), &picks), None);
    }

    #[test]
    fn beacons_sort_by_color_then_text_and_filter() {
        let mut nav = NavMap::default();
        for (key, color, text) in [
            (1, "#FF0000", "Bar"),
            (2, "#00FF00", "Zoo"),
            (3, "#00FF00", "Arm"),
        ] {
            nav.beacons.insert(
                key,
                NavMapBeaconData {
                    color: color.into(),
                    text: text.into(),
                    position: (0.0, 0.0),
                },
            );
        }
        let names: Vec<String> = sorted_beacons(&nav, "")
            .into_iter()
            .map(|b| b.text)
            .collect();
        assert_eq!(names, ["Arm", "Zoo", "Bar"]);
        let names: Vec<String> = sorted_beacons(&nav, "a")
            .into_iter()
            .map(|b| b.text)
            .collect();
        assert_eq!(names, ["Arm", "Bar"]);
    }
}
