//! Навигационная карта на сервере: грид станции получает карту — все его клетки и маяки;
//! смена пола и космоса, закрепление и снятие непроницаемых стен и дверей обновляют чанк
//! (пустой чанк убирается); при расколе грида карты пересобираются; маяки на карте —
//! закреплённые включённые маяки грида. Образец — `ServerNavMapSystem` (`OnStationInit`,
//! `OnNavMapSplit`, `OnTileChanged`, `OnAirtightChange`, `RefreshGrid`,
//! `RefreshTileEntityContents`, `PruneEmpty`, `UpdateNavMapBeaconData`), `NavMapSystem`
//! (`GetEntityType`) SS14 @ 2f4a2aad.
//!
//! Как в SS14: стена под дверью с той же стороны на карте не видна.
//! Отличие: клетка обновляется при закреплении, снятии (и удалении) и повороте
//! непроницаемой сущности — у нас нет общего события `AirtightChanged` с местом; карта —
//! только нулевого этажа грида.

use astrocore_ecs::{GameTick, GameTime};
use astrocore_map::{MapGrid, TileCoord, TransformWorldExt};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::beacons::{NavMapBeacon, beacon_data};
use super::components::{
    AIRLOCK, AIRLOCK_MASK, CHUNK_SIZE, FLOOR_MASK, NavMap, NavMapChunk, NavMapDoor, WALL, Wall,
    tile_index,
};

/// Теги стен на карте (`WallTags`).
const WALL_TAGS: [&str; 1] = ["Window"];

fn current_tick(world: &World) -> GameTick {
    world
        .get_resource::<GameTime>()
        .map_or(GameTick::ZERO, |t| t.tick)
}

/// Начало чанка клетки (`GetChunkIndices`).
fn chunk_origin(tile: TileCoord) -> (i32, i32) {
    (tile.x.div_euclid(CHUNK_SIZE), tile.y.div_euclid(CHUNK_SIZE))
}

/// Клетка в чанке (`GetChunkRelative`).
fn chunk_relative(tile: TileCoord) -> (i32, i32) {
    (tile.x.rem_euclid(CHUNK_SIZE), tile.y.rem_euclid(CHUNK_SIZE))
}

/// Вид сущности на карте (`GetEntityType`): шлюз, стена или ничего.
fn entity_type(world: &World, entity: Entity) -> Option<i32> {
    use crate::tag::TagWorldExt;
    if world.get::<NavMapDoor>(entity).is_some() {
        return Some(AIRLOCK);
    }
    if world.get::<Wall>(entity).is_some() || WALL_TAGS.iter().any(|t| world.has_tag(entity, t)) {
        return Some(WALL);
    }
    None
}

fn ensure_chunk(nav: &mut NavMap, origin: (i32, i32)) -> &mut NavMapChunk {
    nav.chunks
        .entry(origin)
        .or_insert_with(|| NavMapChunk::new(origin))
}

/// Пересчитать клетку по закреплённым сущностям (`RefreshTileEntityContents`).
fn tile_value(world: &World, grid: Entity, tile: TileCoord, old: i32, set_floor: bool) -> i32 {
    let mut data = if set_floor {
        FLOOR_MASK
    } else {
        old & FLOOR_MASK
    };
    let anchored = world
        .get::<MapGrid>(grid)
        .map(|g| g.anchored_at(tile).to_vec())
        .unwrap_or_default();
    for entity in anchored {
        if world.get::<crate::airtight::Airtight>(entity).is_none() {
            continue;
        }
        let Some(category) = entity_type(world, entity) else {
            continue;
        };
        let directions = i32::from(crate::atmos::airtight_directions(world, entity));
        data |= directions << category;
    }
    // Стена там же, где дверь, не рисуется.
    let shifted_airlock_bits = (data & AIRLOCK_MASK) >> (AIRLOCK - WALL);
    data & !shifted_airlock_bits
}

/// Пустой чанк убрать (`PruneEmpty`); `true` — убран.
fn prune_empty(nav: &mut NavMap, origin: (i32, i32)) -> bool {
    if nav
        .chunks
        .get(&origin)
        .is_some_and(|c| c.tile_data.iter().all(|v| *v == 0))
    {
        nav.chunks.remove(&origin);
        return true;
    }
    false
}

/// Пересобрать карту грида (`RefreshGrid`).
pub fn refresh_grid(world: &mut World, grid: Entity) {
    let tick = current_tick(world);
    let tiles: Vec<TileCoord> = world
        .get::<MapGrid>(grid)
        .map(|g| {
            g.tiles_on_level(0)
                .filter(|(_, tile)| tile.type_id != 0)
                .map(|(coord, _)| coord)
                .collect()
        })
        .unwrap_or_default();
    let mut nav = NavMap::default();
    for tile in tiles {
        let origin = chunk_origin(tile);
        let (x, y) = chunk_relative(tile);
        let value = tile_value(world, grid, tile, 0, true);
        let chunk = ensure_chunk(&mut nav, origin);
        chunk.last_update = tick;
        chunk.tile_data[tile_index(x, y)] = value;
    }
    let mut beacons: Vec<Entity> = world
        .query_filtered::<Entity, bevy_ecs::query::With<NavMapBeacon>>()
        .iter(world)
        .filter(|e| world.parent(*e) == Some(grid))
        .collect();
    beacons.sort();
    for beacon in beacons {
        if let Some(data) = beacon_data(world, beacon) {
            nav.beacons.insert(beacon.to_bits(), data);
        }
    }
    world.entity_mut(grid).insert(nav);
}

/// Пол появился или исчез (`OnTileChanged`).
fn on_tile_changed(world: &mut World, event: &astrocore_map::TileChanged) {
    let grid = event.grid;
    if world.get::<NavMap>(grid).is_none() {
        return;
    }
    let tick = current_tick(world);
    let mut space = Vec::new();
    for change in &event.changes {
        if change.coord.z != 0 || (change.old.type_id == 0) == (change.new.type_id == 0) {
            continue;
        }
        let is_space =
            change.new.type_id == 0 || crate::atmos::is_space_tile(world, change.new.type_id);
        space.push((change.coord, is_space));
    }
    let Some(mut nav) = world.get_mut::<NavMap>(grid) else {
        return;
    };
    for (tile, is_space) in space {
        let origin = chunk_origin(tile);
        let (x, y) = chunk_relative(tile);
        let chunk = ensure_chunk(&mut nav, origin);
        chunk.tile_data[tile_index(x, y)] = if is_space { 0 } else { FLOOR_MASK };
        if is_space && prune_empty(&mut nav, origin) {
            continue;
        }
        ensure_chunk(&mut nav, origin).last_update = tick;
    }
}

/// Клетка с непроницаемой сущностью изменилась (`OnAirtightChange`).
pub fn refresh_tile(world: &mut World, grid: Entity, tile: TileCoord) {
    if tile.z != 0 {
        return;
    }
    let Some(old) = world.get::<NavMap>(grid).map(|nav| {
        let (x, y) = chunk_relative(tile);
        nav.chunks
            .get(&chunk_origin(tile))
            .map_or(0, |c| c.tile_data[tile_index(x, y)])
    }) else {
        return;
    };
    let value = tile_value(world, grid, tile, old, false);
    let tick = current_tick(world);
    let Some(mut nav) = world.get_mut::<NavMap>(grid) else {
        return;
    };
    let origin = chunk_origin(tile);
    let (x, y) = chunk_relative(tile);
    ensure_chunk(&mut nav, origin).tile_data[tile_index(x, y)] = value;
    if value == 0 && prune_empty(&mut nav, origin) {
        return;
    }
    ensure_chunk(&mut nav, origin).last_update = tick;
}

/// Маяк на карте его грида (`UpdateNavMapBeaconData`).
pub fn update_beacon_data(world: &mut World, entity: Entity) {
    let Some(grid) = world
        .get::<astrocore_map::Transform>(entity)
        .and_then(astrocore_map::Transform::grid)
    else {
        return;
    };
    let key = entity.to_bits();
    let data = beacon_data(world, entity);
    let Some(nav) = world.get::<NavMap>(grid) else {
        return;
    };
    if nav.beacons.get(&key) == data.as_ref() {
        return;
    }
    let Some(mut nav) = world.get_mut::<NavMap>(grid) else {
        return;
    };
    nav.beacons.remove(&key);
    if let Some(data) = data {
        nav.beacons.insert(key, data);
    }
}

pub(super) fn install(world: &mut World) {
    use astrocore_ecs::{EventWorldExt, MapInit};
    use astrocore_map::{AnchorStateChanged, MoveEvent};
    world.subscribe_broadcast::<crate::stations::StationGridAdded>(|world, event| {
        refresh_grid(world, event.grid);
    });
    world.subscribe_broadcast::<astrocore_physics::GridSplit>(|world, event| {
        if world.get::<NavMap>(event.grid).is_none() {
            return;
        }
        for grid in event.new_grids.clone() {
            refresh_grid(world, grid);
        }
        refresh_grid(world, event.grid);
    });
    world.subscribe_broadcast::<astrocore_map::TileChanged>(|world, event| {
        let event = event.clone();
        on_tile_changed(world, &event);
    });
    world.subscribe::<crate::airtight::Airtight, AnchorStateChanged>(|world, _, event| {
        let (grid, tile) = (event.grid, event.tile);
        refresh_tile(world, grid, tile);
    });
    world.subscribe::<crate::airtight::Airtight, MoveEvent>(|world, entity, event| {
        if event.old_rotation == event.new_rotation {
            return;
        }
        let anchored = world
            .get::<astrocore_map::Transform>(entity)
            .is_some_and(astrocore_map::Transform::anchored);
        if anchored && let Some((grid, tile)) = crate::spreader::entity_tile(world, entity) {
            refresh_tile(world, grid, tile);
        }
    });
    world.subscribe::<NavMapBeacon, MapInit>(|world, entity, _| {
        super::beacons::on_map_init(world, entity);
    });
    world.subscribe::<NavMapBeacon, AnchorStateChanged>(|world, entity, _| {
        super::beacons::update_beacon_enabled_visuals(world, entity);
        update_beacon_data(world, entity);
    });
}
