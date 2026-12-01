//! Клетки и сила волн взрыва через гриды и космос: у каждого грида своя заливка, космос
//! заливается в осях опорного грида (самого тяжёлого рядом), переход грид — космос и
//! обратно занимает волну. Образец — `ExplosionSystem.TileFill` (`GetExplosionTiles`,
//! `GetLocalGrids`) SS14 @ 2f4a2aad.
//!
//! Как в SS14: рамки поиска гридов — квадраты со стороной в радиус (а не в диаметр) и в
//! четыре радиуса; радиус ограничен четвертью наибольшего числа волн.

use std::collections::{HashMap, HashSet};

use astrocore_console::ConfigWorldExt;
use astrocore_map::{CHUNK_SIZE, Map, MapCoordinates, MapGrid, MapWorldExt, TransformWorldExt};
use astrocore_math::{Box2, Vec2};
use astrocore_physics::Physics;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::flood::{GridFlood, SpaceFrame, Tile, TileLists};
use super::grid_map::grid_level;
use super::space_flood::SpaceFlood;
use super::*;

/// Клетки взрыва: всего клеток, сила волн, клетки космоса и гридов, оси космоса.
#[derive(Debug, Clone)]
pub struct ExplosionTiles {
    pub area: usize,
    pub intensity: Vec<f32>,
    pub space: Option<TileLists>,
    /// Гриды в порядке, в каком взрыв до них дошёл.
    pub grids: Vec<(Entity, TileLists)>,
    pub frame: SpaceFrame,
    pub map: Entity,
    /// Этаж взрыва на карте.
    pub level: i16,
}

/// Рамка тайлов грида на карте (по чанкам).
fn grid_world_bounds(world: &World, grid: Entity) -> Option<Box2> {
    let map_grid = world.get::<MapGrid>(grid)?;
    let placement = world.world_transform(grid)?;
    let mut bounds: Option<Box2> = None;
    for (position, chunk) in map_grid.chunks() {
        if chunk.filled() == 0 {
            continue;
        }
        let min = Vec2::new(
            (position.x * CHUNK_SIZE) as f32,
            (position.y * CHUNK_SIZE) as f32,
        );
        let max = min + Vec2::splat(CHUNK_SIZE as f32);
        for corner in [min, Vec2::new(max.x, min.y), max, Vec2::new(min.x, max.y)] {
            let point = placement.to_world(corner);
            bounds = Some(match bounds {
                Some(b) => b.union(&Box2::from_corners(point, point)),
                None => Box2::from_corners(point, point),
            });
        }
    }
    bounds
}

/// Гриды карты, задевающие рамку (`FindGridsIntersecting`).
fn grids_intersecting(world: &World, map: Entity, area: Box2) -> Vec<Entity> {
    let mut grids: Vec<Entity> = world
        .get::<Map>(map)
        .map(|m| m.grids().to_vec())
        .unwrap_or_default()
        .into_iter()
        .filter(|grid| grid_world_bounds(world, *grid).is_some_and(|b| b.intersects(&area)))
        .collect();
    grids.sort();
    grids
}

fn mass(world: &World, grid: Entity) -> f32 {
    world.get::<Physics>(grid).map_or(0.0, |body| body.mass)
}

/// Гриды рядом и опорный грид (`GetLocalGrids`).
pub fn get_local_grids(
    world: &World,
    map: Entity,
    epicenter: Vec2,
    total_intensity: f32,
    slope: f32,
    max_intensity: f32,
) -> (Vec<Entity>, Option<Entity>, f32) {
    let mut radius = 0.5 + intensity_to_radius(total_intensity, slope, max_intensity);
    let max_iterations = world.cvar(&MAX_ITERATIONS);
    radius = radius.min((max_iterations / 4) as f32);
    let mut reference = None;
    let mut heaviest = f32::MIN;
    for grid in grids_intersecting(world, map, Box2::centered(epicenter, Vec2::splat(radius))) {
        if mass(world, grid) > heaviest {
            heaviest = mass(world, grid);
            reference = Some(grid);
        }
    }
    radius *= 4.0;
    let grids = grids_intersecting(world, map, Box2::centered(epicenter, Vec2::splat(radius)));
    if reference.is_some() {
        return (grids, reference, radius);
    }
    for &grid in &grids {
        if mass(world, grid) > heaviest {
            heaviest = mass(world, grid);
            reference = Some(grid);
        }
    }
    (grids, reference, radius)
}

/// Клетки и сила волн взрыва (`GetExplosionTiles`).
pub fn explosion_tiles(
    world: &World,
    epicenter: MapCoordinates,
    prototype_id: &str,
    prototype: &ExplosionPrototype,
    total_intensity: f32,
    slope: f32,
    max_intensity: f32,
) -> Option<ExplosionTiles> {
    if total_intensity <= 0.0 || slope <= 0.0 {
        return None;
    }
    let map = world.map_entity(epicenter.map)?;
    let z = epicenter.z;
    let (local_grids, reference, max_distance) = get_local_grids(
        world,
        map,
        epicenter.position,
        total_intensity,
        slope,
        max_intensity,
    );
    let frame = reference
        .and_then(|grid| world.world_transform(grid))
        .map_or(SpaceFrame::default(), |at| SpaceFrame {
            position: at.position,
            rotation: at.rotation,
        });
    // Клетка эпицентра: на гриде под ним, иначе в осях опорного грида, иначе на карте.
    let on_grid = world
        .tile_at(epicenter)
        .filter(|tile| !tile.tile.is_empty());
    let (epicenter_grid, initial): (Option<Entity>, Tile) = match on_grid {
        Some(tile) => (Some(tile.grid), (tile.coord.x, tile.coord.y)),
        None => {
            let local = frame.to_local(epicenter.position);
            (None, (local.x.floor() as i32, local.y.floor() as i32))
        }
    };
    let step = slope / 2.0;
    let new_grid_flood = |grid: Entity| {
        GridFlood::new(
            world,
            grid,
            grid_level(world, grid, z),
            prototype_id,
            prototype,
            max_intensity,
            step,
            reference,
            frame,
        )
    };
    let new_space_flood = || {
        SpaceFlood::new(
            world,
            epicenter.position,
            reference,
            frame,
            &local_grids,
            max_distance,
            z,
        )
    };
    let mut grid_data: Vec<GridFlood> = Vec::new();
    let mut grid_index: HashMap<Entity, usize> = HashMap::new();
    let mut space_data: Option<SpaceFlood> = None;
    let mut space_jump: HashSet<Tile> = HashSet::new();
    let mut encountered: Vec<Entity> = Vec::new();
    match epicenter_grid {
        Some(grid) => {
            encountered.push(grid);
            let mut flood = new_grid_flood(grid);
            flood.init_tile(initial);
            grid_index.insert(grid, 0);
            grid_data.push(flood);
        }
        None => {
            let mut flood = new_space_flood();
            flood.init_tile(initial);
            space_data = Some(flood);
        }
    }
    let finish = |area: usize,
                  intensity: Vec<f32>,
                  grid_data: Vec<GridFlood>,
                  space_data: Option<SpaceFlood>| ExplosionTiles {
        area,
        intensity,
        space: space_data.map(SpaceFlood::clean_up),
        grids: grid_data
            .into_iter()
            .map(|flood| (flood.grid, flood.clean_up()))
            .collect(),
        frame,
        map,
        level: z,
    };
    if total_intensity < step {
        return Some(finish(1, vec![total_intensity], grid_data, space_data));
    }
    let max_iterations = world.cvar(&MAX_ITERATIONS).max(1) as usize;
    let max_area = world.cvar(&MAX_AREA).max(1) as usize;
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
        // Переход грид — космос и космос — грид отстаёт на волну.
        let previous_space_jump = std::mem::take(&mut space_jump);
        let previous_grid_jump = space_data.as_ref().map(|s| s.grid_jump.clone());
        let mut new_count = 0usize;
        if let Some(jump) = &previous_grid_jump {
            for grid in jump.keys() {
                if !encountered.contains(grid) {
                    encountered.push(*grid);
                }
            }
        }
        for &grid in &encountered {
            let index = *grid_index.entry(grid).or_insert_with(|| {
                grid_data.push(new_grid_flood(grid));
                grid_data.len() - 1
            });
            let flood = &mut grid_data[index];
            new_count += flood.add_new_tiles(
                iteration,
                previous_grid_jump.as_ref().and_then(|j| j.get(&grid)),
            );
            space_jump.extend(flood.space_jump.iter().copied());
        }
        if space_data.is_none() && !previous_space_jump.is_empty() {
            space_data = Some(new_space_flood());
        }
        if let Some(space) = space_data.as_mut() {
            new_count += space.add_new_tiles(iteration, &previous_space_jump);
        }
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
    Some(finish(
        total_tiles,
        iteration_intensity,
        grid_data,
        space_data,
    ))
}
