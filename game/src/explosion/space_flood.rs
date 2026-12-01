//! Заливка клеток взрыва в космосе, в осях опорного грида: края гридов — преграды; клетка
//! края, до которой дошёл взрыв, передаётся заливке её грида. Образец —
//! `ExplosionSpaceTileFlood` SS14 @ 2f4a2aad.
//!
//! Как в SS14: перекрытая клетка края, отмеченная ждущей, всё равно сразу входит в заливку
//! (после передачи гриду нет выхода); освобождённые клетки хранятся по остатку от деления
//! номера волны на три.

use std::collections::{BTreeMap, HashMap, HashSet};

use astrocore_math::Vec2;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::flood::{
    SpaceFrame, Tile, TileFlood, TileLists, add_diagonal, clean_up, offset, opposite,
};
use super::grid_map::{BlockedSpaceTile, get_unblocked_directions, transform_grid_edges};
use crate::atmos::grid::{EAST, NORTH, SOUTH, WEST};

const ALL: u8 = NORTH | SOUTH | EAST | WEST;

/// Заливка клеток космоса (`ExplosionSpaceTileFlood`).
pub(super) struct SpaceFlood {
    block_map: HashMap<Tile, BlockedSpaceTile>,
    /// Клетки края по гридам, куда взрыв ушёл из космоса на этой волне (`GridJump`).
    pub grid_jump: BTreeMap<Entity, HashSet<Tile>>,
    tile_lists: HashMap<usize, Vec<Tile>>,
    blocked_lists: HashMap<usize, Vec<Tile>>,
    freed_lists: HashMap<usize, HashSet<Tile>>,
    processed: HashSet<Tile>,
    unentered_blocked: HashSet<Tile>,
    entered_blocked: HashSet<Tile>,
    new_tiles: Vec<Tile>,
    new_blocked: Vec<Tile>,
    new_freed: HashSet<Tile>,
}

impl SpaceFlood {
    pub fn new(
        world: &World,
        epicenter: Vec2,
        reference: Option<Entity>,
        frame: SpaceFrame,
        local_grids: &[Entity],
        max_distance: f32,
        z: i16,
    ) -> Self {
        let mut block_map = transform_grid_edges(
            world,
            epicenter,
            reference,
            frame,
            local_grids,
            max_distance,
            z,
        );
        get_unblocked_directions(&mut block_map);
        Self {
            block_map,
            grid_jump: BTreeMap::new(),
            tile_lists: HashMap::new(),
            blocked_lists: HashMap::new(),
            freed_lists: HashMap::new(),
            processed: HashSet::new(),
            unentered_blocked: HashSet::new(),
            entered_blocked: HashSet::new(),
            new_tiles: Vec::new(),
            new_blocked: Vec::new(),
            new_freed: HashSet::new(),
        }
    }

    /// Взрыв доходит до краёв гридов (`JumpToGrid`).
    fn jump_to_grid(&mut self, tile: Tile) {
        let Some(blocker) = self.block_map.get(&tile) else {
            return;
        };
        for edge in &blocker.edges {
            if let Some(grid) = edge.grid {
                self.grid_jump.entry(grid).or_default().insert(edge.tile);
            }
        }
    }

    pub fn init_tile(&mut self, tile: Tile) {
        self.processed.insert(tile);
        self.tile_lists.insert(0, vec![tile]);
        self.jump_to_grid(tile);
    }

    fn add_adjacent(&mut self, iteration: usize, tiles: &[Tile]) {
        for &tile in tiles {
            let unblocked = self.unblocked_or_all(tile);
            if unblocked == 0 {
                continue;
            }
            for direction in [NORTH, SOUTH, EAST, WEST] {
                if unblocked & direction == 0 {
                    continue;
                }
                self.process_new_tile(iteration, offset(tile, direction), opposite(direction));
            }
        }
    }

    /// Новые клетки волны (`AddNewTiles`); `input` — клетки космоса, куда взрыв ушёл с гридов.
    pub fn add_new_tiles(&mut self, iteration: usize, input: &HashSet<Tile>) -> usize {
        self.new_tiles = Vec::new();
        self.new_blocked = Vec::new();
        self.new_freed = HashSet::new();
        self.grid_jump = BTreeMap::new();
        if iteration >= 2 {
            if let Some(adjacent) = self.tile_lists.get(&(iteration - 2)).cloned() {
                self.add_adjacent(iteration, &adjacent);
            }
            if let Some(freed) = self.freed_lists.get(&((iteration - 2) % 3)).cloned() {
                let freed: Vec<Tile> = freed.into_iter().collect();
                self.add_adjacent(iteration, &freed);
            }
        }
        if iteration >= 3 {
            if let Some(diagonal) = self.tile_lists.get(&(iteration - 3)).cloned() {
                add_diagonal(self, iteration, &diagonal, false);
            }
            if let Some(freed) = self.freed_lists.get(&((iteration - 3) % 3)).cloned() {
                let freed: Vec<Tile> = freed.into_iter().collect();
                add_diagonal(self, iteration, &freed, false);
            }
        }
        let mut input: Vec<Tile> = input.iter().copied().collect();
        input.sort_unstable();
        for tile in input {
            self.process_new_tile(iteration, tile, ALL);
        }
        let count = self.new_tiles.len() + self.new_blocked.len();
        if !self.new_tiles.is_empty() {
            self.tile_lists
                .insert(iteration, std::mem::take(&mut self.new_tiles));
        }
        if !self.new_blocked.is_empty() {
            self.blocked_lists
                .insert(iteration, std::mem::take(&mut self.new_blocked));
        }
        let freed = std::mem::take(&mut self.new_freed);
        self.freed_lists.insert(iteration % 3, freed);
        count
    }

    /// Клетки по волнам вместе с задержанными (`CleanUp`).
    pub fn clean_up(self) -> TileLists {
        clean_up(self.tile_lists, self.blocked_lists)
    }
}

impl TileFlood for SpaceFlood {
    fn unblocked_or_all(&mut self, tile: Tile) -> u8 {
        self.block_map.get(&tile).map_or(ALL, |b| b.unblocked)
    }

    fn process_new_tile(&mut self, _iteration: usize, tile: Tile, entry: u8) {
        let Some(unblocked) = self.block_map.get(&tile).map(|b| b.unblocked) else {
            if self.processed.insert(tile) {
                self.new_tiles.push(tile);
            }
            return;
        };
        if unblocked & entry == 0 {
            if self.entered_blocked.contains(&tile) || !self.unentered_blocked.insert(tile) {
                return;
            }
            self.new_blocked.push(tile);
            self.jump_to_grid(tile);
        }
        if !self.entered_blocked.insert(tile) {
            return;
        }
        if self.unentered_blocked.contains(&tile) {
            self.new_freed.insert(tile);
            return;
        }
        self.new_tiles.push(tile);
        self.jump_to_grid(tile);
    }
}
