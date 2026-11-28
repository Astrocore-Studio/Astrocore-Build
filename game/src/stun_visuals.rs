//! Оглушение на клиенте: «звёздочки» над головой оглушённого (слой `StamCrit` по виду
//! `SeeingStars`) и «встать рывком» — правый щелчок по себе в режиме боя, когда сбит с ног.
//! Образец — `StunSystem` клиента SS14 @ 2f4a2aad.
//!
//! Нет пока анимации усталости (`GetFatigueAnimation`).

use astrocore_client::{Sprite, SpriteLayer};
use astrocore_ecs::EventWorldExt;
use astrocore_input::{BoundKeyState, InputWorldExt, functions};
use astrocore_math::Vec2;
use astrocore_net::{
    AppearanceChange, AppearanceValue, AppearanceWorldExt, NetEventWorldExt, StateApplied,
};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use crate::combat::CombatWorldExt;
use crate::stun::{ForceStandUp, KnockedDown, SEEING_STARS, StunVisuals};

/// Ключ слоя «звёздочек» (`StunVisualLayers.StamCrit`).
pub const STARS_LAYER: &str = "enum.StunVisualLayers.StamCrit";

/// Слой «звёздочек» на месте и виден по виду сущности (`OnComponentInit`,
/// `UpdateAppearance`).
fn update_stars(world: &mut World, entity: Entity) {
    let Some(visuals) = world.get::<StunVisuals>(entity).cloned() else {
        return;
    };
    let visible = matches!(
        world.appearance(entity, SEEING_STARS),
        Some(AppearanceValue::Bool(true))
    );
    let Some(mut sprite) = world.get::<Sprite>(entity).cloned() else {
        return;
    };
    let before = sprite.clone();
    let index = match sprite.layer_index(STARS_LAYER) {
        Some(index) => index,
        None => {
            sprite.layers.push(SpriteLayer {
                sprite: Some(visuals.stars_path.clone()),
                visible: false,
                offset: Vec2::new(0.0, 0.3125),
                map: vec![STARS_LAYER.to_owned()],
                ..SpriteLayer::default()
            });
            sprite.layers.len() - 1
        }
    };
    sprite.layers[index].visible = visible;
    sprite.layers[index].state = Some(visuals.state.clone());
    if sprite != before
        && let Some(mut current) = world.get_mut::<Sprite>(entity)
    {
        *current = sprite;
    }
}

/// Оглушение в мире клиента.
pub(crate) fn install(world: &mut World) {
    world.subscribe::<StunVisuals, AppearanceChange>(|world, entity, _| {
        update_stars(world, entity);
    });
    world.subscribe_broadcast::<StateApplied>(|world, _| {
        let missing: Vec<Entity> = world
            .query::<(Entity, &StunVisuals, &Sprite)>()
            .iter(world)
            .filter(|(_, _, sprite)| sprite.layer_index(STARS_LAYER).is_none())
            .map(|(e, _, _)| e)
            .collect();
        for entity in missing {
            update_stars(world, entity);
        }
    });
    // Правый щелчок по себе в бою, сбитым с ног, — встать рывком (`OnUseSecondary`).
    world.bind_input(functions::USE_SECONDARY, |world, args| {
        if args.state != BoundKeyState::Down {
            return false;
        }
        let Some(player) = args.player else {
            return false;
        };
        if args.target != Some(player)
            || world.get::<KnockedDown>(player).is_none()
            || !world.is_in_combat_mode(player)
        {
            return false;
        }
        world.send_net_event_to_server(&ForceStandUp);
        true
    });
}
