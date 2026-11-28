//! Дрожь на клиенте: спрайт дрожащего каждые `1/частота` секунды плавно сдвигается в
//! случайную сторону от исходного положения; дрожь кончилась — спрайт на месте. Образец —
//! `JitteringSystem` клиента SS14 @ 2f4a2aad (анимация смещения спрайта).

use astrocore_client::{Game, Sprite};
use astrocore_math::Vec2;
use bevy::prelude::*;
use bevy_ecs::entity::Entity as GameEntity;

use crate::jittering::Jittering;
use crate::random::GameRandom;

/// Ход анимации дрожи. Компонент мира клиента.
#[derive(bevy_ecs::component::Component, Debug, Clone, Copy)]
struct JitterAnimation {
    start_offset: Vec2,
    last_jitter: Vec2,
    from: Vec2,
    to: Vec2,
    elapsed: f32,
    length: f32,
}

/// Новый сдвиг (`GetAnimation`).
fn next_jitter(rng: &mut GameRandom, jittering: &Jittering, last: Vec2) -> (Vec2, f32) {
    let amplitude = (jittering.amplitude / 100.0 + 1.0).min(4.0) / 10.0;
    let mut range = |min: f32, max: f32| min + (max - min) * rng.next_f32();
    let mut offset = Vec2::new(
        range(amplitude / 4.0, amplitude),
        range(amplitude / 4.0, amplitude / 3.0),
    );
    if rng.prob(0.5) {
        offset.x = -offset.x;
    }
    if rng.prob(0.5) {
        offset.y = -offset.y;
    }
    // Как в SS14: переворот, если совпал знак хотя бы по одной оси.
    if offset.x.signum() == last.x.signum() || offset.y.signum() == last.y.signum() {
        if rng.prob(0.5) {
            offset.x = -offset.x;
        } else {
            offset.y = -offset.y;
        }
    }
    let length = if jittering.frequency > 0.0 {
        1.0 / jittering.frequency
    } else {
        0.0
    };
    (offset, length)
}

fn animate(time: Res<Time>, mut game: ResMut<Game>) {
    let world = &mut game.0;
    let dt = time.delta_secs();
    let shaking: Vec<(GameEntity, Jittering)> = world
        .query::<(GameEntity, &Jittering, &Sprite)>()
        .iter(world)
        .map(|(e, j, _)| (e, *j))
        .collect();
    for (entity, jittering) in shaking {
        let Some(offset) = world.get::<Sprite>(entity).map(|s| s.offset) else {
            continue;
        };
        let mut animation =
            world
                .get::<JitterAnimation>(entity)
                .copied()
                .unwrap_or(JitterAnimation {
                    start_offset: offset,
                    last_jitter: Vec2::ZERO,
                    from: offset,
                    to: offset,
                    elapsed: 0.0,
                    length: 0.0,
                });
        animation.elapsed += dt;
        if animation.elapsed >= animation.length {
            let rng = &mut *world.get_resource_or_insert_with(GameRandom::default);
            let (jitter, length) = next_jitter(rng, &jittering, animation.last_jitter);
            animation.from = offset;
            animation.to = animation.start_offset + jitter;
            animation.last_jitter = jitter;
            animation.elapsed = 0.0;
            animation.length = length;
        }
        let t = if animation.length > 0.0 {
            (animation.elapsed / animation.length).min(1.0)
        } else {
            1.0
        };
        let current = animation.from.lerp(animation.to, t);
        world.entity_mut(entity).insert(animation);
        if let Some(mut sprite) = world.get_mut::<Sprite>(entity)
            && sprite.offset != current
        {
            sprite.offset = current;
        }
    }
    let stopped: Vec<(GameEntity, Vec2)> = world
        .query_filtered::<(GameEntity, &JitterAnimation), bevy_ecs::query::Without<Jittering>>()
        .iter(world)
        .map(|(e, a)| (e, a.start_offset))
        .collect();
    for (entity, start) in stopped {
        world.entity_mut(entity).remove::<JitterAnimation>();
        if let Some(mut sprite) = world.get_mut::<Sprite>(entity) {
            sprite.offset = start;
        }
    }
}

/// Дрожь спрайтов.
pub struct JitterViewPlugin;

impl Plugin for JitterViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, animate);
    }
}
