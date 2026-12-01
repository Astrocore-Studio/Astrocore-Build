//! Вид взрыва для клиента: сущность с клетками по волнам и силой волн, ход волн.
//! Образец — `ExplosionSystem.Visuals` (`CreateExplosionVisualEntity`),
//! `ExplosionVisualsComponent` SS14 @ 2f4a2aad.

use std::collections::BTreeMap;

use astrocore_console::CVarDef;
use astrocore_ecs::LifecycleWorldExt;
use astrocore_map::TransformWorldExt;
use astrocore_math::Vec2;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use super::*;

/// Вид взрыва для клиента (`ExplosionVisualsComponent`): сущность-ребёнок грида или карты
/// взрыва в точке ноль; клетки в осях родителя по волнам, сила волн, рисунок огня и сколько
/// волн уже прошло (`ExplosionAppearanceData.Progress`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExplosionVisuals {
    pub level: i16,
    pub tiles: Vec<Vec<(i32, i32)>>,
    pub intensity: Vec<f32>,
    pub texture: String,
    pub intensity_per_state: f32,
    pub fire_states: u32,
    pub fire_color: Option<astrocore_math::Color>,
    pub progress: u32,
}

/// Сколько секунд вид взрыва держится после конца (`explosion.persistence`).
pub const PERSISTENCE: CVarDef<f32> = CVarDef::new(
    "explosion.persistence",
    1.0,
    SERVER,
    "Секунд держится вид взрыва.",
);

/// Сущность вида взрыва (`CreateExplosionVisualEntity`).
pub(super) fn spawn_visuals(
    world: &mut World,
    root: Entity,
    level: i16,
    prototype: &ExplosionPrototype,
    tiles: &BTreeMap<usize, Vec<(i32, i32)>>,
    intensity: &[f32],
) -> Option<Entity> {
    let mut by_iteration = vec![Vec::new(); intensity.len()];
    for (iteration, list) in tiles {
        if let Some(slot) = by_iteration.get_mut(*iteration) {
            slot.extend_from_slice(list);
        }
    }
    let entity = world.spawn_entity();
    world
        .set_coordinates(
            entity,
            astrocore_map::EntityCoordinates::on_level(root, Vec2::ZERO, 0),
            None,
        )
        .ok()?;
    world.entity_mut(entity).insert(ExplosionVisuals {
        level,
        tiles: by_iteration,
        intensity: intensity.to_vec(),
        texture: prototype.texture_path.clone(),
        intensity_per_state: prototype.intensity_per_state,
        fire_states: prototype.fire_states,
        fire_color: prototype.fire_color,
        progress: 1,
    });
    world.initialize_and_start(entity, true);
    // Вид виден всем, как бы далеко ни был (`AddGlobalOverride`).
    if let Some(mut overrides) = world.get_resource_mut::<astrocore_net::PvsOverrides>() {
        overrides.global.push(entity);
    }
    Some(entity)
}

pub(super) fn set_progress(world: &mut World, visual: Option<Entity>, progress: u32) {
    if let Some(visual) = visual
        && let Some(mut component) = world.get_mut::<ExplosionVisuals>(visual)
        && component.progress != progress
    {
        component.progress = progress;
    }
}
