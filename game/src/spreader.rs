//! Растекание по клеткам (лужи, дым, пена, кудзу): у грида раз в секунду — запас обновлений
//! на каждый вид растекания (`edgeSpreader`), активные растекатели в случайном порядке получают
//! соседей: свободные клетки (без растекателя того же вида, не закрытые стеной, не пустые и не
//! космос, если вид этого не допускает) и соседние растекатели; что делать — решает система вида
//! (`SpreadNeighbors`). Смена непроницаемости и исчезновение растекателя будят соседей. Образец —
//! `SpreaderSystem`, `EdgeSpreaderComponent`, `ActiveEdgeSpreaderComponent`,
//! `SpreaderGridComponent`, `EdgeSpreaderPrototype`, `SpreadNeighborsEvent` SS14 @ 2f4a2aad.
//!
//! Через состыкованный шлюз растекается на клетку шлюза пары: со своей стороны — по
//! направлению своего шлюза, с той — по направлению шлюза пары.

use std::collections::BTreeMap;

use astrocore_ecs::{
    EntityTerminating, EventWorldExt, GameTime, GameWorldExt, LifecycleWorldExt, RegistryWorldExt,
    Update,
};
use astrocore_map::{MapGrid, TileCoord, TileRef, Transform};
use astrocore_prototypes::Prototypes;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::airtight::AirtightChanged;
use crate::atmos::grid::{EAST, NORTH, SOUTH, WEST};
use crate::tag::TagWorldExt;

/// Перерыв между обновлениями грида, с (`SpreadCooldownSeconds`).
pub const SPREAD_COOLDOWN_SECONDS: f32 = 1.0;
/// Не мешает растеканию (`SpreaderIgnore`).
pub const IGNORED_TAG: &str = "SpreaderIgnore";

/// Растекатель вида (`EdgeSpreaderComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EdgeSpreader {
    pub id: String,
}

/// Растекается сейчас (`ActiveEdgeSpreaderComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct ActiveEdgeSpreader;

/// Счётчик грида (`SpreaderGridComponent`).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SpreaderGrid {
    pub update_accumulator: f32,
}

/// Соседи растекателя (`SpreadNeighborsEvent`). На растекателе.
#[derive(Debug, Clone)]
pub struct SpreadNeighbors {
    pub neighbor_free_tiles: Vec<TileRef>,
    pub neighbors: Vec<Entity>,
    pub updates: i32,
}

/// Вид растекания (`EdgeSpreaderPrototype`).
fn spreader_prototype(world: &World, id: &str) -> Option<(i32, bool)> {
    let node = world
        .get_resource::<Prototypes>()?
        .resolved_node("edgeSpreader", id)?;
    let updates = crate::entity_effects::number(node, "updatesPerSecond")? as i32;
    let prevent_space = crate::entity_effects::flag(node, "preventSpreadOnSpaced").unwrap_or(true);
    Some((updates, prevent_space))
}

fn prototype_updates(world: &World) -> BTreeMap<String, i32> {
    let Some(prototypes) = world.get_resource::<Prototypes>() else {
        return BTreeMap::new();
    };
    prototypes
        .ids("edgeSpreader")
        .filter_map(|id| Some((id.to_owned(), spreader_prototype(world, id)?.0)))
        .collect()
}

/// Клетка грида, где стоит сущность.
pub fn entity_tile(world: &World, entity: Entity) -> Option<(Entity, TileCoord)> {
    let transform = world.get::<Transform>(entity)?;
    let grid = transform.grid()?;
    // Привязанное к клетке — в осях своего грида.
    if !transform.anchored() {
        return None;
    }
    Some((
        grid,
        TileCoord::containing(transform.local_position(), transform.level()),
    ))
}

fn offset(tile: TileCoord, direction: u8) -> TileCoord {
    match direction {
        NORTH => TileCoord::new(tile.x, tile.y + 1, tile.z),
        SOUTH => TileCoord::new(tile.x, tile.y - 1, tile.z),
        EAST => TileCoord::new(tile.x + 1, tile.y, tile.z),
        _ => TileCoord::new(tile.x - 1, tile.y, tile.z),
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

fn anchored(world: &World, grid: Entity, tile: TileCoord) -> Vec<Entity> {
    world
        .get::<MapGrid>(grid)
        .map(|g| g.anchored_at(tile).to_vec())
        .unwrap_or_default()
}

/// Перекрывает ли сущность направление (кроме помеченных `SpreaderIgnore`).
fn blocks(world: &World, entity: Entity, direction: u8) -> bool {
    !world.has_tag(entity, IGNORED_TAG)
        && crate::atmos::entity_blocked_directions(world, entity) & direction != 0
}

/// Сосед через состыкованный шлюз: клетка шлюза пары на её гриде, направление своего шлюза
/// и направление шлюза пары.
fn docked_neighbor(world: &World, entity: Entity) -> Option<(Entity, TileCoord, u8, u8)> {
    use crate::atmos::grid::angle_direction;
    let other = world.get::<crate::docking::Docking>(entity)?.docked_with?;
    let ours = world.get::<Transform>(entity)?;
    let theirs = world.get::<Transform>(other)?;
    let grid = theirs.grid()?;
    world.get::<MapGrid>(grid)?;
    Some((
        grid,
        TileCoord::containing(theirs.local_position(), theirs.level()),
        angle_direction(ours.local_rotation()),
        angle_direction(theirs.local_rotation()),
    ))
}

/// Соседи (`GetNeighbors`): свободные клетки и растекатели того же вида.
pub fn get_neighbors(
    world: &mut World,
    uid: Entity,
    prototype: &str,
) -> (Vec<TileRef>, Vec<Entity>) {
    let mut free = Vec::new();
    let mut neighbors = Vec::new();
    let Some((_, prevent_space)) = spreader_prototype(world, prototype) else {
        return (free, neighbors);
    };
    let Some((grid, tile)) = entity_tile(world, uid) else {
        return (free, neighbors);
    };
    // Как в SS14: из перекрытий своей клетки берётся только первое направление первого
    // перекрывающего; состыкованные шлюзы до него дают соседей на гриде пары. Сосед — грид,
    // клетка, своё направление и направление со стороны соседа.
    let mut blocked = 0u8;
    let mut candidates: Vec<(Entity, TileCoord, u8, u8)> = Vec::new();
    for entity in anchored(world, grid, tile) {
        if let Some(neighbor) = docked_neighbor(world, entity) {
            candidates.push(neighbor);
        }
        if world.has_tag(entity, IGNORED_TAG) {
            continue;
        }
        let directions = crate::atmos::entity_blocked_directions(world, entity);
        if directions == 0 {
            continue;
        }
        if let Some(first) = [NORTH, EAST, SOUTH, WEST]
            .into_iter()
            .find(|d| directions & d != 0)
        {
            blocked |= first;
        }
        break;
    }
    candidates.extend([NORTH, SOUTH, EAST, WEST].map(|direction| {
        (
            grid,
            offset(tile, direction),
            direction,
            opposite(direction),
        )
    }));
    for (grid, position, direction, other_direction) in candidates {
        if blocked & direction != 0 {
            continue;
        }
        let Some(tile_value) = world.get::<MapGrid>(grid).map(|g| g.tile(position)) else {
            continue;
        };
        if tile_value.type_id == 0 {
            continue;
        }
        if prevent_space && crate::atmos::is_space_tile(world, tile_value.type_id) {
            continue;
        }
        let here = anchored(world, grid, position);
        if here.iter().any(|e| blocks(world, *e, other_direction)) {
            continue;
        }
        match here.into_iter().find(|e| {
            world
                .get::<EdgeSpreader>(*e)
                .is_some_and(|s| s.id == prototype)
        }) {
            Some(neighbor) => neighbors.push(neighbor),
            None => free.push(TileRef {
                grid,
                coord: position,
                tile: tile_value,
            }),
        }
    }
    (free, neighbors)
}

/// Разбудить растекателей своей клетки и соседних (`ActivateSpreadableNeighbors`).
pub fn activate_spreadable_neighbors(
    world: &mut World,
    origin: Entity,
    position: Option<(Entity, TileCoord)>,
) {
    let Some((grid, tile)) = position.or_else(|| entity_tile(world, origin)) else {
        return;
    };
    let mut tiles = vec![tile];
    tiles.extend([NORTH, SOUTH, EAST, WEST].map(|d| offset(tile, d)));
    for (index, at) in tiles.into_iter().enumerate() {
        for entity in anchored(world, grid, at) {
            if index == 0 && entity == origin {
                continue;
            }
            if world.get::<EdgeSpreader>(entity).is_some() && world.get_entity(entity).is_ok() {
                world.ensure_comp::<ActiveEdgeSpreader>(entity);
            }
        }
    }
}

fn update(world: &mut World) {
    let frame_time = world.resource::<GameTime>().frame_time();
    let base = prototype_updates(world);
    let mut grid_updates: BTreeMap<Entity, BTreeMap<String, i32>> = BTreeMap::new();
    let grids: Vec<Entity> = world
        .query_filtered::<Entity, bevy_ecs::query::With<MapGrid>>()
        .iter(world)
        .collect();
    for grid in grids {
        // `OnGridInit`: счётчик у каждого грида.
        if world.get::<SpreaderGrid>(grid).is_none() {
            world.entity_mut(grid).insert(SpreaderGrid {
                update_accumulator: SPREAD_COOLDOWN_SECONDS,
            });
        }
        let Some(mut counter) = world.get_mut::<SpreaderGrid>(grid) else {
            continue;
        };
        counter.update_accumulator -= frame_time;
        if counter.update_accumulator > 0.0 {
            continue;
        }
        counter.update_accumulator += SPREAD_COOLDOWN_SECONDS;
        grid_updates.insert(grid, base.clone());
    }
    if grid_updates.is_empty() {
        return;
    }
    let mut spreaders: Vec<Entity> = world
        .query_filtered::<Entity, bevy_ecs::query::With<ActiveEdgeSpreader>>()
        .iter(world)
        .collect();
    crate::random::shuffle(world, &mut spreaders);
    for uid in spreaders {
        // Растекатель мог исчезнуть от действий других.
        let Some(grid) = world.get::<Transform>(uid).map(Transform::grid) else {
            continue;
        };
        let Some(grid) = grid else {
            world.remove_comp::<ActiveEdgeSpreader>(uid);
            continue;
        };
        let Some(id) = world.get::<EdgeSpreader>(uid).map(|s| s.id.clone()) else {
            world.remove_comp::<ActiveEdgeSpreader>(uid);
            continue;
        };
        let Some(updates) = grid_updates.get(&grid).and_then(|u| u.get(&id)).copied() else {
            continue;
        };
        if updates < 1 {
            continue;
        }
        let (free, neighbors) = get_neighbors(world, uid, &id);
        let mut event = SpreadNeighbors {
            neighbor_free_tiles: free,
            neighbors,
            updates,
        };
        world.raise(uid, &mut event);
        if let Some(group) = grid_updates.get_mut(&grid) {
            if event.updates < 1 {
                group.remove(&id);
            } else {
                group.insert(id, event.updates);
            }
        }
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<EdgeSpreader>();
    world.register_data_component::<ActiveEdgeSpreader>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<crate::airtight::Airtight, AirtightChanged>(|world, entity, _| {
        activate_spreadable_neighbors(world, entity, None);
    });
    world.subscribe::<EdgeSpreader, EntityTerminating>(|world, entity, _| {
        activate_spreadable_neighbors(world, entity, None);
    });
    world.add_game_systems(Update, update);
}

#[cfg(test)]
mod tests;
