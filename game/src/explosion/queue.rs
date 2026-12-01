//! Очередь взрывов и взрывчатка: соседние взрывы одного вида сливаются. Образец —
//! `ExplosionSystem` (`QueueExplosion`, `TriggerExplosive`), `QueuedExplosion`
//! SS14 @ 2f4a2aad.

use std::collections::VecDeque;

use astrocore_ecs::LifecycleWorldExt;
use astrocore_map::{MapCoordinates, TransformWorldExt};
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;

use super::*;

/// Взрыв в очереди (`QueuedExplosion`).
#[derive(Debug, Clone)]
pub struct QueuedExplosion {
    pub epicenter: MapCoordinates,
    pub prototype_id: String,
    pub total_intensity: f32,
    pub slope: f32,
    pub max_tile_intensity: f32,
    pub tile_break_scale: f32,
    pub max_tile_break: i32,
    pub can_create_vacuum: bool,
    pub cause: Option<Entity>,
}

/// Очередь взрывов и идущий взрыв. Ресурс сервера.
#[derive(Resource, Debug, Default)]
pub struct Explosions {
    pub queue: VecDeque<QueuedExplosion>,
    pub active: Option<ActiveExplosion>,
}

// Очередь.

/// Поставить взрыв в очередь (`QueueExplosion`); соседние взрывы того же вида сливаются.
#[allow(clippy::too_many_arguments)]
pub fn queue_explosion(
    world: &mut World,
    epicenter: MapCoordinates,
    prototype_id: &str,
    total_intensity: f32,
    slope: f32,
    max_tile_intensity: f32,
    cause: Option<Entity>,
    tile_break_scale: f32,
    max_tile_break: i32,
    can_create_vacuum: bool,
) {
    if total_intensity <= 0.0 || slope <= 0.0 {
        return;
    }
    let Some(prototype) = explosion_prototype(world, prototype_id) else {
        return;
    };
    let mut explosions = world.get_resource_or_insert_with(Explosions::default);
    for queued in explosions.queue.iter_mut() {
        if queued.prototype_id != prototype_id || queued.epicenter.map != epicenter.map {
            continue;
        }
        if (queued.epicenter.position - epicenter.position).length()
            > prototype.max_combine_distance
        {
            continue;
        }
        queued.total_intensity += total_intensity;
        return;
    }
    explosions.queue.push_back(QueuedExplosion {
        epicenter,
        prototype_id: prototype_id.to_owned(),
        total_intensity,
        slope,
        max_tile_intensity,
        tile_break_scale,
        max_tile_break,
        can_create_vacuum,
        cause,
    });
}

/// Взорвать взрывчатку сущности (`TriggerExplosive`).
pub fn trigger_explosive(world: &mut World, entity: Entity, user: Option<Entity>) {
    trigger_explosive_with(world, entity, user, None);
}

/// Взорвать с другой общей силой (`TriggerExplosive(totalIntensity:)`): разрыв баллона.
pub fn trigger_explosive_with(
    world: &mut World,
    entity: Entity,
    user: Option<Entity>,
    total_intensity: Option<f32>,
) {
    let Some(mut explosive) = world.get::<Explosive>(entity).cloned() else {
        return;
    };
    if explosive.exploded {
        return;
    }
    if let Some(total) = total_intensity {
        explosive.total_intensity = total;
    }
    if let Some(mut component) = world.get_mut::<Explosive>(entity) {
        component.exploded = !explosive.repeatable;
    }
    let Some(at) = world.map_coordinates(entity) else {
        return;
    };
    queue_explosion(
        world,
        at,
        &explosive.explosion_type,
        explosive.total_intensity,
        explosive.intensity_slope,
        explosive.max_intensity,
        user.or(Some(entity)),
        explosive.tile_break_scale,
        explosive.max_tile_break,
        explosive.can_create_vacuum,
    );
    if explosive.delete_after_explosion.unwrap_or(true) {
        world.queue_delete(entity);
    }
}
