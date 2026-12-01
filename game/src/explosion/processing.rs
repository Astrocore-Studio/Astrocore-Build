//! Обработка взрыва по тактам: урон и отбрасывание сущностей клеток, ломка пола; бюджет
//! клеток и времени за такт. Образец — `ExplosionSystem.Processing` (`Explosion`,
//! `ExplodeTile`, `ExplodeSpace`, `ProcessEntity`, `DamageFloorTile`), `ExplosionSystem`
//! (`Update`, `SpawnExplosion`) SS14 @ 2f4a2aad.

use std::collections::{BTreeMap, HashSet};
use std::time::Instant;

use astrocore_audio::AudioWorldExt;
use astrocore_console::ConfigWorldExt;
use astrocore_data::DataNode;
use astrocore_map::{ContainerWorldExt, MapGrid, TileCoord, Transform, TransformWorldExt};
use astrocore_math::{Box2, Vec2};
use astrocore_physics::{BodyType, Fixtures, Physics, PhysicsWorldExt, group_bits};
use astrocore_prototypes::Prototypes;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::*;
use crate::damage::{DamageSpecifier, Damageable, DamageableWorldExt};
use crate::destructible::is_destroyed;
use crate::random::random;

/// Идущий взрыв (`Explosion`).
#[derive(Debug)]
pub struct ActiveExplosion {
    pub prototype: ExplosionPrototype,
    pub queued: QueuedExplosion,
    /// Грид или карта, в клетках которого идёт взрыв.
    pub root: Entity,
    pub level: i16,
    pub tiles: BTreeMap<usize, Vec<(i32, i32)>>,
    pub iteration_intensity: Vec<f32>,
    pub area: usize,
    iteration: usize,
    position: usize,
    processed: HashSet<Entity>,
    /// Сущность вида взрыва.
    pub visual: Option<Entity>,
}

fn spawn_explosion(world: &mut World, queued: QueuedExplosion) -> Option<ActiveExplosion> {
    let prototype = explosion_prototype(world, &queued.prototype_id)?;
    let (root, level, area, iteration_intensity, tiles) = explosion_tiles(
        world,
        queued.epicenter,
        &queued.prototype_id,
        &prototype,
        queued.total_intensity,
        queued.slope,
        queued.max_tile_intensity,
    )?;
    let sound = if iteration_intensity.len() < prototype.small_sound_iteration_threshold {
        &prototype.small_sound
    } else {
        &prototype.sound
    };
    world.play_at(sound, queued.epicenter, None);
    let visual = spawn_visuals(world, root, level, &prototype, &tiles, &iteration_intensity);
    Some(ActiveExplosion {
        prototype,
        queued,
        root,
        level,
        tiles,
        iteration_intensity,
        area,
        iteration: 0,
        position: 0,
        processed: HashSet::new(),
        visual,
    })
}

// Обработка.

/// Сущности клетки (`GetEntitiesIntersecting` по деревьям поиска): закреплённые в клетке,
/// тела широкой фазы корня и тела карты над клеткой грида.
fn cell_entities(world: &World, root: Entity, level: i16, tile: (i32, i32)) -> Vec<Entity> {
    let bounds = Box2::from_corners(
        Vec2::new(tile.0 as f32, tile.1 as f32),
        Vec2::new(tile.0 as f32 + 1.0, tile.1 as f32 + 1.0),
    );
    let cell = TileCoord::new(tile.0, tile.1, level);
    let mut found = Vec::new();
    if let Some(grid) = world.get::<MapGrid>(root) {
        found.extend(grid.anchored_at(cell).iter().copied());
        if let (Some(placement), Some(map)) = (
            world.world_transform(root),
            world.get::<Transform>(root).and_then(Transform::map),
        ) {
            let center = placement.to_world(cell.center());
            found.extend(
                world
                    .entities_intersecting(
                        map,
                        level + placement.level,
                        Box2::centered(center, Vec2::ONE),
                    )
                    .into_iter()
                    .filter(|e| world.containing_container(*e).is_none()),
            );
        }
    }
    found.extend(
        world
            .entities_intersecting(root, level, bounds)
            .into_iter()
            .filter(|e| world.containing_container(*e).is_none()),
    );
    found.retain(|e| *e != root);
    found.sort();
    found.dedup();
    found
}

/// Твёрдая закреплённая преграда (`IsBlockingTurf`).
fn is_blocking_turf(world: &World, entity: Entity) -> bool {
    if is_destroyed(world, entity) {
        return false;
    }
    let impassable = group_bits("Impassable").unwrap_or(0);
    world.get::<Physics>(entity).is_some_and(|b| b.can_collide)
        && world.get::<Fixtures>(entity).is_some_and(|f| {
            f.fixtures
                .values()
                .any(|x| x.hard && x.layer.0 & impassable != 0)
        })
}

fn scaled(damage: &DamageSpecifier, factor: f32) -> DamageSpecifier {
    DamageSpecifier {
        types: damage
            .types
            .iter()
            .map(|(t, v)| (t.clone(), v.scale(factor)))
            .collect(),
    }
}

/// Урон и отбрасывание сущности (`ProcessEntity`).
fn process_entity(
    world: &mut World,
    entity: Entity,
    epicenter: Vec2,
    damage: Option<&DamageSpecifier>,
    throw_force: f32,
    prototype_id: &str,
    cause: Option<Entity>,
) {
    if let Some(damage) = damage
        && world.get::<Damageable>(entity).is_some()
    {
        let coefficient = world.get::<ExplosionResistance>(entity).map_or(1.0, |r| {
            r.damage_coefficient * r.modifiers.get(prototype_id).copied().unwrap_or(1.0)
        });
        let damage = scaled(damage, coefficient.max(0.0));
        world.change_damage(entity, &damage, false, true, cause);
    }
    if throw_force <= 0.0 || is_destroyed(world, entity) {
        return;
    }
    let anchored = world
        .get::<Transform>(entity)
        .is_some_and(Transform::anchored);
    let dynamic = world
        .get::<Physics>(entity)
        .is_some_and(|b| b.body_type == BodyType::Dynamic);
    if anchored || !dynamic {
        return;
    }
    let Some(position) = world.map_coordinates(entity).map(|p| p.position) else {
        return;
    };
    let mut direction = position - epicenter;
    if direction.length_squared() < 1e-6 {
        let angle = random(world).next_f32() * std::f32::consts::TAU;
        direction = Vec2::new(angle.cos(), angle.sin());
    }
    crate::throwing::try_throw(world, entity, direction, throw_force, None, false);
}

fn tile_flag(world: &World, id: &str, key: &str) -> bool {
    world
        .get_resource::<Prototypes>()
        .and_then(|p| p.resolved_node("tile", id))
        .and_then(|n| n.get(key).and_then(DataNode::as_str))
        .is_some_and(|v| v.eq_ignore_ascii_case("true"))
}

fn tile_name(world: &World, grid: Entity, cell: TileCoord) -> Option<String> {
    let tile = world.get::<MapGrid>(grid)?.tile(cell);
    if tile.is_empty() {
        return None;
    }
    world
        .get_resource::<astrocore_map::TileDefinitions>()?
        .get(tile.type_id)
        .map(|d| d.id.clone())
}

/// Сломать пол (`DamageFloorTile`): с вероятностью по силе снимать слой за слоем.
fn damage_floor_tile(
    world: &mut World,
    grid: Entity,
    cell: TileCoord,
    intensity: f32,
    active: &ActiveExplosion,
) {
    let Some(mut name) = tile_name(world, grid, cell) else {
        return;
    };
    if tile_flag(world, &name, "indestructible") {
        return;
    }
    let can_create_vacuum = active.queued.can_create_vacuum && world.cvar(&CAN_CREATE_VACUUM)
        || tile_flag(world, &name, "mapAtmosphere");
    let mut effective = intensity;
    let mut breaks = 0;
    while active.queued.max_tile_break > breaks {
        let chance = active.prototype.tile_break_chance(effective);
        if !random(world).prob(chance) {
            break;
        }
        breaks += 1;
        effective -= active.prototype.tile_break_reroll_reduction;
        // Следующий слой: из истории клетки или базовый тайл.
        let next = world
            .get::<crate::floor_tile::TileHistory>(grid)
            .and_then(|h| h.stacks.get(&cell).and_then(|s| s.last().cloned()))
            .or_else(|| crate::floor_tile::tile_def(world, &name).and_then(|d| d.base_turf));
        let Some(next) = next else {
            break;
        };
        let to_space =
            next == astrocore_map::SPACE_TILE || tile_flag(world, &next, "mapAtmosphere");
        if to_space && !can_create_vacuum {
            break;
        }
        if !crate::floor_tile::deconstruct_tile(world, grid, cell, false) {
            break;
        }
        name = next;
        if tile_flag(world, &name, "indestructible") || name == astrocore_map::SPACE_TILE {
            break;
        }
    }
}

/// Обработать клетку (`ExplodeTile`, `ExplodeSpace`).
fn explode_tile(
    world: &mut World,
    active: &mut ActiveExplosion,
    tile: (i32, i32),
    intensity: f32,
    throw_force: f32,
) {
    let damage = scaled(&active.prototype.damage_per_intensity, intensity);
    let epicenter = active.queued.epicenter.position;
    let cell = TileCoord::new(tile.0, tile.1, active.level);
    let on_floor = world
        .get::<MapGrid>(active.root)
        .is_some_and(|g| !g.tile(cell).is_empty());
    let entities: Vec<Entity> = cell_entities(world, active.root, active.level, tile)
        .into_iter()
        .filter(|e| active.processed.insert(*e))
        .collect();
    let mut blocked = false;
    for entity in &entities {
        let anchored = world
            .get::<Transform>(*entity)
            .is_some_and(Transform::anchored);
        if anchored {
            blocked |= is_blocking_turf(world, *entity);
        }
        process_entity(
            world,
            *entity,
            epicenter,
            Some(&damage),
            throw_force,
            &active.queued.prototype_id,
            active.queued.cause,
        );
    }
    if !on_floor {
        return;
    }
    if let Some(temperature) = active.prototype.temperature {
        crate::atmos::hotspot_expose_at(world, active.root, cell, temperature, intensity, true);
    }
    // Тела, которые ещё стоят после урона, решают, ломается ли пол.
    let still_blocked = blocked
        && entities.iter().any(|e| {
            world.get::<Transform>(*e).is_some_and(Transform::anchored)
                && is_blocking_turf(world, *e)
        });
    if !still_blocked {
        damage_floor_tile(
            world,
            active.root,
            cell,
            intensity * active.queued.tile_break_scale,
            active,
        );
    }
}

/// Обработать часть клеток (`Explosion.Process`). `true` — взрыв закончен.
fn process(
    world: &mut World,
    active: &mut ActiveExplosion,
    budget: usize,
    started: Instant,
    max_ms: f32,
) -> (usize, bool) {
    let throw_limit = world.cvar(&THROW_LIMIT).max(0) as usize;
    let mut processed = 0;
    loop {
        if processed >= budget
            || (processed % 10 == 0
                && started.elapsed().as_secs_f32() * 1000.0 > max_ms
                && processed > 0)
        {
            return (processed, false);
        }
        let length = active.tiles.get(&active.iteration).map_or(0, Vec::len);
        if active.position >= length {
            match active
                .tiles
                .keys()
                .find(|k| **k > active.iteration)
                .copied()
            {
                Some(next) => {
                    active.iteration = next;
                    active.position = 0;
                    continue;
                }
                None => return (processed, true),
            }
        }
        let iteration = active.iteration;
        let tile = active.tiles[&iteration][active.position];
        let intensity = active
            .iteration_intensity
            .get(iteration)
            .copied()
            .unwrap_or(0.0);
        // Отбрасывает весь небольшой взрыв или внешние шесть волн большого.
        let do_throw =
            active.area < throw_limit || iteration + 6 > active.iteration_intensity.len();
        let throw_force = if do_throw {
            10.0 * intensity.sqrt()
        } else {
            0.0
        };
        explode_tile(world, active, tile, intensity, throw_force);
        active.position += 1;
        processed += 1;
    }
}

/// Взрывы за такт (`Update`): из очереди по одному, не больше бюджета клеток и времени.
pub(super) fn update(world: &mut World) {
    let has_work = world
        .get_resource::<Explosions>()
        .is_some_and(|e| e.active.is_some() || !e.queue.is_empty());
    if !has_work {
        return;
    }
    let started = Instant::now();
    // Сети узлов не пересобираются, пока идёт взрыв (`explosion.node_sleep`).
    if world.cvar(&NODE_SLEEP)
        && let Some(mut groups) = world.get_resource_mut::<crate::node_container::NodeGroups>()
    {
        groups.pause_updating = true;
    }
    let max_ms = world.cvar(&MAX_TICK_TIME);
    let single_tick_limit = world.cvar(&SINGLE_TICK_AREA_LIMIT).max(0) as usize;
    let mut remaining = world.cvar(&TILES_PER_TICK).max(1) as usize;
    while remaining > 0 && started.elapsed().as_secs_f32() * 1000.0 < max_ms {
        let active = world.resource_mut::<Explosions>().active.take();
        let mut active = match active {
            Some(active) => active,
            None => {
                let Some(queued) = world.resource_mut::<Explosions>().queue.pop_front() else {
                    break;
                };
                let Some(spawned) = spawn_explosion(world, queued) else {
                    continue;
                };
                if spawned.area > single_tick_limit {
                    world.resource_mut::<Explosions>().active = Some(spawned);
                    break;
                }
                spawned
            }
        };
        let (processed, done) = process(world, &mut active, remaining, started, max_ms);
        remaining = remaining.saturating_sub(processed.max(1));
        if done {
            // Вид держится ещё немного и исчезает сам.
            set_progress(world, active.visual, u32::MAX);
            let lifetime = world.cvar(&PERSISTENCE);
            if let Some(visual) = active.visual {
                world
                    .entity_mut(visual)
                    .insert(crate::projectiles::TimedDespawn { lifetime });
            }
        } else {
            set_progress(world, active.visual, active.iteration as u32 + 1);
            world.resource_mut::<Explosions>().active = Some(active);
        }
    }
    let idle = world
        .get_resource::<Explosions>()
        .is_some_and(|e| e.active.is_none() && e.queue.is_empty());
    if idle && let Some(mut groups) = world.get_resource_mut::<crate::node_container::NodeGroups>()
    {
        groups.pause_updating = false;
    }
}
