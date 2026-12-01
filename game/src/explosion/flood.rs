//! Заливка клеток взрыва на гриде: волны от эпицентра, задержка на преградах по их
//! стойкости; клетки у пустоты передаются заливке космоса, а клетки края, до которых взрыв
//! дошёл из космоса, принимаются обратно. Образец — `ExplosionTileFlood`
//! (`AddNewDiagonalTiles`, `CleanUp`), `ExplosionGridTileFlood` SS14 @ 2f4a2aad.
//!
//! Как в SS14: клетка, ушедшая в космос с чужого грида, переводится в оси опорного грида
//! четырьмя точками вокруг центра.

use std::collections::{BTreeMap, HashMap, HashSet};

use astrocore_map::{MapGrid, TileCoord, TransformWorldExt, WorldTransform};
use astrocore_math::{Angle, Vec2};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::grid_map::{NEIGHBOUR_VECTORS, any_neighbor_blocked, edge_flags, is_filled};
use super::*;
use crate::atmos::grid::{EAST, NORTH, SOUTH, WEST};

/// Клетка: номер по осям грида или опорного грида.
pub type Tile = (i32, i32);
/// Клетки по волнам.
pub type TileLists = BTreeMap<usize, Vec<Tile>>;

/// Оси клеток космоса (`spaceMatrix`): мировые положение и поворот опорного грида.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SpaceFrame {
    pub position: Vec2,
    pub rotation: Angle,
}

impl SpaceFrame {
    pub fn to_world(&self, local: Vec2) -> Vec2 {
        self.rotation.rotate(local) + self.position
    }

    pub fn to_local(&self, world: Vec2) -> Vec2 {
        Angle(-self.rotation.0).rotate(world - self.position)
    }
}

/// Преграды клетки: перекрытые направления и стойкость (`TileData`).
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct TileData {
    blocked: u8,
    tolerance: f32,
}

pub(super) fn offset(tile: Tile, direction: u8) -> Tile {
    match direction {
        NORTH => (tile.0, tile.1 + 1),
        SOUTH => (tile.0, tile.1 - 1),
        EAST => (tile.0 + 1, tile.1),
        _ => (tile.0 - 1, tile.1),
    }
}

pub(super) fn opposite(direction: u8) -> u8 {
    match direction {
        NORTH => SOUTH,
        SOUTH => NORTH,
        EAST => WEST,
        _ => EAST,
    }
}

/// Общее у заливок грида и космоса (`ExplosionTileFlood`).
pub(super) trait TileFlood {
    fn unblocked_or_all(&mut self, tile: Tile) -> u8;
    fn process_new_tile(&mut self, iteration: usize, tile: Tile, entry: u8);
}

/// Соседи по диагонали (`AddNewDiagonalTiles`).
pub(super) fn add_diagonal(
    flood: &mut impl TileFlood,
    iteration: usize,
    tiles: &[Tile],
    ignore_local: bool,
) {
    let set = |flags: u8, bits: u8| flags & bits == bits;
    for &tile in tiles {
        let free = if ignore_local {
            u8::MAX
        } else {
            flood.unblocked_or_all(tile)
        };
        let n = flood.unblocked_or_all(offset(tile, NORTH));
        let e = flood.unblocked_or_all(offset(tile, EAST));
        let s = flood.unblocked_or_all(offset(tile, SOUTH));
        let w = flood.unblocked_or_all(offset(tile, WEST));
        let mut entry = 0;
        // Северо-восток.
        if set(free, NORTH) && set(n, SOUTH | EAST) {
            entry |= WEST;
        }
        if set(free, EAST) && set(e, NORTH | WEST) {
            entry |= SOUTH;
        }
        if entry != 0 {
            flood.process_new_tile(iteration, (tile.0 + 1, tile.1 + 1), entry);
            entry = 0;
        }
        // Северо-запад (как в SS14: второе условие тоже даёт запад).
        if set(free, NORTH) && set(n, SOUTH | WEST) {
            entry |= EAST;
        }
        if set(free, WEST) && set(w, NORTH | EAST) {
            entry |= WEST;
        }
        if entry != 0 {
            flood.process_new_tile(iteration, (tile.0 - 1, tile.1 + 1), entry);
            entry = 0;
        }
        // Юго-восток.
        if set(free, SOUTH) && set(s, NORTH | EAST) {
            entry |= WEST;
        }
        if set(free, EAST) && set(e, SOUTH | WEST) {
            entry |= NORTH;
        }
        if entry != 0 {
            flood.process_new_tile(iteration, (tile.0 + 1, tile.1 - 1), entry);
            entry = 0;
        }
        // Юго-запад.
        if set(free, SOUTH) && set(s, NORTH | WEST) {
            entry |= WEST;
        }
        if set(free, WEST) && set(w, SOUTH | EAST) {
            entry |= NORTH;
        }
        if entry != 0 {
            flood.process_new_tile(iteration, (tile.0 - 1, tile.1 - 1), entry);
        }
    }
}

/// Задержанные клетки — в общие списки (`CleanUp`).
pub(super) fn clean_up(
    mut tile_lists: HashMap<usize, Vec<Tile>>,
    blocked_lists: HashMap<usize, Vec<Tile>>,
) -> TileLists {
    for (iteration, blocked) in blocked_lists {
        tile_lists.entry(iteration).or_default().extend(blocked);
    }
    tile_lists.into_iter().collect()
}

/// Клетка, ждущая разрушения преграды, и направление входа в неё.
type DelayedTile = (Tile, u8);

/// Заливка клеток грида (`ExplosionGridTileFlood`).
pub(super) struct GridFlood<'a> {
    world: &'a World,
    pub grid: Entity,
    level: i16,
    prototype_id: &'a str,
    prototype: &'a ExplosionPrototype,
    max_intensity: f32,
    step: f32,
    /// Грид не опорный: клетки космоса переводятся в оси опорного.
    transform: Option<(WorldTransform, SpaceFrame)>,
    tile_lists: HashMap<usize, Vec<Tile>>,
    blocked_lists: HashMap<usize, Vec<Tile>>,
    freed_lists: HashMap<usize, HashSet<Tile>>,
    delayed: HashMap<usize, Vec<DelayedTile>>,
    processed: HashSet<Tile>,
    unentered_blocked: HashSet<Tile>,
    entered_blocked: HashSet<Tile>,
    airtight: HashMap<Tile, Option<TileData>>,
    processed_space: HashSet<Tile>,
    /// Клетки космоса, куда взрыв ушёл с грида на этой волне (`SpaceJump`).
    pub space_jump: HashSet<Tile>,
    new_tiles: Vec<Tile>,
    new_blocked: Vec<Tile>,
    new_freed: HashSet<Tile>,
}

impl<'a> GridFlood<'a> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        world: &'a World,
        grid: Entity,
        level: i16,
        prototype_id: &'a str,
        prototype: &'a ExplosionPrototype,
        max_intensity: f32,
        step: f32,
        reference: Option<Entity>,
        frame: SpaceFrame,
    ) -> Self {
        let transform = (reference != Some(grid))
            .then(|| world.world_transform(grid))
            .flatten()
            .map(|placement| (placement, frame));
        Self {
            world,
            grid,
            level,
            prototype_id,
            prototype,
            max_intensity,
            step,
            transform,
            tile_lists: HashMap::new(),
            blocked_lists: HashMap::new(),
            freed_lists: HashMap::new(),
            delayed: HashMap::new(),
            processed: HashSet::new(),
            unentered_blocked: HashSet::new(),
            entered_blocked: HashSet::new(),
            airtight: HashMap::new(),
            processed_space: HashSet::new(),
            space_jump: HashSet::new(),
            new_tiles: Vec::new(),
            new_blocked: Vec::new(),
            new_freed: HashSet::new(),
        }
    }

    fn map_grid(&self) -> Option<&'a MapGrid> {
        self.world.get::<MapGrid>(self.grid)
    }

    fn tile_data(&mut self, tile: Tile) -> Option<TileData> {
        if let Some(data) = self.airtight.get(&tile) {
            return *data;
        }
        let data = self.map_grid().and_then(|grid| {
            let mut data = TileData::default();
            for entity in grid.anchored_at(TileCoord::new(tile.0, tile.1, self.level)) {
                let blocked = crate::atmos::entity_blocked_directions(self.world, *entity);
                if blocked == 0 {
                    continue;
                }
                data.blocked |= blocked;
                let tolerance =
                    entity_tolerance(self.world, *entity, self.prototype_id, self.prototype);
                data.tolerance = if tolerance == INVULNERABLE || data.tolerance == INVULNERABLE {
                    INVULNERABLE
                } else {
                    data.tolerance + tolerance
                };
            }
            (data.blocked != 0).then_some(data)
        });
        self.airtight.insert(tile, data);
        data
    }

    /// Клетка космоса у края грида (`_spaceTiles`): пустая рядом с тайлом.
    fn is_space_tile(&self, tile: Tile) -> bool {
        let Some(grid) = self.map_grid() else {
            return false;
        };
        !is_filled(grid, tile, self.level)
            && NEIGHBOUR_VECTORS
                .iter()
                .any(|(dx, dy)| is_filled(grid, (tile.0 + dx, tile.1 + dy), self.level))
    }

    pub fn init_tile(&mut self, tile: Tile) {
        self.tile_lists.insert(0, vec![tile]);
        if self.tile_data(tile).is_some() {
            self.entered_blocked.insert(tile);
        } else {
            self.processed.insert(tile);
        }
    }

    fn clear_iteration(&self, iteration: usize, required: f32) -> usize {
        iteration + (required / self.step).ceil() as usize
    }

    /// Взрыв уходит с грида в космос (`JumpToSpace`).
    fn jump_to_space(&mut self, tile: Tile) {
        if !self.processed_space.insert(tile) {
            return;
        }
        let Some((placement, frame)) = self.transform else {
            self.space_jump.insert(tile);
            return;
        };
        let center =
            frame.to_local(placement.to_world(Vec2::new(tile.0 as f32 + 0.5, tile.1 as f32 + 0.5)));
        let quarter = Angle(placement.rotation.0 - frame.rotation.0).rotate(Vec2::splat(0.25));
        for (x, y) in [
            (center.x + quarter.x, center.y + quarter.y),
            (center.x - quarter.y, center.y + quarter.x),
            (center.x - quarter.x, center.y - quarter.y),
            (center.x + quarter.y, center.y - quarter.x),
        ] {
            self.space_jump.insert((x.floor() as i32, y.floor() as i32));
        }
    }

    fn add_adjacent(&mut self, iteration: usize, tiles: &[Tile], ignore_blockers: bool) {
        for &tile in tiles {
            let data = self.tile_data(tile);
            let blocked = data.map_or(0, |d| d.blocked);
            let seal = data.map_or(0.0, |d| d.tolerance);
            for direction in [NORTH, SOUTH, EAST, WEST] {
                if ignore_blockers || blocked & direction == 0 {
                    self.process_new_tile(iteration, offset(tile, direction), opposite(direction));
                }
            }
            if ignore_blockers || blocked == 0 || seal > self.max_intensity {
                continue;
            }
            let clear = self.clear_iteration(iteration, seal);
            let list = self.delayed.entry(clear).or_default();
            for direction in [NORTH, SOUTH, EAST, WEST] {
                if blocked & direction != 0 {
                    list.push((offset(tile, direction), opposite(direction)));
                }
            }
        }
    }

    /// Новые клетки волны (`AddNewTiles`); `grid_jump` — клетки края, до которых взрыв дошёл
    /// из космоса.
    pub fn add_new_tiles(&mut self, iteration: usize, grid_jump: Option<&HashSet<Tile>>) -> usize {
        self.space_jump = HashSet::new();
        self.new_tiles = Vec::new();
        self.new_blocked = Vec::new();
        if let Some(mut freed) = self.freed_lists.remove(&iteration) {
            freed.retain(|tile| self.entered_blocked.insert(*tile));
            self.new_freed = freed;
        } else {
            self.new_freed = HashSet::new();
        }
        if iteration >= 2 {
            if let Some(adjacent) = self.tile_lists.get(&(iteration - 2)).cloned() {
                self.add_adjacent(iteration, &adjacent, false);
            }
            if let Some(freed) = self.freed_lists.get(&(iteration - 2)).cloned() {
                let freed: Vec<_> = freed.into_iter().collect();
                self.add_adjacent(iteration, &freed, true);
            }
        }
        if iteration >= 3 {
            if let Some(diagonal) = self.tile_lists.get(&(iteration - 3)).cloned() {
                add_diagonal(self, iteration, &diagonal, false);
            }
            if let Some(freed) = self.freed_lists.get(&(iteration - 3)).cloned() {
                let freed: Vec<_> = freed.into_iter().collect();
                add_diagonal(self, iteration, &freed, true);
            }
        }
        if let Some(delayed) = self.delayed.remove(&iteration) {
            for (tile, direction) in delayed {
                self.process_new_tile(iteration, tile, direction);
            }
        }
        if let Some(jump) = grid_jump {
            let mut jump: Vec<Tile> = jump.iter().copied().collect();
            jump.sort_unstable();
            for tile in jump {
                self.process_new_tile(iteration, tile, 0);
            }
        }
        let freed = std::mem::take(&mut self.new_freed);
        self.freed_lists.insert(iteration, freed);
        let count = self.new_tiles.len() + self.new_blocked.len();
        if !self.new_tiles.is_empty() {
            self.tile_lists
                .insert(iteration, std::mem::take(&mut self.new_tiles));
        }
        if !self.new_blocked.is_empty() {
            self.blocked_lists
                .insert(iteration, std::mem::take(&mut self.new_blocked));
        }
        count
    }

    /// Клетки по волнам вместе с задержанными (`CleanUp`).
    pub fn clean_up(self) -> TileLists {
        clean_up(self.tile_lists, self.blocked_lists)
    }
}

impl TileFlood for GridFlood<'_> {
    fn unblocked_or_all(&mut self, tile: Tile) -> u8 {
        !self.tile_data(tile).map_or(0, |d| d.blocked)
    }

    fn process_new_tile(&mut self, iteration: usize, tile: Tile, entry: u8) {
        let Some(data) = self.tile_data(tile) else {
            if self.is_space_tile(tile) {
                self.jump_to_space(tile);
            } else if self.processed.insert(tile) {
                self.new_tiles.push(tile);
            }
            return;
        };
        // Из космоса — перекрыта ли хоть одна сторона к пустоте, иначе — все стороны входа.
        let blocked = if entry == 0 {
            let edges = self
                .map_grid()
                .map_or(0, |grid| edge_flags(grid, tile, self.level));
            any_neighbor_blocked(edges, data.blocked)
        } else {
            data.blocked & entry == entry
        };
        if blocked {
            if self.entered_blocked.contains(&tile) || !self.unentered_blocked.insert(tile) {
                return;
            }
            self.new_blocked.push(tile);
            if data.tolerance > self.max_intensity {
                return;
            }
            let clear = self.clear_iteration(iteration, data.tolerance);
            self.freed_lists.entry(clear).or_default().insert(tile);
            return;
        }
        if !self.entered_blocked.insert(tile) {
            return;
        }
        if self.unentered_blocked.contains(&tile) {
            self.new_freed.insert(tile);
            return;
        }
        self.new_tiles.push(tile);
    }
}
