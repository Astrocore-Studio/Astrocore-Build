//! Области навигационной карты: владелец области (например, воздушная тревога) задаёт
//! затравки — клетки грида, окно какого вида её показывает и цвет; клиент заливает область
//! от затравок по полу через проходимые стороны клеток (не дальше 25 клеток от затравки,
//! не больше 625 клеток — иначе области нет), по одной области за кадр на карту, и
//! складывает клетки в прямоугольники; изменённые чанки заливаются заново. Образец —
//! `NavMapSystem` (`AddOrUpdateNavMapRegion`, `RemoveNavMapRegion`,
//! `GetNavMapRegionOverlays`, `NavMapRegionProperties`), `NavMapRegionOverlay`,
//! `ClientNavMapSystem.Regions` SS14 @ 2f4a2aad.
//!
//! Как в SS14: изменённые свойства уже залитой области заново не заливаются — только при
//! изменении её чанков; область, упёршаяся в предел площади, пропадает целиком.
//! Отличие: владелец области в ключе (как маяки: сущность на сервере, сетевой номер на
//! клиенте), а не в свойствах.

use std::collections::{BTreeMap, BTreeSet};

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use super::components::{
    AIRLOCK, AIRLOCK_MASK, CHUNK_SIZE, FLOOR_MASK, NavMap, NavMapChunk, WALL, WALL_MASK, tile_index,
};
use crate::atmos::grid::{EAST, NORTH, SOUTH, WEST};

fn white() -> [u8; 4] {
    [255, 255, 255, 255]
}

/// Свойства области (`NavMapRegionProperties`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavMapRegionProperties {
    /// Окно, на карте которого видна область (`UiKey`).
    pub ui_key: String,
    pub seeds: BTreeSet<(i32, i32)>,
    pub color: [u8; 4],
    pub max_area: i32,
    pub max_radius: i32,
}

impl NavMapRegionProperties {
    pub fn new(ui_key: &str, seeds: BTreeSet<(i32, i32)>) -> Self {
        Self {
            ui_key: ui_key.to_owned(),
            seeds,
            color: white(),
            max_area: 625,
            max_radius: 25,
        }
    }
}

/// Залитая область (`NavMapRegionOverlay`): прямоугольники клеток (левый нижний и правый
/// верхний углы включительно) и цвет.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavMapRegionOverlay {
    pub ui_key: String,
    pub grid_coords: Vec<((i32, i32), (i32, i32))>,
    pub color: [u8; 4],
}

/// Области карты: свойства с сервера и залитое на клиенте.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NavMapRegions {
    pub properties: BTreeMap<u64, NavMapRegionProperties>,
    /// Только на клиенте.
    pub overlays: BTreeMap<u64, NavMapRegionOverlay>,
    pub queued: std::collections::VecDeque<u64>,
    pub chunk_to_owners: BTreeMap<(i32, i32), BTreeSet<u64>>,
    pub owner_to_chunks: BTreeMap<u64, BTreeSet<(i32, i32)>>,
}

impl NavMapRegions {
    /// Убрать область (`RemoveNavMapRegion`). `true` — что-то убрано.
    pub fn remove(&mut self, owner: u64) -> bool {
        let removed =
            self.properties.remove(&owner).is_some() | self.overlays.remove(&owner).is_some();
        if removed && let Some(chunks) = self.owner_to_chunks.remove(&owner) {
            for chunk in chunks {
                if let Some(owners) = self.chunk_to_owners.get_mut(&chunk) {
                    owners.remove(&owner);
                }
            }
        }
        removed
    }

    /// Поставить область в очередь заливки, если её ещё нет там.
    pub fn enqueue(&mut self, owner: u64) {
        if !self.queued.contains(&owner) {
            self.queued.push_back(owner);
        }
    }
}

/// Задать или обновить область на гриде (`AddOrUpdateNavMapRegion`).
pub fn add_or_update_region(
    world: &mut World,
    grid: Entity,
    owner: Entity,
    properties: NavMapRegionProperties,
) {
    let key = owner.to_bits();
    let unchanged = world
        .get::<NavMap>(grid)
        .is_none_or(|nav| nav.regions.properties.get(&key) == Some(&properties));
    if unchanged {
        return;
    }
    if let Some(mut nav) = world.get_mut::<NavMap>(grid) {
        nav.regions.properties.insert(key, properties);
    }
}

/// Убрать область с грида (`RemoveNavMapRegion`).
pub fn remove_region(world: &mut World, grid: Entity, owner: Entity) {
    let key = owner.to_bits();
    let present = world.get::<NavMap>(grid).is_some_and(|nav| {
        nav.regions.properties.contains_key(&key) || nav.regions.overlays.contains_key(&key)
    });
    if present && let Some(mut nav) = world.get_mut::<NavMap>(grid) {
        nav.regions.remove(key);
    }
}

/// Залитые области окна вида `ui_key` (`GetNavMapRegionOverlays`).
pub fn region_overlays(nav: &NavMap, ui_key: &str) -> Vec<(u64, NavMapRegionOverlay)> {
    nav.regions
        .overlays
        .iter()
        .filter(|(_, o)| o.ui_key == ui_key)
        .map(|(k, o)| (*k, o.clone()))
        .collect()
}

fn chunk_indices(tile: (i32, i32)) -> (i32, i32) {
    (tile.0.div_euclid(CHUNK_SIZE), tile.1.div_euclid(CHUNK_SIZE))
}

fn tile_flag(chunk: &NavMapChunk, tile: (i32, i32)) -> i32 {
    chunk.tile_data[tile_index(tile.0.rem_euclid(CHUNK_SIZE), tile.1.rem_euclid(CHUNK_SIZE))]
}

/// Можно ли выйти из клетки в сторону (`RegionCanPropagateInDirection`).
fn can_propagate(chunk: &NavMapChunk, tile: (i32, i32), direction: u8) -> bool {
    let flag = tile_flag(chunk, tile);
    if FLOOR_MASK & flag == 0 {
        return false;
    }
    let direction = i32::from(direction);
    (direction << WALL) & flag == 0 && (direction << AIRLOCK) & flag == 0
}

/// Стороны распространения (`_regionPropagationTable`).
const PROPAGATION: [(u8, (i32, i32), u8); 4] = [
    (EAST, (1, 0), WEST),
    (WEST, (-1, 0), EAST),
    (NORTH, (0, 1), SOUTH),
    (SOUTH, (0, -1), NORTH),
];

type Tiles = BTreeSet<(i32, i32)>;

/// Залить область от затравок (`FloodFillRegion`): клетки и чанки.
pub fn flood_fill(nav: &NavMap, properties: &NavMapRegionProperties) -> (Tiles, Tiles) {
    let mut chunks = Tiles::new();
    let mut tiles = Tiles::new();
    let mut stack = Vec::new();
    for &seed in &properties.seeds {
        stack.push(seed);
        while let Some(current) = stack.pop() {
            if tiles.len() as i32 > properties.max_area {
                return (Tiles::new(), Tiles::new());
            }
            let (dx, dy) = (seed.0 - current.0, seed.1 - current.1);
            if ((dx * dx + dy * dy) as f32).sqrt() > properties.max_radius as f32 {
                continue;
            }
            if tiles.contains(&current) {
                continue;
            }
            let origin = chunk_indices(current);
            let Some(chunk) = nav.chunks.get(&origin) else {
                continue;
            };
            let flag = tile_flag(chunk, current);
            if FLOOR_MASK & flag == 0
                || WALL_MASK & flag == WALL_MASK
                || AIRLOCK_MASK & flag == AIRLOCK_MASK
            {
                continue;
            }
            tiles.insert(current);
            chunks.insert(origin);
            for (direction, (ox, oy), reverse) in PROPAGATION {
                if !can_propagate(chunk, current, direction) {
                    continue;
                }
                let neighbor = (current.0 + ox, current.1 + oy);
                let neighbor_origin = chunk_indices(neighbor);
                let Some(neighbor_chunk) = nav.chunks.get(&neighbor_origin) else {
                    continue;
                };
                chunks.insert(neighbor_origin);
                if !can_propagate(neighbor_chunk, neighbor, reverse) {
                    continue;
                }
                stack.push(neighbor);
            }
        }
    }
    (tiles, chunks)
}

/// Сложить клетки в прямоугольники (`GetMergedRegionTiles`): каждый раз — наибольший
/// прямоугольник из оставшихся клеток.
#[allow(clippy::needless_range_loop)] // Индексы — как в SS14: поиск по таблице `dp`.
pub fn merged_region_tiles(tiles: &Tiles) -> Vec<((i32, i32), (i32, i32))> {
    let (Some(min_x), Some(max_x)) = (
        tiles.iter().map(|t| t.0).min(),
        tiles.iter().map(|t| t.0).max(),
    ) else {
        return Vec::new();
    };
    let min_y = tiles.iter().map(|t| t.1).min().unwrap_or(0);
    let max_y = tiles.iter().map(|t| t.1).max().unwrap_or(0);
    let rows = (max_x - min_x + 1) as usize;
    let cols = (max_y - min_y + 1) as usize;
    let mut matrix = vec![vec![0i32; cols]; rows];
    for &(x, y) in tiles {
        matrix[(x - min_x) as usize][(y - min_y) as usize] = 1;
    }
    let mut output = Vec::new();
    let mut count = 0;
    while matrix.iter().flatten().any(|&v| v == 1) {
        count += 1;
        if count > rows * cols {
            break;
        }
        let mut dp = vec![vec![0i32; cols]; rows];
        let mut coords = ((0usize, 0usize), (0usize, 0usize));
        let mut max_area = 0;
        dp[0][..cols].copy_from_slice(&matrix[0][..cols]);
        for i in 1..rows {
            for j in 0..cols {
                dp[i][j] = if matrix[i][j] == 1 {
                    dp[i - 1][j] + 1
                } else {
                    0
                };
            }
        }
        for i in 0..rows {
            for j in 0..cols {
                let mut min_width = dp[i][j];
                for k in (0..=j).rev() {
                    if dp[i][k] <= 0 {
                        break;
                    }
                    min_width = min_width.min(dp[i][k]);
                    let area = max_area.max(min_width * (j - k + 1) as i32);
                    if area > max_area {
                        max_area = area;
                        coords = ((i + 1 - min_width as usize, k), (i, j));
                    }
                }
            }
        }
        let offset = |(a, b): (usize, usize)| (a as i32 + min_x, b as i32 + min_y);
        output.push((offset(coords.0), offset(coords.1)));
        for row in matrix.iter_mut().take(coords.1.0 + 1).skip(coords.0.0) {
            for cell in row.iter_mut().take(coords.1.1 + 1).skip(coords.0.1) {
                *cell = 0;
            }
        }
    }
    output
}

/// Залить следующую область из очереди (`FloodFillNextEnqueuedRegion`).
pub fn flood_next_enqueued(nav: &mut NavMap) {
    while let Some(owner) = nav.regions.queued.pop_front() {
        let Some(properties) = nav
            .regions
            .properties
            .get(&owner)
            .filter(|p| !p.seeds.is_empty())
            .cloned()
        else {
            continue;
        };
        let (tiles, chunks) = flood_fill(nav, &properties);
        let overlay = NavMapRegionOverlay {
            ui_key: properties.ui_key.clone(),
            grid_coords: merged_region_tiles(&tiles),
            color: properties.color,
        };
        let regions = &mut nav.regions;
        regions.overlays.insert(owner, overlay);
        if let Some(old) = regions.owner_to_chunks.get(&owner) {
            for chunk in old.clone() {
                if let Some(owners) = regions.chunk_to_owners.get_mut(&chunk) {
                    owners.remove(&owner);
                }
            }
        }
        for chunk in &chunks {
            regions
                .chunk_to_owners
                .entry(*chunk)
                .or_default()
                .insert(owner);
        }
        regions.owner_to_chunks.insert(owner, chunks);
        return;
    }
}

/// Клиент: по одной области за кадр на карту (`Update`).
pub fn update_client(world: &mut World) {
    let grids: Vec<Entity> = world
        .query::<(Entity, &NavMap)>()
        .iter(world)
        .filter(|(_, nav)| !nav.regions.queued.is_empty())
        .map(|(e, _)| e)
        .collect();
    for grid in grids {
        if let Some(mut nav) = world.get_mut::<NavMap>(grid) {
            flood_next_enqueued(&mut nav);
        }
    }
}
