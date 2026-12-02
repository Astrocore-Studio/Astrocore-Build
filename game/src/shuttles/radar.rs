//! Картинка радара консоли: круги дальности через степени двойки и восемь лучей, контуры
//! гридов по краям тайлов (свой — своим цветом, чужие — цветом IFF, скрытые совсем не
//! рисуются), шлюзы квадратами (состыкованные — бледнее), ромб консоли в центре и метки
//! чужих гридов «имя (расстояние м)» над гридом, прижатые к краю картинки. Вид повёрнут
//! вместе с консолью, если радар вращается с ней, иначе север вверху. Образец —
//! `ShuttleNavControl.Draw`, `DrawDocks`, `BaseShuttleControl.DrawCircles`, `DrawGrid`
//! SS14 @ 2f4a2aad.
//!
//! Отличие: картинка рисуется по пикселям (линии без сглаживания), тайлы не заливаются
//! (в SS14 заливка почти прозрачна — 1 %); центр грида для метки — середина его тайлов;
//! лёгкие гриды не отбрасываются (масса гридов считается на сервере).
//! Нет пока: приближения колесом (`ActualRadarRange`), щелчка по радару, координат под
//! меткой, переключателей шлюзов по категориям.

use std::collections::HashSet;

use astrocore_map::{Map, MapGrid, Transform, TransformWorldExt};
use astrocore_math::{Angle, Color, Vec2};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::iff;
use crate::docking::Docking;
use crate::examine::loc;

/// Цвет шлюза на радаре (`HighlightedRadarColor`, `Magenta`).
const DOCK_COLOR: [u8; 4] = [255, 0, 255, 255];
/// Ромб консоли (`Color.Lime`).
const LIME: [u8; 4] = [0, 255, 0, 255];
/// Половина стороны квадрата шлюза, м (`dockScale`).
const DOCK_SCALE: f32 = 0.6;

/// Метка грида на радаре.
#[derive(Debug, Clone, PartialEq)]
pub struct RadarLabel {
    pub text: String,
    /// Левый верхний угол в пикселях картинки.
    pub x: f32,
    pub y: f32,
    pub color: [u8; 4],
}

/// Кадр радара: пиксели RGBA и метки.
#[derive(Debug, Clone, PartialEq)]
pub struct RadarFrame {
    pub size: u32,
    pub pixels: Vec<u8>,
    pub labels: Vec<RadarLabel>,
}

impl RadarFrame {
    pub(crate) fn new(size: u32) -> Self {
        let pixels = [0, 0, 0, 255].repeat((size * size) as usize);
        Self {
            size,
            pixels,
            labels: Vec::new(),
        }
    }

    /// Пиксель RGBA.
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * self.size + x) * 4) as usize;
        [
            self.pixels[i],
            self.pixels[i + 1],
            self.pixels[i + 2],
            self.pixels[i + 3],
        ]
    }

    pub(crate) fn blend(&mut self, x: i32, y: i32, color: [u8; 4]) {
        if x < 0 || y < 0 || x >= self.size as i32 || y >= self.size as i32 {
            return;
        }
        let i = ((y as u32 * self.size + x as u32) * 4) as usize;
        let alpha = f32::from(color[3]) / 255.0;
        for (c, &channel) in color.iter().enumerate().take(3) {
            let old = f32::from(self.pixels[i + c]);
            self.pixels[i + c] = (old + (f32::from(channel) - old) * alpha).round() as u8;
        }
    }

    pub(crate) fn line(&mut self, a: Vec2, b: Vec2, color: [u8; 4]) {
        let steps = (b - a).abs().max_element().ceil().max(1.0) as i32;
        for step in 0..=steps {
            let p = a.lerp(b, step as f32 / steps as f32);
            self.blend(p.x.round() as i32, p.y.round() as i32, color);
        }
    }

    /// Выпуклый четырёхугольник заливкой.
    pub(crate) fn quad(&mut self, corners: [Vec2; 4], color: [u8; 4]) {
        let min = corners.iter().fold(Vec2::splat(f32::MAX), |m, p| m.min(*p));
        let max = corners.iter().fold(Vec2::splat(f32::MIN), |m, p| m.max(*p));
        let inside = |p: Vec2| {
            let mut sign = 0.0f32;
            for i in 0..4 {
                let (a, b) = (corners[i], corners[(i + 1) % 4]);
                let cross = (b - a).perp_dot(p - a);
                if cross.abs() < f32::EPSILON {
                    continue;
                }
                if sign == 0.0 {
                    sign = cross.signum();
                } else if cross.signum() != sign {
                    return false;
                }
            }
            true
        };
        for y in min.y.floor() as i32..=max.y.ceil() as i32 {
            for x in min.x.floor() as i32..=max.x.ceil() as i32 {
                if inside(Vec2::new(x as f32, y as f32)) {
                    self.blend(x, y, color);
                }
            }
        }
        for i in 0..4 {
            self.line(corners[i], corners[(i + 1) % 4], color);
        }
    }
}

impl RadarFrame {
    /// Картинка в прямоугольнике `min..max` с умножением на цвет (`DrawTextureRect`),
    /// по ближайшему пикселю.
    pub(crate) fn texture(
        &mut self,
        min: Vec2,
        max: Vec2,
        image: &crate::nav_map::render::BlipImage,
        tint: [u8; 4],
    ) {
        let size = max - min;
        if image.width == 0 || image.height == 0 || size.x <= 0.0 || size.y <= 0.0 {
            return;
        }
        for y in min.y.floor() as i32..max.y.ceil() as i32 {
            for x in min.x.floor() as i32..max.x.ceil() as i32 {
                let u = ((x as f32 + 0.5 - min.x) / size.x).clamp(0.0, 0.999);
                let v = ((y as f32 + 0.5 - min.y) / size.y).clamp(0.0, 0.999);
                let tx = (u * image.width as f32) as usize;
                let ty = (v * image.height as f32) as usize;
                let i = (ty * image.width as usize + tx) * 4;
                let Some(texel) = image.rgba.get(i..i + 4) else {
                    continue;
                };
                let texel = [texel[0], texel[1], texel[2], texel[3]];
                self.blend(x, y, crate::nav_map::render::multiply_color(texel, tint));
            }
        }
    }

    /// Окружность по точкам; при `fill` — с заливкой.
    pub(crate) fn circle(
        &mut self,
        center: Vec2,
        radius: f32,
        color: [u8; 4],
        fill: Option<[u8; 4]>,
    ) {
        if let Some(fill) = fill {
            let r2 = radius * radius;
            for y in (center.y - radius).floor() as i32..=(center.y + radius).ceil() as i32 {
                for x in (center.x - radius).floor() as i32..=(center.x + radius).ceil() as i32 {
                    if Vec2::new(x as f32, y as f32).distance_squared(center) <= r2 {
                        self.blend(x, y, fill);
                    }
                }
            }
        }
        let steps = (radius * 8.0).ceil().clamp(16.0, 4096.0) as i32;
        for i in 0..steps {
            let a = i as f32 / steps as f32 * std::f32::consts::TAU;
            let p = center + Vec2::new(a.cos(), a.sin()) * radius;
            self.blend(p.x.round() as i32, p.y.round() as i32, color);
        }
    }
}

/// Цвет `#rrggbb` в байты.
pub(super) fn bytes(hex: &str, alpha: f32) -> [u8; 4] {
    let mut color = Color::parse(hex).unwrap_or(Color::WHITE).to_bytes();
    color[3] = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
    color
}

/// Поворот и сдвиг вида: мир → пиксели.
pub(super) struct View {
    pub(super) center: Vec2,
    pub(super) rotation: Angle,
    pub(super) scale: f32,
    pub(super) mid: f32,
}

impl View {
    pub(super) fn to_view(&self, world_point: Vec2) -> Vec2 {
        let local = Angle(-self.rotation.0).rotate(world_point - self.center);
        Vec2::new(
            self.mid + local.x * self.scale,
            self.mid - local.y * self.scale,
        )
    }
}

/// Края грида: стороны тайлов без соседа (`DrawGrid`), в осях грида.
fn grid_edges(grid: &MapGrid, level: i16) -> Vec<(Vec2, Vec2)> {
    let tiles: HashSet<(i32, i32)> = grid
        .tiles_on_level(level)
        .map(|(cell, _)| (cell.x, cell.y))
        .collect();
    let mut edges = Vec::new();
    let mut sorted: Vec<&(i32, i32)> = tiles.iter().collect();
    sorted.sort();
    for &(x, y) in sorted {
        let (bl, br, tr, tl) = (
            Vec2::new(x as f32, y as f32),
            Vec2::new(x as f32 + 1.0, y as f32),
            Vec2::new(x as f32 + 1.0, y as f32 + 1.0),
            Vec2::new(x as f32, y as f32 + 1.0),
        );
        if !tiles.contains(&(x, y - 1)) {
            edges.push((bl, br));
        }
        if !tiles.contains(&(x + 1, y)) {
            edges.push((br, tr));
        }
        if !tiles.contains(&(x, y + 1)) {
            edges.push((tr, tl));
        }
        if !tiles.contains(&(x - 1, y)) {
            edges.push((tl, bl));
        }
    }
    edges
}

pub(super) fn draw_circles(frame: &mut RadarFrame, view: &View, range: f32) {
    let color = bytes("#d3d3d3", 0.05);
    let corner = (2.0 * range * range).sqrt();
    let mut radius = 2f32.powf(2.0 * 1.5);
    while radius <= 2f32.powf(2.0 * 6.0) {
        if radius <= corner {
            frame.circle(Vec2::splat(view.mid), radius * view.scale, color, None);
        }
        radius *= 2.0;
    }
    let line = bytes(iff::SELF_COLOR, 0.02);
    let extent = view.mid * 1.42;
    for i in 0..8 {
        let a = std::f32::consts::PI / 8.0 * i as f32;
        let dir = Vec2::new(a.cos(), a.sin()) * extent;
        let mid = Vec2::splat(view.mid);
        frame.line(mid - dir, mid + dir, line);
    }
}

/// Шлюзы грида (`DrawDocks`).
fn draw_docks(world: &mut World, frame: &mut RadarFrame, view: &View, grid: Entity) {
    let docks: Vec<(Entity, bool)> = world
        .query::<(Entity, &Docking)>()
        .iter(world)
        .filter(|(entity, _)| world.parent(*entity) == Some(grid))
        .map(|(entity, docking)| (entity, docking.docked_with.is_some()))
        .collect();
    let Some(grid_at) = world.world_transform(grid) else {
        return;
    };
    for (dock, docked) in docks {
        let Some(local) = world.get::<Transform>(dock).map(Transform::local_position) else {
            continue;
        };
        let corners = [
            Vec2::new(-DOCK_SCALE, -DOCK_SCALE),
            Vec2::new(DOCK_SCALE, -DOCK_SCALE),
            Vec2::new(DOCK_SCALE, DOCK_SCALE),
            Vec2::new(-DOCK_SCALE, DOCK_SCALE),
        ]
        .map(|offset| view.to_view(grid_at.to_world(local + offset)));
        let mut fill = DOCK_COLOR;
        fill[3] = if docked { 51 } else { 204 };
        frame.quad(corners, fill);
    }
}

pub(super) fn draw_grid(
    world: &World,
    frame: &mut RadarFrame,
    view: &View,
    grid: Entity,
    color: [u8; 4],
    level: i16,
) {
    let (Some(map_grid), Some(at)) = (world.get::<MapGrid>(grid), world.world_transform(grid))
    else {
        return;
    };
    for (a, b) in grid_edges(map_grid, level - at.level) {
        frame.line(
            view.to_view(at.to_world(a)),
            view.to_view(at.to_world(b)),
            color,
        );
    }
}

/// Нарисовать радар консоли (`ShuttleNavControl.Draw`).
pub fn render_radar(
    world: &mut World,
    console: Entity,
    range: f32,
    rotate_with_entity: bool,
    size: u32,
) -> RadarFrame {
    let mut frame = RadarFrame::new(size);
    let range = range.max(1.0);
    let mid = size as f32 / 2.0;
    let Some(at) = world.world_transform(console) else {
        return frame;
    };
    let view = View {
        center: at.position,
        rotation: if rotate_with_entity {
            at.rotation
        } else {
            Angle::ZERO
        },
        scale: mid / range,
        mid,
    };
    draw_circles(&mut frame, &view, range);
    let transform = world.get::<Transform>(console).cloned();
    let own = transform.as_ref().and_then(Transform::grid);
    let Some(map) = transform.as_ref().and_then(Transform::map) else {
        return frame;
    };
    if let Some(own) = own {
        let color = bytes(&iff::get_iff_color(world, own, true), 1.0);
        draw_grid(world, &mut frame, &view, own, color, at.level);
        draw_docks(world, &mut frame, &view, own);
    }
    // Ромб консоли.
    let diamond = [
        Vec2::new(0.0, -2.0),
        Vec2::new(1.0, 0.0),
        Vec2::new(0.0, 2.0),
        Vec2::new(-1.0, 0.0),
    ]
    .map(|p| Vec2::new(mid + p.x * view.scale, mid - p.y * view.scale));
    frame.quad(diamond, LIME);
    let mut grids: Vec<Entity> = world
        .get::<Map>(map)
        .map(|m| m.grids().to_vec())
        .unwrap_or_default();
    grids.sort();
    for grid in grids {
        if Some(grid) == own
            || world
                .get::<iff::Iff>(grid)
                .is_some_and(|iff| iff.flags & iff::flags::HIDE != 0)
        {
            continue;
        }
        let Some(grid_at) = world.world_transform(grid) else {
            continue;
        };
        let bounds = world
            .get_mut::<MapGrid>(grid)
            .and_then(|mut g| g.local_bounds(at.level - grid_at.level));
        let Some(bounds) = bounds else {
            continue;
        };
        let center_world = grid_at.to_world(bounds.center());
        let distance = center_world.distance(at.position);
        if distance > range * 2.0 + bounds.size().length() {
            continue;
        }
        let color_hex = iff::get_iff_color(world, grid, false);
        let color = bytes(&color_hex, 1.0);
        if let Some(name) = iff::get_iff_label(world, grid, false) {
            let text = loc(
                world,
                "shuttle-console-iff-label",
                &[
                    ("name", astrocore_loc::LocArg::from(name)),
                    (
                        "distance",
                        astrocore_loc::LocArg::from(format!("{distance:.1}")),
                    ),
                ],
            );
            let center = view.to_view(center_world);
            let offset = bounds.size().max_element() * view.scale / 1.8;
            let x = (center.x - text.chars().count() as f32 * 3.5).clamp(0.0, size as f32 - 8.0);
            let y = (center.y - offset).clamp(0.0, size as f32 - 14.0);
            frame.labels.push(RadarLabel { text, x, y, color });
        }
        draw_grid(world, &mut frame, &view, grid, color, at.level);
        draw_docks(world, &mut frame, &view, grid);
    }
    frame
}
