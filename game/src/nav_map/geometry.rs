//! Что рисовать на навигационной карте: пол по клеткам, стены — общими отрезками по
//! краям сплошных стен (соседние отрезки сливаются) с диагональю внутри, тонкие стены и
//! шлюзы — прямоугольниками у своей стороны клетки (у шлюза ещё черта посередине).
//! Координаты — как у SS14: метры грида, ось Y перевёрнута. Образец — `NavMapControl`
//! (`UpdateNavMapWallLines`, `UpdateNavMapAirlocks`, `AddRectForThinWall`,
//! `AddRectForThinAirlock`, `AddOrUpdateNavMapLine`) SS14 @ 2f4a2aad.
//!
//! Отличие: пол — клетки с битами пола, а не многоугольники столкновений грида.

use std::collections::HashMap;

use astrocore_math::{Angle, Direction, Vec2};

use super::components::{
    AIRLOCK, AIRLOCK_MASK, ALL_DIR_MASK, ARRAY_SIZE, CHUNK_SIZE, DIRECTIONS, FLOOR_MASK, NavMap,
    WALL, WALL_MASK, tile_from_index,
};

/// Отступ полной стены и шлюза от края клетки (`FullWallInstep`).
const FULL_WALL_INSTEP: f32 = 0.165;
/// Толщина тонкой стены (`ThinWallThickness`).
const THIN_WALL_THICKNESS: f32 = 0.165;
/// Толщина тонкого шлюза (`ThinDoorThickness`).
const THIN_DOOR_THICKNESS: f32 = 0.30;

/// Направления `AtmosDirection` по битам.
const NORTH: i32 = 1;
const SOUTH: i32 = 2;
const EAST: i32 = 4;
const WEST: i32 = 8;

/// Отрезки, прямоугольники и клетки пола карты.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NavMapGeometry {
    /// Клетки пола (левый нижний угол, метры грида).
    pub floors: Vec<(i32, i32)>,
    /// Отрезки (`TileLines`).
    pub lines: Vec<(Vec2, Vec2)>,
    /// Прямоугольники: левый верхний и правый нижний углы (`TileRects`).
    pub rects: Vec<(Vec2, Vec2)>,
}

/// Угол стороны клетки (`AtmosDirection.ToAngle`).
fn direction_angle(bit: i32) -> Angle {
    let direction = match bit {
        NORTH => Direction::North,
        SOUTH => Direction::South,
        EAST => Direction::East,
        _ => Direction::West,
    };
    direction.angle()
}

/// Слить отрезок с уже найденными (`AddOrUpdateNavMapLine`).
pub(crate) fn add_line(
    origin: (i32, i32),
    terminus: (i32, i32),
    lookup: &mut HashMap<(i32, i32), (i32, i32)>,
    reversed: &mut HashMap<(i32, i32), (i32, i32)>,
) {
    if origin == terminus {
        return;
    }
    if let Some(found_terminus) = lookup.remove(&terminus) {
        if let Some(found_origin) = reversed.remove(&origin) {
            lookup.insert(found_origin, found_terminus);
            reversed.insert(found_terminus, found_origin);
        } else {
            lookup.insert(origin, found_terminus);
            reversed.insert(found_terminus, origin);
        }
        return;
    }
    if let Some(found_origin) = reversed.remove(&origin) {
        lookup.insert(found_origin, terminus);
        reversed.insert(terminus, found_origin);
        return;
    }
    lookup.insert(origin, terminus);
    reversed.insert(terminus, origin);
}

fn v(p: (i32, i32)) -> Vec2 {
    Vec2::new(p.0 as f32, p.1 as f32)
}

/// Данные соседней клетки по смещению `(dx, dy)` (в соседнем чанке, если нужно).
fn neighbor(nav: &NavMap, origin: (i32, i32), rel: (i32, i32), d: (i32, i32)) -> i32 {
    let (x, y) = (rel.0 + d.0, rel.1 + d.1);
    let chunk = (
        origin.0 + x.div_euclid(CHUNK_SIZE),
        origin.1 + y.div_euclid(CHUNK_SIZE),
    );
    let (x, y) = (x.rem_euclid(CHUNK_SIZE), y.rem_euclid(CHUNK_SIZE));
    nav.chunks
        .get(&chunk)
        .map_or(0, |c| c.tile_data[super::components::tile_index(x, y)])
}

fn thin_wall(geometry: &mut NavMapGeometry, data: i32, tile: (i32, i32)) {
    let left_top = Vec2::new(-0.5, 0.5 - THIN_WALL_THICKNESS);
    let right_bottom = Vec2::new(0.5, 0.5);
    for i in 0..DIRECTIONS {
        let mask = 1 << i;
        if data & mask == 0 {
            continue;
        }
        let at = Vec2::new(tile.0 as f32 + 0.5, -tile.1 as f32 - 0.5);
        let angle = Angle(-direction_angle(mask).0);
        geometry
            .rects
            .push((angle.rotate(left_top) + at, angle.rotate(right_bottom) + at));
    }
}

fn thin_airlock(geometry: &mut NavMapGeometry, data: i32, tile: (i32, i32)) {
    let left_top = Vec2::new(
        -0.5 + FULL_WALL_INSTEP,
        0.5 - FULL_WALL_INSTEP - THIN_DOOR_THICKNESS,
    );
    let right_bottom = Vec2::new(0.5 - FULL_WALL_INSTEP, 0.5 - FULL_WALL_INSTEP);
    let centre_top = Vec2::new(0.0, 0.5 - FULL_WALL_INSTEP - THIN_DOOR_THICKNESS);
    let centre_bottom = Vec2::new(0.0, 0.5 - FULL_WALL_INSTEP);
    for i in 0..DIRECTIONS {
        let mask = 1 << i;
        if data & mask == 0 {
            continue;
        }
        let at = Vec2::new(tile.0 as f32 + 0.5, -tile.1 as f32 - 0.5);
        let angle = Angle(-direction_angle(mask).0);
        geometry
            .rects
            .push((angle.rotate(left_top) + at, angle.rotate(right_bottom) + at));
        geometry.lines.push((
            angle.rotate(centre_top) + at,
            angle.rotate(centre_bottom) + at,
        ));
    }
}

/// Собрать рисунок карты (`UpdateNavMap`).
pub fn build(nav: &NavMap) -> NavMapGeometry {
    let mut geometry = NavMapGeometry::default();
    let (mut horiz, mut horiz_rev) = (HashMap::new(), HashMap::new());
    let (mut vert, mut vert_rev) = (HashMap::new(), HashMap::new());
    let south_mask = SOUTH << WALL;
    let east_mask = EAST << WALL;
    let west_mask = WEST << WALL;
    let north_mask = NORTH << WALL;
    for (&origin, chunk) in &nav.chunks {
        for i in 0..ARRAY_SIZE {
            let rel = tile_from_index(i);
            let tile = (origin.0 * CHUNK_SIZE + rel.0, origin.1 * CHUNK_SIZE + rel.1);
            if chunk.tile_data[i] & FLOOR_MASK != 0 {
                geometry.floors.push(tile);
            }
            let data = chunk.tile_data[i] & WALL_MASK;
            if data == 0 {
                continue;
            }
            let data = data >> WALL;
            if data != ALL_DIR_MASK {
                thin_wall(&mut geometry, data, tile);
                continue;
            }
            let t = (tile.0, -tile.1);
            if neighbor(nav, origin, rel, (0, 1)) & south_mask == 0 {
                add_line(
                    (t.0, t.1 - 1),
                    (t.0 + 1, t.1 - 1),
                    &mut horiz,
                    &mut horiz_rev,
                );
            }
            if neighbor(nav, origin, rel, (1, 0)) & west_mask == 0 {
                add_line((t.0 + 1, t.1 - 1), (t.0 + 1, t.1), &mut vert, &mut vert_rev);
            }
            if neighbor(nav, origin, rel, (0, -1)) & north_mask == 0 {
                add_line(t, (t.0 + 1, t.1), &mut horiz, &mut horiz_rev);
            }
            if neighbor(nav, origin, rel, (-1, 0)) & east_mask == 0 {
                add_line((t.0, t.1 - 1), t, &mut vert, &mut vert_rev);
            }
            // Диагональ внутри сплошной стены.
            geometry.lines.push((v((t.0, t.1 - 1)), v((t.0 + 1, t.1))));
        }
    }
    let mut combined: Vec<((i32, i32), (i32, i32))> = horiz.into_iter().chain(vert).collect();
    combined.sort();
    geometry
        .lines
        .extend(combined.into_iter().map(|(a, b)| (v(a), v(b))));
    // Шлюзы (`UpdateNavMapAirlocks`).
    for (&origin, chunk) in &nav.chunks {
        for i in 0..ARRAY_SIZE {
            let data = chunk.tile_data[i] & AIRLOCK_MASK;
            if data == 0 {
                continue;
            }
            let data = data >> AIRLOCK;
            let rel = tile_from_index(i);
            let tile = (origin.0 * CHUNK_SIZE + rel.0, origin.1 * CHUNK_SIZE + rel.1);
            if data != ALL_DIR_MASK {
                thin_airlock(&mut geometry, data, tile);
                continue;
            }
            let (x, y) = (tile.0 as f32, tile.1 as f32);
            geometry.rects.push((
                Vec2::new(x + FULL_WALL_INSTEP, -y - FULL_WALL_INSTEP),
                Vec2::new(x - FULL_WALL_INSTEP + 1.0, -y + FULL_WALL_INSTEP - 1.0),
            ));
            geometry.lines.push((
                Vec2::new(x + 0.5, -y - FULL_WALL_INSTEP),
                Vec2::new(x + 0.5, -y + FULL_WALL_INSTEP - 1.0),
            ));
        }
    }
    geometry
}
