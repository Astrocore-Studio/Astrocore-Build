//! Появление в космосе у станции: при добавлении правила выбирается свободная точка на
//! окружности вокруг самого большого грида случайной станции; выбор антагонистов
//! получает её как место появления. Образец — `SpaceSpawnRule` SS14 @ 2f4a2aad.
//!
//! Как в SS14: попыток — `maxAttempts` дуг в случайном порядке; если все заняты гридами,
//! точка — на первой дуге; без подходящей станции правило сразу заканчивается.

use std::f32::consts::TAU;

use astrocore_ecs::EventWorldExt;
use astrocore_map::{EntityCoordinates, Map, MapCoordinates, MapWorldExt, TransformWorldExt};
use astrocore_math::{Angle, Box2, Vec2};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{SpaceSpawnRule, StationEventEligible};
use crate::antag_selection::AntagSelectLocation;
use crate::game_ticker::{GameRuleEvent, end_game_rule};
use crate::random::random;

/// Случайная станция с компонентом (`TryGetRandomStation<T>`).
pub fn random_station<T: bevy_ecs::component::Component>(world: &mut World) -> Option<Entity> {
    let stations: Vec<Entity> = crate::stations::stations(world)
        .into_iter()
        .filter(|s| world.get::<T>(*s).is_some())
        .collect();
    if stations.is_empty() {
        return None;
    }
    let index = random(world).range(0, stations.len() as i32) as usize;
    Some(stations[index])
}

/// Гриды карты, чьи границы задевают прямоугольник (`FindGridsIntersecting`, `approx`).
pub fn grids_intersecting(world: &mut World, map: Entity, area: Box2) -> Vec<Entity> {
    let grids: Vec<Entity> = world
        .get::<Map>(map)
        .map(|m| m.grids().to_vec())
        .unwrap_or_default();
    grids
        .into_iter()
        .filter(|grid| {
            crate::docking::grid_world_aabb(world, *grid).is_some_and(|b| b.intersects(&area))
        })
        .collect()
}

/// Выбрать точку появления (`SpaceSpawnRule.Added`).
fn added(world: &mut World, rule: Entity) {
    let Some(comp) = world.get::<SpaceSpawnRule>(rule).cloned() else {
        return;
    };
    let rule_name = astrocore_loc::EntityNameWorldExt::entity_name(world, rule);
    let Some(station) = random_station::<StationEventEligible>(world) else {
        eprintln!("нет подходящих станций для {rule_name}");
        end_game_rule(world, rule);
        return;
    };
    let grid = crate::emergency_shuttle::largest_grid(world, station);
    let Some((grid, aabb)) =
        grid.and_then(|g| Some((g, crate::docking::grid_local_aabb(world, g)?)))
    else {
        eprintln!("у станции нет гридов, {rule_name} без места");
        end_game_rule(world, rule);
        return;
    };
    let max_attempts = comp.max_attempts.max(1);
    let size = aabb.size().length() / 2.0;
    let distance = size + comp.spawn_distance;
    let angle_offset = random(world).next_angle();
    let arc_per_index = TAU / max_attempts as f32;
    let Some(center) = world.to_map_coordinates(EntityCoordinates {
        parent: grid,
        position: aabb.center(),
        z: 0,
    }) else {
        return;
    };
    let map = world.map_entity(center.map);
    let mut list: Vec<i32> = (0..max_attempts).collect();
    let clear = Vec2::splat(comp.clear_distance);
    let mut chosen = None;
    while !list.is_empty() {
        let index = random(world).range(0, list.len() as i32) as usize;
        let arc_index = list.swap_remove(index);
        let arc_angle = Angle(angle_offset + arc_per_index * arc_index as f32);
        let position = center.position + arc_angle.to_world_vec() * distance;
        let area = Box2::from_corners(position - clear, position + clear);
        if map.is_some_and(|m| !grids_intersecting(world, m, area).is_empty()) {
            continue;
        }
        chosen = Some(position);
        break;
    }
    let position = chosen.unwrap_or_else(|| {
        eprintln!("все {max_attempts} мест заняты для {rule_name}");
        center.position + Angle(angle_offset).to_world_vec() * distance
    });
    if let Some(mut c) = world.get_mut::<SpaceSpawnRule>(rule) {
        c.coords = Some(MapCoordinates {
            map: center.map,
            position,
            z: center.z,
        });
    }
}

pub(super) fn install(world: &mut World) {
    super::event::register_event_kind::<SpaceSpawnRule>(world);
    world.subscribe_broadcast::<GameRuleEvent>(|world, event| {
        if let GameRuleEvent::Added(rule) = *event {
            added(world, rule);
        }
    });
    world.subscribe::<SpaceSpawnRule, AntagSelectLocation>(|world, rule, event| {
        if let Some(coords) = world.get::<SpaceSpawnRule>(rule).and_then(|c| c.coords) {
            event.coordinates.push(coords);
        }
    });
}
