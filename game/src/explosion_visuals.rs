//! Вид взрыва на клиенте: огонь на клетках прошедших волн (в осях сущности вида — грида или
//! космоса опорного грида), рисунок по силе волны; свет вспышки у эпицентра, дальность и
//! яркость — число волн (`ExplosionLight`). Образец — `ExplosionOverlay` и
//! `ExplosionOverlaySystem` клиента SS14 @ 2f4a2aad.
//!
//! Нет пока: случайных кадров огня — кадры идут анимацией рисунка.

use std::collections::HashMap;

use astrocore_client::{DrawDepth, Sprite, SpriteLayer, draw_depth_named};
use astrocore_ecs::{GameWorldExt, LifecycleWorldExt, Update};
use astrocore_light::PointLight;
use astrocore_map::{EntityCoordinates, TileCoord, Transform, TransformWorldExt};
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;

use crate::explosion::{ExplosionFlash, ExplosionVisuals};

/// Местные сущности огня и света по сущностям вида: показано волн и сами сущности.
#[derive(Resource, Default)]
struct Fires(HashMap<Entity, (usize, Vec<Entity>)>);

/// Свет вспышки на карте вида (`OnExplosionInit`: сущность `ExplosionLight`).
fn spawn_flash(world: &mut World, visual: Entity, flash: &ExplosionFlash) -> Option<Entity> {
    let map = world.get::<Transform>(visual).and_then(Transform::map)?;
    let entity = world.spawn_uninitialized();
    world.entity_mut(entity).insert(Transform::default());
    world
        .set_coordinates(entity, EntityCoordinates::new(map, flash.position), None)
        .ok()?;
    world.entity_mut(entity).insert(PointLight {
        radius: flash.strength,
        energy: flash.strength,
        color: flash.color,
        ..PointLight::default()
    });
    world.initialize_and_start(entity, false);
    Some(entity)
}

/// Рисунок огня волны (`frameIndex`): номер состояния по силе, не больше числа состояний.
pub fn fire_state(intensity: f32, per_state: f32, states: u32) -> String {
    let index = ((intensity / per_state.max(0.001)) as u32).min(states.saturating_sub(1));
    (index + 1).to_string()
}

fn spawn_fire(
    world: &mut World,
    visual: Entity,
    cell: TileCoord,
    visuals: &ExplosionVisuals,
    state: String,
) -> Entity {
    let entity = world.spawn_uninitialized();
    world.entity_mut(entity).insert(Transform::default());
    let _ = world.set_coordinates(
        entity,
        EntityCoordinates::on_level(visual, cell.center(), cell.z),
        None,
    );
    let sprite = Sprite {
        layers: vec![SpriteLayer {
            sprite: Some(visuals.texture.clone()),
            state: Some(state),
            color: visuals.fire_color.unwrap_or_default(),
            shader: Some("unshaded".into()),
            ..SpriteLayer::default()
        }],
        drawdepth: draw_depth_named("Overlays").unwrap_or(DrawDepth(30)),
        no_rot: true,
        ..Sprite::default()
    };
    world.entity_mut(entity).insert(sprite);
    world.initialize_and_start(entity, false);
    entity
}

fn update(world: &mut World) {
    world.init_resource::<Fires>();
    let visuals: Vec<(Entity, ExplosionVisuals)> = world
        .query::<(Entity, &ExplosionVisuals)>()
        .iter(world)
        .map(|(e, v)| (e, v.clone()))
        .collect();
    let mut fires = std::mem::take(&mut world.resource_mut::<Fires>().0);
    // Вид исчез — огонь тоже.
    let gone: Vec<Entity> = fires
        .keys()
        .filter(|e| !visuals.iter().any(|(v, _)| v == *e))
        .copied()
        .collect();
    for visual in gone {
        if let Some((_, locals)) = fires.remove(&visual) {
            for local in locals {
                if world.get_entity(local).is_ok() {
                    world.delete_entity(local);
                }
            }
        }
    }
    for (visual, data) in visuals {
        let entry = match fires.entry(visual) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(slot) => {
                let flash = data
                    .flash
                    .as_ref()
                    .and_then(|flash| spawn_flash(world, visual, flash));
                slot.insert((0, flash.into_iter().collect()))
            }
        };
        let wanted = (data.progress as usize).min(data.tiles.len());
        for iteration in entry.0..wanted {
            let intensity = data.intensity.get(iteration).copied().unwrap_or(0.0);
            let state = fire_state(intensity, data.intensity_per_state, data.fire_states);
            for (x, y) in &data.tiles[iteration] {
                let cell = TileCoord::new(*x, *y, data.level);
                let fire = spawn_fire(world, visual, cell, &data, state.clone());
                entry.1.push(fire);
            }
        }
        entry.0 = entry.0.max(wanted);
    }
    world.resource_mut::<Fires>().0 = fires;
}

pub(crate) fn install(world: &mut World) {
    world.add_game_systems(Update, update);
}

#[cfg(test)]
mod tests {
    use super::fire_state;

    #[test]
    fn fire_state_grows_with_intensity_and_stops_at_the_last() {
        assert_eq!(fire_state(5.0, 12.0, 3), "1");
        assert_eq!(fire_state(13.0, 12.0, 3), "2");
        assert_eq!(fire_state(500.0, 12.0, 3), "3");
    }
}
