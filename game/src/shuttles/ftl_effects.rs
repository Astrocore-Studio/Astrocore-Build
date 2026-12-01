//! Что прыжок делает с окружением: сбивает с ног непристёгнутых на гриде (стоящих над
//! космосом ещё и отбрасывает от центра масс), оставляет на месте сущности с `NoFtl` и
//! раздавливает всё, что стоит в космосе под прибывшим гридом (тела разрываются). Образец —
//! `DoTheDinosaur`, `KnockOverKids`, `TossIfSpaced`, `LeaveNoFTLBehind`, `Smimsh` в
//! `ShuttleSystem.FasterThanLight` SS14 @ 2f4a2aad.
//!
//! Как в SS14: сбивает только прямых детей грида с `Buckle`; отбрасывает на 10 со скоростью
//! 50; разорванное тело не трогает свои же ошмётки.
//! Отличие: раздавливается то, что стоит прямо на карте в рамке занятых тайлов каждого чанка
//! с запасом 0,2 (в SS14 — по фикстурам-многоугольникам чанков), на уровне этого чанка.
//! Нет пока: освобождения тайлов биомов (`ShuttleFlattenEvent`), записи в журнал
//! администратора.

use std::collections::HashSet;
use std::time::Duration;

use astrocore_ecs::LifecycleWorldExt;
use astrocore_map::{EntityCoordinates, Map, MapGrid, TileCoord, Transform, TransformWorldExt};
use astrocore_math::{Angle, Box2, Vec2};
use astrocore_physics::Physics;
use bevy_ecs::entity::Entity;
use bevy_ecs::hierarchy::Children;
use bevy_ecs::world::World;

use super::ftl::{FtlSmashImmune, HYPERSPACE_KNOCKDOWN_TIME, NoFtl};
use crate::docking::Placement;
use astrocore_console::ConfigWorldExt;

/// Сбить с ног всех непристёгнутых на гриде (`DoTheDinosaur`).
pub fn do_the_dinosaur(world: &mut World, grid: Entity) {
    // Прямые дети грида (`KnockOverKids`).
    let to_knock: Vec<Entity> = world
        .get::<Children>(grid)
        .map(|children| children.iter().copied().collect::<Vec<Entity>>())
        .unwrap_or_default()
        .into_iter()
        .filter(|child| {
            world.get::<crate::buckle::Buckle>(*child).is_some()
                && !crate::buckle::is_buckled(world, *child)
        })
        .collect();
    let Some(local_center) = world.get::<Physics>(grid).map(|body| body.local_center) else {
        return;
    };
    let time = Duration::from_secs_f32(world.cvar(&HYPERSPACE_KNOCKDOWN_TIME).max(0.0));
    let has_grid = world.get::<MapGrid>(grid).is_some();
    for child in to_knock {
        crate::stun::try_update_paralyze_duration(world, child, Some(time), true);
        if has_grid {
            toss_if_spaced(world, grid, local_center, child);
        }
    }
}

/// Стоящего над космосом отбросить от центра грида (`TossIfSpaced`).
fn toss_if_spaced(world: &mut World, grid: Entity, local_center: Vec2, tossed: Entity) {
    let Some(transform) = world.get::<Transform>(tossed) else {
        return;
    };
    let local = transform.local_position();
    let cell = TileCoord::containing(local, transform.level());
    if !crate::turf::is_space_at(world, grid, cell) {
        return;
    }
    let direction = local - local_center;
    if direction == Vec2::ZERO {
        return;
    }
    crate::throwing::try_throw(
        world,
        tossed,
        direction.normalize() * 10.0,
        50.0,
        None,
        false,
    );
}

/// Сущности с `NoFtl` на гриде и их мировые положения — запомнить до переноса.
pub fn collect_no_ftl(world: &mut World, grid: Entity) -> Vec<(Entity, Vec2, Angle)> {
    let entities: Vec<Entity> = world
        .query_filtered::<(Entity, &Transform), bevy_ecs::query::With<NoFtl>>()
        .iter(world)
        .filter(|(_, transform)| transform.grid() == Some(grid))
        .map(|(entity, _)| entity)
        .collect();
    entities
        .into_iter()
        .filter_map(|entity| {
            let at = world.world_transform(entity)?;
            Some((entity, at.position, at.rotation))
        })
        .collect()
}

/// Вернуть сущности с `NoFtl` на старую карту, где они стояли (`LeaveNoFTLBehind`).
pub fn leave_no_ftl_behind(
    world: &mut World,
    old_map: Option<Entity>,
    left: Vec<(Entity, Vec2, Angle)>,
) {
    let Some(old_map) = old_map else {
        return;
    };
    for (entity, position, rotation) in left {
        let _ = world.set_coordinates(
            entity,
            EntityCoordinates::new(old_map, position),
            Some(rotation),
        );
    }
}

/// Рамки занятых тайлов каждого чанка грида на карте с запасом 0,2 и их уровни.
fn chunk_boxes(world: &World, grid: Entity, placement: Placement) -> Vec<(Box2, i16)> {
    let Some(map_grid) = world.get::<MapGrid>(grid) else {
        return Vec::new();
    };
    let grid_level = world.get::<Transform>(grid).map_or(0, Transform::level);
    map_grid
        .chunks()
        .filter_map(|(position, chunk)| {
            let local = chunk
                .tiles()
                .iter()
                .enumerate()
                .filter(|(_, tile)| !tile.is_empty())
                .map(|(index, _)| {
                    let cell = position.tile(index);
                    Box2::new(
                        cell.x as f32,
                        cell.y as f32,
                        (cell.x + 1) as f32,
                        (cell.y + 1) as f32,
                    )
                })
                .reduce(|a, b| a.union(&b))?;
            Some((
                placement.transform_box(local).enlarged(0.2),
                grid_level + position.z,
            ))
        })
        .collect()
}

/// Раздавить всё в космосе под гридом (`Smimsh`): тела разорвать, остальное удалить.
pub fn smimsh(world: &mut World, grid: Entity) {
    let Some(map) = world.get::<Transform>(grid).and_then(Transform::map) else {
        return;
    };
    let Some(at) = world.world_transform(grid) else {
        return;
    };
    let boxes = chunk_boxes(
        world,
        grid,
        Placement {
            position: at.position,
            rotation: at.rotation,
        },
    );
    let mut immune: HashSet<Entity> = HashSet::new();
    for (area, level) in boxes {
        let hits: Vec<Entity> = world
            .query::<(Entity, &Transform)>()
            .iter(world)
            .filter(|(entity, transform)| {
                *entity != grid
                    && world.parent(*entity) == Some(map)
                    && transform.level() == level
                    && area.contains(transform.local_position())
            })
            .map(|(entity, _)| entity)
            .collect();
        for entity in hits {
            if immune.contains(&entity)
                || world.get_entity(entity).is_err()
                || world.get::<MapGrid>(entity).is_some()
                || world.get::<Map>(entity).is_some()
                || world.get::<FtlSmashImmune>(entity).is_some()
            {
                continue;
            }
            if world.get::<crate::body::Body>(entity).is_some() {
                immune.extend(crate::gibbing::gib(world, entity, true));
                continue;
            }
            world.queue_delete(entity);
            immune.insert(entity);
        }
    }
}
