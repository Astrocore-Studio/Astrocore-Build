//! Заливка клеток взрыва: волны от эпицентра, задержка на преградах по их стойкости.
//! Образец — `ExplosionTileFlood`, `ExplosionGridTileFlood`, `ExplosionSystem.TileFill`
//! (`GetExplosionTiles`) SS14 @ 2f4a2aad.

use std::collections::{BTreeMap, HashMap, HashSet};

use astrocore_console::ConfigWorldExt;
use astrocore_map::{Map, MapCoordinates, MapGrid, MapWorldExt, TileCoord, TransformWorldExt};
use astrocore_math::IVec2;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::*;
use crate::atmos::grid::{EAST, NORTH, SOUTH, WEST};

/// Преграды клетки: перекрытые направления и стойкость (`TileData`).
#[derive(Debug, Clone, Copy, Default)]
struct TileData {
    blocked: u8,
    tolerance: f32,
}

// Заливка.

fn offset(tile: (i32, i32), direction: u8) -> (i32, i32) {
    match direction {
        NORTH => (tile.0, tile.1 + 1),
        SOUTH => (tile.0, tile.1 - 1),
        EAST => (tile.0 + 1, tile.1),
        _ => (tile.0 - 1, tile.1),
    }
}

fn opposite(direction: u8) -> u8 {
    match direction {
        NORTH => SOUTH,
        SOUTH => NORTH,
        EAST => WEST,
        _ => EAST,
    }
}

/// Клетка, ждущая разрушения преграды, и направление входа в неё.
type DelayedTile = ((i32, i32), u8);

/// Заливка клеток (`ExplosionGridTileFlood`).
struct Flood<'a> {
    world: &'a World,
    root: Entity,
    level: i16,
    prototype_id: &'a str,
    prototype: &'a ExplosionPrototype,
    max_intensity: f32,
    step: f32,
    tile_lists: HashMap<usize, Vec<(i32, i32)>>,
    blocked_lists: HashMap<usize, Vec<(i32, i32)>>,
    freed_lists: HashMap<usize, HashSet<(i32, i32)>>,
    delayed: HashMap<usize, Vec<DelayedTile>>,
    processed: HashSet<(i32, i32)>,
    unentered_blocked: HashSet<(i32, i32)>,
    entered_blocked: HashSet<(i32, i32)>,
    airtight: HashMap<(i32, i32), Option<TileData>>,
    new_tiles: Vec<(i32, i32)>,
    new_blocked: Vec<(i32, i32)>,
    new_freed: HashSet<(i32, i32)>,
}

impl Flood<'_> {
    fn tile_data(&mut self, tile: (i32, i32)) -> Option<TileData> {
        if let Some(data) = self.airtight.get(&tile) {
            return *data;
        }
        let data = self.world.get::<MapGrid>(self.root).and_then(|grid| {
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

    fn unblocked_or_all(&mut self, tile: (i32, i32)) -> u8 {
        !self.tile_data(tile).map_or(0, |d| d.blocked)
    }

    fn init_tile(&mut self, tile: (i32, i32)) {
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

    fn process_new_tile(&mut self, iteration: usize, tile: (i32, i32), entry: u8) {
        let Some(data) = self.tile_data(tile) else {
            if self.processed.insert(tile) {
                self.new_tiles.push(tile);
            }
            return;
        };
        let blocked = data.blocked & entry == entry;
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

    fn add_adjacent(&mut self, iteration: usize, tiles: &[(i32, i32)], ignore_blockers: bool) {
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

    fn add_diagonal(&mut self, iteration: usize, tiles: &[(i32, i32)], ignore_local: bool) {
        let set = |flags: u8, bits: u8| flags & bits == bits;
        for &tile in tiles {
            let free = if ignore_local {
                u8::MAX
            } else {
                self.unblocked_or_all(tile)
            };
            let n = self.unblocked_or_all(offset(tile, NORTH));
            let e = self.unblocked_or_all(offset(tile, EAST));
            let s = self.unblocked_or_all(offset(tile, SOUTH));
            let w = self.unblocked_or_all(offset(tile, WEST));
            let mut entry = 0;
            // Северо-восток.
            if set(free, NORTH) && set(n, SOUTH | EAST) {
                entry |= WEST;
            }
            if set(free, EAST) && set(e, NORTH | WEST) {
                entry |= SOUTH;
            }
            if entry != 0 {
                self.process_new_tile(iteration, (tile.0 + 1, tile.1 + 1), entry);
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
                self.process_new_tile(iteration, (tile.0 - 1, tile.1 + 1), entry);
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
                self.process_new_tile(iteration, (tile.0 + 1, tile.1 - 1), entry);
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
                self.process_new_tile(iteration, (tile.0 - 1, tile.1 - 1), entry);
            }
        }
    }

    /// Новые клетки волны (`AddNewTiles`).
    fn add_new_tiles(&mut self, iteration: usize) -> usize {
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
                self.add_diagonal(iteration, &diagonal, false);
            }
            if let Some(freed) = self.freed_lists.get(&(iteration - 3)).cloned() {
                let freed: Vec<_> = freed.into_iter().collect();
                self.add_diagonal(iteration, &freed, true);
            }
        }
        if let Some(delayed) = self.delayed.remove(&iteration) {
            for (tile, direction) in delayed {
                self.process_new_tile(iteration, tile, direction);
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

    /// Задержанные клетки — в общие списки (`CleanUp`).
    fn clean_up(mut self) -> BTreeMap<usize, Vec<(i32, i32)>> {
        for (iteration, blocked) in std::mem::take(&mut self.blocked_lists) {
            self.tile_lists
                .entry(iteration)
                .or_default()
                .extend(blocked);
        }
        self.tile_lists.into_iter().collect()
    }
}

/// Клетки и сила волн взрыва (`GetExplosionTiles`).
#[allow(clippy::type_complexity)]
pub fn explosion_tiles(
    world: &World,
    epicenter: MapCoordinates,
    prototype_id: &str,
    prototype: &ExplosionPrototype,
    total_intensity: f32,
    slope: f32,
    max_intensity: f32,
) -> Option<(
    Entity,
    i16,
    usize,
    Vec<f32>,
    BTreeMap<usize, Vec<(i32, i32)>>,
)> {
    if total_intensity <= 0.0 || slope <= 0.0 {
        return None;
    }
    // Грид эпицентра или ближайший грид рядом, иначе клетки карты.
    let radius = 0.5 + intensity_to_radius(total_intensity, slope, max_intensity);
    let map = world.map_entity(epicenter.map)?;
    let near_grid = world.find_grid_at(epicenter).or_else(|| {
        world.get::<Map>(map)?.grids().iter().copied().find(|grid| {
            world.world_transform(*grid).is_some_and(|p| {
                let local = p.to_local(epicenter.position);
                let cell = TileCoord::containing(local, epicenter.z - p.level);
                let r = radius.ceil() as i32;
                world.get::<MapGrid>(*grid).is_some_and(|g| {
                    (-r..=r).any(|dx| {
                        (-r..=r).any(|dy| !g.tile(cell.offset(IVec2::new(dx, dy))).is_empty())
                    })
                })
            })
        })
    });
    let (root, local, level) = match near_grid.and_then(|g| Some((g, world.world_transform(g)?))) {
        Some((grid, placement)) => (
            grid,
            placement.to_local(epicenter.position),
            epicenter.z - placement.level,
        ),
        None => (map, epicenter.position, epicenter.z),
    };
    let initial = (local.x.floor() as i32, local.y.floor() as i32);
    let max_iterations = world.cvar(&MAX_ITERATIONS).max(1) as usize;
    let max_area = world.cvar(&MAX_AREA).max(1) as usize;
    let step = slope / 2.0;
    let mut flood = Flood {
        world,
        root,
        level,
        prototype_id,
        prototype,
        max_intensity,
        step,
        tile_lists: HashMap::new(),
        blocked_lists: HashMap::new(),
        freed_lists: HashMap::new(),
        delayed: HashMap::new(),
        processed: HashSet::new(),
        unentered_blocked: HashSet::new(),
        entered_blocked: HashSet::new(),
        airtight: HashMap::new(),
        new_tiles: Vec::new(),
        new_blocked: Vec::new(),
        new_freed: HashSet::new(),
    };
    flood.init_tile(initial);
    if total_intensity < step {
        return Some((root, level, 1, vec![total_intensity], flood.clean_up()));
    }
    let mut tiles_in_iteration = vec![1usize];
    let mut iteration_intensity = vec![step];
    let mut total_tiles = 1usize;
    let mut remaining = total_intensity - step;
    let mut iteration = 1usize;
    let mut max_index = 0usize;
    let mut unchanged_last_loop = false;
    while remaining > 0.0 && iteration <= max_iterations && total_tiles < max_area {
        let previous = remaining;
        // Начало берётся до цикла, как в `for (var i = maxIntensityIndex; …)` SS14.
        let first = max_index;
        for i in first..iteration {
            let increase = step.min(max_intensity - iteration_intensity[i]);
            if tiles_in_iteration[i] as f32 * increase >= remaining {
                iteration_intensity[i] += remaining / tiles_in_iteration[i] as f32;
                remaining = 0.0;
                break;
            }
            iteration_intensity[i] += increase;
            remaining -= tiles_in_iteration[i] as f32 * increase;
            if increase < step {
                max_index += 1;
            }
        }
        if remaining <= 0.0 {
            break;
        }
        let new_count = flood.add_new_tiles(iteration);
        tiles_in_iteration.push(new_count);
        if new_count as f32 * step >= remaining {
            iteration_intensity.push(remaining / new_count as f32);
            break;
        }
        remaining -= new_count as f32 * step;
        iteration_intensity.push(step);
        total_tiles += new_count;
        if unchanged_last_loop && remaining == previous {
            break;
        }
        unchanged_last_loop = remaining == previous;
        iteration += 1;
    }
    Some((
        root,
        level,
        total_tiles,
        iteration_intensity,
        flood.clean_up(),
    ))
}
