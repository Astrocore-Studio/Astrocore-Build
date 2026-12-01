//! Картинка экрана карты консоли: гриды карты ромбами цвета IFF (свой — своим цветом) с
//! именами, маяки ромбами поменьше (`AliceBlue`) с именами, зоны запрета красными кругами,
//! в режиме прыжка — круг дальности прыжка (`Gold`) вокруг шаттла. Север вверху, центр вида
//! задаётся. Перевод щелчка в точку карты — `map_point`. Образец — `ShuttleMapControl.Draw`
//! (`GetMapObject`, `AddMapObject`, `GetBeacons`) SS14 @ 2f4a2aad.
//!
//! Отличие: картинка рисуется по пикселям; центр грида — середина его тайлов.
//! Нет пока: фона карты (`DrawParallax`), перетаскивания вида и плавного возврата к
//! шаттлу (`Recenter`), призрака шаттла под курсором и пунктира к нему, «нет сигнала» в
//! переходе.

use astrocore_loc::EntityNameWorldExt;
use astrocore_map::{Map, MapGrid, Transform, TransformWorldExt};
use astrocore_math::Vec2;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::console_ftl::{ShuttleBeaconObject, ShuttleExclusionObject};
use super::ftl_destinations::FTL_RANGE;
use super::iff;
use super::radar::{RadarFrame, RadarLabel, bytes};

/// Цвет маяков (`Color.AliceBlue`).
const BEACON_COLOR: &str = "#f0f8ff";
/// Размер ромба грида на экране, пикселей (`GetMapObject`: половина высоты).
const OBJECT_RADIUS: f32 = 8.0;

/// Вид экрана карты: центр на карте и полуразмер в метрах.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MapView {
    pub center: Vec2,
    pub range: f32,
    pub size: u32,
}

impl MapView {
    fn scale(&self) -> f32 {
        self.size as f32 / 2.0 / self.range
    }

    /// Точка карты → пиксели.
    pub fn to_pixels(&self, point: Vec2) -> Vec2 {
        let local = (point - self.center) * self.scale();
        Vec2::new(
            self.size as f32 / 2.0 + local.x,
            self.size as f32 / 2.0 - local.y,
        )
    }

    /// Щелчок (доля от центра картинки, −0,5…0,5, y вниз) → точка карты.
    pub fn map_point(&self, normalized: Vec2) -> Vec2 {
        self.center + Vec2::new(normalized.x, -normalized.y) * self.range * 2.0
    }
}

/// Ромб объекта карты (`GetMapObject`).
fn diamond(frame: &mut RadarFrame, center: Vec2, radius: f32, color: [u8; 4]) {
    let corners = [
        center + Vec2::new(0.0, radius),
        center + Vec2::new(radius * 0.5, 0.0),
        center + Vec2::new(0.0, -radius),
        center + Vec2::new(-radius * 0.5, 0.0),
    ];
    let mut fill = color;
    fill[3] = 13;
    frame.quad(corners, fill);
    for i in 0..4 {
        frame.line(corners[i], corners[(i + 1) % 4], color);
    }
}

fn label(frame: &mut RadarFrame, at: Vec2, text: String, color: [u8; 4]) {
    let x = (at.x - text.chars().count() as f32 * 3.0).clamp(0.0, frame.size as f32 - 8.0);
    let y = (at.y + OBJECT_RADIUS).clamp(0.0, frame.size as f32 - 12.0);
    frame.labels.push(RadarLabel { text, x, y, color });
}

/// Нарисовать экран карты (`ShuttleMapControl.Draw`).
#[allow(clippy::too_many_arguments)]
pub fn render_map(
    world: &mut World,
    map: Entity,
    view: MapView,
    shuttle: Option<Entity>,
    beacons: &[ShuttleBeaconObject],
    exclusions: &[ShuttleExclusionObject],
    ftl_mode: bool,
    resolve: impl Fn(&World, astrocore_net::NetEntity) -> Option<Entity>,
) -> RadarFrame {
    let mut frame = RadarFrame::new(view.size);
    // Круг дальности прыжка вокруг шаттла.
    if ftl_mode
        && let Some(shuttle) = shuttle
        && let Some(at) = world.world_transform(shuttle)
    {
        frame.circle(
            view.to_pixels(at.position),
            FTL_RANGE * view.scale(),
            bytes("#ffd700", 1.0),
            None,
        );
    }
    // Зоны запрета.
    let red = bytes("#ff0000", 1.0);
    for exclusion in exclusions {
        let Some(parent) = exclusion.parent.and_then(|net| resolve(world, net)) else {
            continue;
        };
        let on_map =
            parent == map || world.get::<Transform>(parent).and_then(Transform::map) == Some(map);
        if !on_map {
            continue;
        }
        let point = if parent == map {
            exclusion.position
        } else {
            match world.world_transform(parent) {
                Some(at) => at.to_world(exclusion.position),
                None => continue,
            }
        };
        let center = view.to_pixels(point);
        let radius = exclusion.range * view.scale();
        frame.circle(center, radius, red, Some(bytes("#ff0000", 0.05)));
    }
    // Маяки.
    let beacon_color = bytes(BEACON_COLOR, 1.0);
    for beacon in beacons {
        let Some(parent) = beacon.parent.and_then(|net| resolve(world, net)) else {
            continue;
        };
        if parent != map {
            continue;
        }
        let at = view.to_pixels(beacon.position);
        diamond(&mut frame, at, OBJECT_RADIUS * 0.75, beacon_color);
        label(&mut frame, at, beacon.name.clone(), beacon_color);
    }
    // Гриды.
    let mut grids: Vec<Entity> = world
        .get::<Map>(map)
        .map(|m| m.grids().to_vec())
        .unwrap_or_default();
    grids.sort();
    for grid in grids {
        let own = Some(grid) == shuttle;
        let hidden = world
            .get::<iff::Iff>(grid)
            .is_some_and(|iff| iff.flags & iff::flags::HIDE != 0);
        if hidden && !own {
            continue;
        }
        let Some(at) = world.world_transform(grid) else {
            continue;
        };
        let bounds = world
            .get_mut::<MapGrid>(grid)
            .and_then(|mut g| g.local_bounds(0));
        let center = view.to_pixels(at.to_world(bounds.map_or(Vec2::ZERO, |b| b.center())));
        let color = bytes(&iff::get_iff_color(world, grid, own), 1.0);
        diamond(&mut frame, center, OBJECT_RADIUS, color);
        let label_hidden = world
            .get::<iff::Iff>(grid)
            .is_some_and(|iff| iff.flags & iff::flags::HIDE_LABEL != 0);
        if !label_hidden {
            let name = world.entity_name(grid);
            if !name.is_empty() {
                label(&mut frame, center, name, color);
            }
        }
    }
    frame
}

/// Ближайший маяк к точке картинки в пределах ромба (`TryGetBeacon`).
pub fn beacon_at(
    beacons: &[ShuttleBeaconObject],
    view: MapView,
    pixel: Vec2,
) -> Option<&ShuttleBeaconObject> {
    beacons
        .iter()
        .map(|beacon| (beacon, view.to_pixels(beacon.position).distance(pixel)))
        .filter(|(_, distance)| *distance <= OBJECT_RADIUS * 1.5)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(beacon, _)| beacon)
}
