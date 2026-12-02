//! Картинка навигационной карты: пол цветом пола, области их цветом поверх пола, стены и
//! шлюзы линиями цвета стен (цвета задаёт окно),
//! мигающая точка своего места (голубая), отметки отслеживаемых, маяки — надписи их цветом
//! на тёмной подложке.
//! Масштаб — ширина картинки на двойную дальность обзора, центр — середина карты со
//! сдвигом. Образец — `NavMapControl.Draw` (`ScalePosition`, `TrackedCoordinates`,
//! маяки), `MapGridControl` (`MinimapScale`, дальности 8–128, по умолчанию 48) SS14
//! @ 2f4a2aad.
//!
//! Отличие: картинка рисуется по пикселям (линии без сглаживания), надписи маяков —
//! метками поверх неё; середина карты — середина клеток пола, а не центр масс грида.
//! Отметки — картинки (`DrawTextureRect`), растянутые по ближайшему пикселю; картинки
//! даёт окно ([`BlipImages`]), без картинки отметка не рисуется (как в SS14).

use std::collections::HashMap;

use astrocore_map::TransformWorldExt;
use astrocore_math::Vec2;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::NavMap;
use super::geometry::{NavMapGeometry, build};
use crate::shuttles::radar::{RadarFrame, RadarLabel};

/// Ближняя, дальняя и обычная дальность обзора, м (`MinDisplayedRange`…).
pub const MIN_DISPLAYED_RANGE: f32 = 8.0;
pub const MAX_DISPLAYED_RANGE: f32 = 128.0;
pub const DEFAULT_DISPLAYED_RANGE: f32 = 48.0;

/// Цвет стен (`WallColor`).
const WALL_COLOR: [u8; 4] = [102, 217, 102, 255];
/// Цвет пола (`TileColor`).
const TILE_COLOR: [u8; 4] = [30, 67, 30, 255];
/// Подложка надписи маяка (`BackgroundColor`).
const LABEL_BACKGROUND: [u8; 4] = [30, 67, 30, 230];
/// Своё место (`Color.Cyan`).
const CYAN: [u8; 4] = [0, 255, 255, 255];

/// Картинки отметок (`/Textures/Interface/NavMap`).
pub const BEVELED_CIRCLE: &str = "/Textures/Interface/NavMap/beveled_circle.png";
pub const BEVELED_TRIANGLE: &str = "/Textures/Interface/NavMap/beveled_triangle.png";
pub const BEVELED_SQUARE: &str = "/Textures/Interface/NavMap/beveled_square.png";
pub const BEVELED_HEXAGON: &str = "/Textures/Interface/NavMap/beveled_hexagon.png";

/// Размер отметки относительно масштаба карты (`MinmapScaleModifier`).
const BLIP_SCALE_MODIFIER: f32 = 0.075;

/// Отметка на карте (`NavMapBlip`): место на гриде карты, картинка (путь из данных), цвет,
/// мигает ли, масштаб.
#[derive(Debug, Clone, PartialEq)]
pub struct NavMapBlip {
    pub local: Vec2,
    pub texture: String,
    pub color: [u8; 4],
    pub blinks: bool,
    pub scale: f32,
}

impl NavMapBlip {
    /// Отметка с картинкой и масштабом 1.
    pub fn new(local: Vec2, texture: &str, color: [u8; 4], blinks: bool) -> Self {
        Self {
            local,
            texture: texture.to_owned(),
            color,
            blinks,
            scale: 1.0,
        }
    }
}

/// Картинка отметки: размер и пиксели RGBA.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BlipImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Картинки отметок по пути из данных.
pub type BlipImages = HashMap<String, BlipImage>;

/// Как смотреть на карту: сдвиг от середины и дальность.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NavMapView {
    pub offset: Vec2,
    pub range: f32,
    pub show_beacons: bool,
}

impl Default for NavMapView {
    fn default() -> Self {
        Self {
            offset: Vec2::ZERO,
            range: DEFAULT_DISPLAYED_RANGE,
            show_beacons: true,
        }
    }
}

/// Цвета и области карты окна (`NavMapControl.WallColor`, `TileColor`, `RegionOverlays`).
#[derive(Debug, Clone, PartialEq)]
pub struct NavMapLayers {
    pub wall_color: [u8; 4],
    pub tile_color: [u8; 4],
    /// Области в порядке рисования (последняя — сверху).
    pub regions: Vec<super::regions::NavMapRegionOverlay>,
    /// Линии поверх стен (`PostWallDrawingAction`): начало, конец (координаты как у стен —
    /// ось Y перевёрнута), цвет и полутолщина полосы вблизи, м.
    pub overlay_lines: Vec<(Vec2, Vec2, [u8; 4], f32)>,
}

impl Default for NavMapLayers {
    fn default() -> Self {
        Self {
            wall_color: WALL_COLOR,
            tile_color: TILE_COLOR,
            regions: Vec::new(),
            overlay_lines: Vec::new(),
        }
    }
}

/// Произведение цветов (`Color * Color`).
pub fn multiply_color(a: [u8; 4], b: [u8; 4]) -> [u8; 4] {
    std::array::from_fn(|i| ((u16::from(a[i]) * u16::from(b[i])) / 255) as u8)
}

/// Из линейного цвета в sRGB (`Color.ToSrgb`).
pub fn linear_to_srgb(color: [u8; 4]) -> [u8; 4] {
    let convert = |c: u8| {
        let c = f32::from(c) / 255.0;
        let s = if c <= 0.003_130_8 {
            c * 12.92
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        };
        (s.clamp(0.0, 1.0) * 255.0).round() as u8
    };
    [
        convert(color[0]),
        convert(color[1]),
        convert(color[2]),
        color[3],
    ]
}

/// Середина карты: середина клеток пола.
pub fn map_center(geometry: &NavMapGeometry) -> Vec2 {
    let mut min = Vec2::splat(f32::MAX);
    let mut max = Vec2::splat(f32::MIN);
    for &(x, y) in &geometry.floors {
        min = min.min(Vec2::new(x as f32, y as f32));
        max = max.max(Vec2::new(x as f32 + 1.0, y as f32 + 1.0));
    }
    if geometry.floors.is_empty() {
        return Vec2::ZERO;
    }
    (min + max) / 2.0
}

fn bytes(color: &str) -> [u8; 4] {
    astrocore_math::Color::parse(color).map_or([255, 165, 0, 255], |c| c.to_bytes())
}

/// Нарисовать карту грида. `tracked` — сущность, место которой мигает, `blips` — отметки
/// (`TrackedEntities`), `lit` — горят ли сейчас мигающие.
#[allow(clippy::too_many_arguments)]
pub fn render_nav_map(
    world: &World,
    grid: Entity,
    size: u32,
    view: &NavMapView,
    tracked: Option<Entity>,
    blips: &[NavMapBlip],
    images: &BlipImages,
    layers: &NavMapLayers,
    lit: bool,
) -> RadarFrame {
    let mut frame = RadarFrame::new(size);
    let Some(nav) = world.get::<NavMap>(grid) else {
        return frame;
    };
    let geometry = build(nav);
    let scale = size as f32 / (view.range.max(1.0) * 2.0);
    let mid = Vec2::splat(size as f32 / 2.0);
    let offset = view.offset + map_center(&geometry);
    let offset_vec = Vec2::new(offset.x, -offset.y);
    let to_screen = |p: Vec2| p * scale + mid;
    // Пол.
    for &(x, y) in &geometry.floors {
        let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].map(|(dx, dy)| {
            let p = Vec2::new(x as f32 + dx, y as f32 + dy) - offset;
            to_screen(Vec2::new(p.x, -p.y))
        });
        frame.quad(corners, layers.tile_color);
    }
    // Области.
    for region in &layers.regions {
        for &((x1, y1), (x2, y2)) in &region.grid_coords {
            let corners = [
                (x1 as f32, y1 as f32),
                ((x2 + 1) as f32, y1 as f32),
                ((x2 + 1) as f32, (y2 + 1) as f32),
                (x1 as f32, (y2 + 1) as f32),
            ]
            .map(|(x, y)| {
                let p = Vec2::new(x, y) - offset;
                to_screen(Vec2::new(p.x, -p.y))
            });
            frame.quad(corners, region.color);
        }
    }
    // Стены и шлюзы.
    for &(a, b) in &geometry.lines {
        frame.line(
            to_screen(a - offset_vec),
            to_screen(b - offset_vec),
            layers.wall_color,
        );
    }
    for &(lt, rb) in &geometry.rects {
        let (lt, rb) = (to_screen(lt - offset_vec), to_screen(rb - offset_vec));
        let (rt, lb) = (Vec2::new(rb.x, lt.y), Vec2::new(lt.x, rb.y));
        frame.line(lt, rt, layers.wall_color);
        frame.line(rt, rb, layers.wall_color);
        frame.line(rb, lb, layers.wall_color);
        frame.line(lb, lt, layers.wall_color);
    }
    // Линии поверх стен: издали — отрезками, вблизи — полосами (`DrawPipeNetwork`,
    // `DrawCableNetwork`).
    for &(a, b, color, half) in &layers.overlay_lines {
        if view.range / MAX_DISPLAYED_RANGE > 0.5 {
            frame.line(to_screen(a - offset_vec), to_screen(b - offset_vec), color);
        } else {
            let (min, max) = (a.min(b), a.max(b));
            let corners = [
                Vec2::new(min.x - half, min.y - half),
                Vec2::new(max.x + half, min.y - half),
                Vec2::new(max.x + half, max.y + half),
                Vec2::new(min.x - half, max.y + half),
            ]
            .map(|p| to_screen(p - offset_vec));
            frame.quad(corners, color);
        }
    }
    // Своё место.
    if lit
        && let Some(tracked) = tracked
        && let (Some(at), Some(grid_at)) =
            (world.world_transform(tracked), world.world_transform(grid))
    {
        let local = grid_at.to_local(at.position) - offset;
        let position = to_screen(Vec2::new(local.x, -local.y));
        frame.circle(position, scale.sqrt() * 2.0, CYAN, Some(CYAN));
    }
    // Отметки.
    for blip in blips {
        if blip.blinks && !lit {
            continue;
        }
        let Some(image) = images.get(&blip.texture) else {
            continue;
        };
        let local = blip.local - offset;
        let position = to_screen(Vec2::new(local.x, -local.y));
        let coefficient = BLIP_SCALE_MODIFIER * scale.sqrt() * blip.scale;
        let half = Vec2::new(
            coefficient * image.width as f32,
            coefficient * image.height as f32,
        );
        frame.texture(position - half, position + half, image, blip.color);
    }
    // Маяки.
    if view.show_beacons {
        let mut beacons: Vec<_> = nav.beacons.values().collect();
        beacons.sort_by(|a, b| a.text.cmp(&b.text));
        for beacon in beacons {
            let p = Vec2::new(beacon.position.0, beacon.position.1) - offset;
            let position = to_screen(Vec2::new(p.x, -p.y));
            // Подложка по примерной ширине текста.
            let half = Vec2::new(beacon.text.chars().count() as f32 * 3.5 + 5.0, 9.0);
            let (a, b) = (position - half, position + half);
            frame.quad(
                [a, Vec2::new(b.x, a.y), b, Vec2::new(a.x, b.y)],
                LABEL_BACKGROUND,
            );
            frame.labels.push(RadarLabel {
                text: beacon.text.clone(),
                x: a.x + 5.0,
                y: a.y + 2.0,
                color: bytes(&beacon.color),
            });
        }
    }
    frame
}
