//! Выпад на клиенте: по событию сервера спрайт атакующего за 0.1 с дёргается на 0.15 тайла к
//! цели и возвращается. Образец — `MeleeWeaponSystem.DoLunge`, `GetLungeAnimation` клиента
//! SS14 @ 2f4a2aad.
//!
//! Нет пока следа оружия (взмах и укол — сущности `WeaponArcVisuals`).

use astrocore_client::{Game, Sprite};
use astrocore_math::Vec2;
use astrocore_net::{NetEntities, NetEvent, NetEventWorldExt};
use bevy::prelude::*;
use bevy_ecs::entity::Entity as GameEntity;
use bevy_ecs::world::World as GameWorld;

use crate::melee::MeleeLunge;

/// Длина выпада, секунды.
const LENGTH: f32 = 0.1;

/// Идущий выпад. Компонент мира клиента.
#[derive(bevy_ecs::component::Component, Debug, Clone, Copy)]
struct Lunge {
    direction: Vec2,
    base: Vec2,
    elapsed: f32,
}

fn on_lunge(world: &mut GameWorld, event: &mut NetEvent<MeleeLunge>) {
    let Some(entity) = world
        .get_resource::<NetEntities>()
        .and_then(|all| all.entity(event.event.entity))
    else {
        return;
    };
    let Some(offset) = world.get::<Sprite>(entity).map(|s| s.offset) else {
        return;
    };
    // Прежний выпад останавливается.
    let base = world.get::<Lunge>(entity).map_or(offset, |l| l.base);
    let direction = event.event.local_pos.normalize_or_zero();
    world.entity_mut(entity).insert(Lunge {
        direction,
        base,
        elapsed: 0.0,
    });
}

fn animate(time: Res<Time>, mut game: ResMut<Game>) {
    let world = &mut game.0;
    let dt = time.delta_secs();
    let lunges: Vec<(GameEntity, Lunge)> = world
        .query::<(GameEntity, &Lunge)>()
        .iter(world)
        .map(|(e, l)| (e, *l))
        .collect();
    for (entity, mut lunge) in lunges {
        lunge.elapsed += dt;
        // Ключи анимации: 0 → 0.15 за 0.04 с, обратно за 0.06 с.
        let peak = lunge.direction * 0.15;
        let offset = if lunge.elapsed >= LENGTH {
            world.entity_mut(entity).remove::<Lunge>();
            Vec2::ZERO
        } else if lunge.elapsed < LENGTH * 0.4 {
            peak * (lunge.elapsed / (LENGTH * 0.4))
        } else {
            peak * (1.0 - (lunge.elapsed - LENGTH * 0.4) / (LENGTH * 0.6))
        };
        if lunge.elapsed < LENGTH {
            world.entity_mut(entity).insert(lunge);
        }
        if let Some(mut sprite) = world.get_mut::<Sprite>(entity) {
            sprite.offset = lunge.base + offset;
        }
    }
}

/// Выпады в мире клиента.
pub(crate) fn install(world: &mut GameWorld) {
    world.subscribe_net_event::<MeleeLunge>(on_lunge);
}

/// Выпады.
pub struct MeleeViewPlugin;

impl Plugin for MeleeViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, animate);
    }
}
