//! Края гридов для взрыва: клетки грида рядом с пустотой и стороны к ней; края соседних гридов,
//! переведённые в оси опорного грида, — преграды для взрыва в космосе. Образец —
//! `ExplosionSystem.GridMap` (`IsEdge`, `TransformGridEdges`, `GetUnblockedDirections`,
//! `AnyNeighborBlocked`, `NeighborFlag`, `NeighbourVectors`, `BlockedSpaceTile`) SS14 @ 2f4a2aad.
//!
//! Как в SS14: клетка края другого грида переводится четырьмя точками, первая из которых
//! сдвинута на `(x, x)`, а не на `(x, y)`; дальние от эпицентра края других гридов
//! пропускаются, края опорного грида — нет.
//! Отличие: края считаются при взрыве по тайлам этажа взрыва, а не хранятся и не обновляются
//! при каждой смене тайлов (взрывы редки).

use std::collections::HashMap;

use astrocore_map::{MapGrid, TileCoord, TransformWorldExt};
use astrocore_math::{Angle, Vec2};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::flood::{SpaceFrame, Tile};
use crate::atmos::grid::{EAST, NORTH, SOUTH, WEST};

/// Соседи клетки (`NeighborFlag`): в отличие от направлений атмосферы, северо-восток — свой бит.
pub(super) mod neighbor {
    pub const NORTH: u8 = 1 << 0;
    pub const EAST: u8 = 1 << 2;
    pub const SOUTH: u8 = 1 << 4;
    pub const WEST: u8 = 1 << 6;
    pub const CARDINAL: u8 = NORTH | EAST | SOUTH | WEST;
}

/// Смещения соседей по битам [`neighbor`] (`NeighbourVectors`).
pub(super) const NEIGHBOUR_VECTORS: [Tile; 8] = [
    (0, 1),
    (1, 1),
    (1, 0),
    (1, -1),
    (0, -1),
    (-1, -1),
    (-1, 0),
    (-1, 1),
];

/// Есть ли тайл в клетке этажа `z`.
pub(super) fn is_filled(grid: &MapGrid, tile: Tile, z: i16) -> bool {
    !grid.tile(TileCoord::new(tile.0, tile.1, z)).is_empty()
}

/// Стороны клетки к пустоте (`IsEdge`); ноль — не край.
pub(super) fn edge_flags(grid: &MapGrid, tile: Tile, z: i16) -> u8 {
    NEIGHBOUR_VECTORS
        .iter()
        .enumerate()
        .filter(|(_, (dx, dy))| !is_filled(grid, (tile.0 + dx, tile.1 + dy), z))
        .fold(0, |flags, (i, _)| flags | (1 << i))
}

/// Перекрыта ли хоть одна сторона к соседям (`AnyNeighborBlocked`).
pub(super) fn any_neighbor_blocked(neighbors: u8, blocked: u8) -> bool {
    [
        (neighbor::NORTH, NORTH),
        (neighbor::SOUTH, SOUTH),
        (neighbor::EAST, EAST),
        (neighbor::WEST, WEST),
    ]
    .into_iter()
    .any(|(n, b)| neighbors & n != 0 && blocked & b != 0)
}

/// Клетка края грида, закрывающая клетку космоса (`GridEdgeData`): квадрат 1×1 с центром и
/// поворотом в осях опорного грида.
#[derive(Debug, Clone)]
pub(super) struct GridEdge {
    pub tile: Tile,
    pub grid: Option<Entity>,
    center: Vec2,
    angle: f32,
}

impl GridEdge {
    fn new(tile: Tile, grid: Option<Entity>, center: Vec2, angle: f32) -> Self {
        Self {
            tile,
            grid,
            center,
            angle,
        }
    }

    /// Точка внутри квадрата края, границы включительно (`Box2Rotated.Contains`).
    fn contains(&self, point: Vec2) -> bool {
        let local = Angle(-self.angle).rotate(point - self.center);
        local.x.abs() <= 0.5 && local.y.abs() <= 0.5
    }
}

/// Клетка космоса у краёв гридов (`BlockedSpaceTile`): открытые стороны и края.
#[derive(Debug, Clone)]
pub(super) struct BlockedSpaceTile {
    pub unblocked: u8,
    pub edges: Vec<GridEdge>,
}

impl Default for BlockedSpaceTile {
    fn default() -> Self {
        Self {
            unblocked: NORTH | SOUTH | EAST | WEST,
            edges: Vec::new(),
        }
    }
}

/// Этаж клеток грида для взрыва на абсолютном этаже `z`.
pub(super) fn grid_level(world: &World, grid: Entity, z: i16) -> i16 {
    z - world.world_transform(grid).map_or(0, |at| at.level)
}

/// Края гридов в осях опорного грида (`TransformGridEdges`).
pub(super) fn transform_grid_edges(
    world: &World,
    epicenter: Vec2,
    reference: Option<Entity>,
    frame: SpaceFrame,
    local_grids: &[Entity],
    max_distance: f32,
    z: i16,
) -> HashMap<Tile, BlockedSpaceTile> {
    let mut transformed: HashMap<Tile, BlockedSpaceTile> = HashMap::new();
    let max_distance_sq = (max_distance * max_distance) as i32;
    for &grid in local_grids {
        if Some(grid) == reference {
            continue;
        }
        let (Some(map_grid), Some(placement)) =
            (world.get::<MapGrid>(grid), world.world_transform(grid))
        else {
            continue;
        };
        let level = grid_level(world, grid, z);
        let local = placement.to_local(epicenter);
        let local_epicenter = (local.x as i32, local.y as i32);
        let angle = placement.rotation.0 - frame.rotation.0;
        let quarter = Angle(angle).rotate(Vec2::splat(0.25));
        let (x, y) = (quarter.x, quarter.y);
        for (coord, _) in map_grid.tiles_on_level(level) {
            let tile = (coord.x, coord.y);
            let flags = edge_flags(map_grid, tile, level);
            if flags == 0 {
                continue;
            }
            let delta = (tile.0 - local_epicenter.0, tile.1 - local_epicenter.1);
            if delta.0 * delta.0 + delta.1 * delta.1 > max_distance_sq {
                continue;
            }
            let center = frame
                .to_local(placement.to_world(Vec2::new(tile.0 as f32 + 0.5, tile.1 as f32 + 0.5)));
            if flags & neighbor::CARDINAL == 0 {
                // Край только по диагонали.
                let index = (center.x.floor() as i32, center.y.floor() as i32);
                transformed
                    .entry(index)
                    .or_default()
                    .edges
                    .push(GridEdge::new((0, 0), None, center, angle));
                continue;
            }
            let mut points = vec![
                ((center.x + x).floor() as i32, (center.y + x).floor() as i32),
                ((center.x - y).floor() as i32, (center.y - y).floor() as i32),
                ((center.x - x).floor() as i32, (center.y + y).floor() as i32),
                ((center.x + y).floor() as i32, (center.y - x).floor() as i32),
            ];
            points.sort_unstable();
            points.dedup();
            for index in points {
                transformed
                    .entry(index)
                    .or_default()
                    .edges
                    .push(GridEdge::new(tile, Some(grid), center, angle));
            }
        }
    }
    let Some(reference) = reference else {
        return transformed;
    };
    // Края самого опорного грида закрывают все стороны.
    if let Some(map_grid) = world.get::<MapGrid>(reference) {
        let level = grid_level(world, reference, z);
        for (coord, _) in map_grid.tiles_on_level(level) {
            let tile = (coord.x, coord.y);
            let flags = edge_flags(map_grid, tile, level);
            if flags == 0 {
                continue;
            }
            let center = Vec2::new(tile.0 as f32 + 0.5, tile.1 as f32 + 0.5);
            let edge = if flags & neighbor::CARDINAL == 0 {
                GridEdge::new((0, 0), None, center, 0.0)
            } else {
                GridEdge::new(tile, Some(reference), center, 0.0)
            };
            transformed.insert(
                tile,
                BlockedSpaceTile {
                    unblocked: 0,
                    edges: vec![edge],
                },
            );
        }
    }
    transformed
}

/// Какие стороны клеток космоса открыты между краями гридов (`GetUnblockedDirections`).
pub(super) fn get_unblocked_directions(transformed: &mut HashMap<Tile, BlockedSpaceTile>) {
    for (tile, data) in transformed.iter_mut() {
        if data.unblocked == 0 {
            continue;
        }
        let center = Vec2::new(tile.0 as f32 + 0.5, tile.1 as f32 + 0.5);
        for edge in &data.edges {
            if edge.contains(center) {
                data.unblocked = 0;
                break;
            }
            for (direction, offset) in [
                (NORTH, Vec2::new(0.0, 0.5)),
                (SOUTH, Vec2::new(0.0, -0.5)),
                (EAST, Vec2::new(0.5, 0.0)),
                (WEST, Vec2::new(-0.5, 0.0)),
            ] {
                if edge.contains(center + offset) {
                    data.unblocked &= !direction;
                }
            }
        }
    }
}
