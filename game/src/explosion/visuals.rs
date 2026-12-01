//! Вид взрыва для клиента: по сущности на каждый грид взрыва и на космос, с клетками по
//! волнам и силой волн; первая несёт свет вспышки. Образец — `ExplosionSystem.Visuals`
//! (`CreateExplosionVisualEntity`), `ExplosionVisualsComponent`, `ExplosionVisualsState`
//! SS14 @ 2f4a2aad.
//!
//! Отличие: вместо одной сущности со словарём клеток по гридам и матрицей космоса — по
//! сущности на грид (в начале грида) и на космос (в начале и повороте опорного грида):
//! клетки лежат в осях своей сущности.

use astrocore_console::CVarDef;
use astrocore_ecs::LifecycleWorldExt;
use astrocore_map::{EntityCoordinates, TransformWorldExt};
use astrocore_math::{Color, Vec2};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use super::processing::ExplosionData;
use super::tile_fill::ExplosionTiles;
use super::*;

/// Свет вспышки (`ExplosionLight`): у эпицентра на карте, дальность и яркость — число волн.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ExplosionFlash {
    pub position: Vec2,
    pub strength: f32,
    pub color: Color,
}

/// Вид взрыва для клиента (`ExplosionVisualsComponent`): клетки в осях этой сущности по
/// волнам, сила волн, рисунок огня, свет и сколько волн уже прошло
/// (`ExplosionAppearanceData.Progress`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExplosionVisuals {
    /// Этаж клеток в осях этой сущности.
    pub level: i16,
    pub tiles: Vec<Vec<(i32, i32)>>,
    pub intensity: Vec<f32>,
    pub texture: String,
    pub intensity_per_state: f32,
    pub fire_states: u32,
    pub fire_color: Option<Color>,
    pub progress: u32,
    /// Свет — только у первой сущности взрыва.
    pub flash: Option<ExplosionFlash>,
}

/// Сколько секунд вид взрыва держится после конца (`explosion.persistence`).
pub const PERSISTENCE: CVarDef<f32> = CVarDef::new(
    "explosion.persistence",
    1.0,
    SERVER,
    "Секунд держится вид взрыва.",
);

/// Сущности вида взрыва (`CreateExplosionVisualEntity`).
pub(super) fn spawn_visuals(
    world: &mut World,
    queued: &QueuedExplosion,
    prototype: &ExplosionPrototype,
    tiles: &ExplosionTiles,
    data: &[ExplosionData],
) -> Vec<Entity> {
    let mut visuals = Vec::new();
    for (index, data) in data.iter().enumerate() {
        let mut by_iteration = vec![Vec::new(); tiles.intensity.len()];
        for (iteration, list) in &data.tiles {
            if let Some(slot) = by_iteration.get_mut(*iteration) {
                slot.extend_from_slice(list);
            }
        }
        // Космос — в осях опорного грида на этаже взрыва, грид — в своём начале.
        let (coordinates, rotation, level) = if data.grid {
            (
                EntityCoordinates::on_level(data.root, Vec2::ZERO, 0),
                None,
                data.level,
            )
        } else {
            (
                EntityCoordinates::on_level(data.root, tiles.frame.position, tiles.level),
                Some(tiles.frame.rotation),
                0,
            )
        };
        let entity = world.spawn_entity();
        if world
            .set_coordinates(entity, coordinates, rotation)
            .is_err()
        {
            continue;
        }
        let flash = (index == 0).then_some(ExplosionFlash {
            position: queued.epicenter.position,
            strength: tiles.intensity.len() as f32,
            color: prototype.light_color,
        });
        world.entity_mut(entity).insert(ExplosionVisuals {
            level,
            tiles: by_iteration,
            intensity: tiles.intensity.clone(),
            texture: prototype.texture_path.clone(),
            intensity_per_state: prototype.intensity_per_state,
            fire_states: prototype.fire_states,
            fire_color: prototype.fire_color,
            progress: 1,
            flash,
        });
        world.initialize_and_start(entity, true);
        // Вид виден всем, как бы далеко ни был (`AddGlobalOverride`).
        if let Some(mut overrides) = world.get_resource_mut::<astrocore_net::PvsOverrides>() {
            overrides.global.push(entity);
        }
        visuals.push(entity);
    }
    visuals
}

pub(super) fn set_progress(world: &mut World, visuals: &[Entity], progress: u32) {
    for &visual in visuals {
        if let Some(mut component) = world.get_mut::<ExplosionVisuals>(visual)
            && component.progress != progress
        {
            component.progress = progress;
        }
    }
}
