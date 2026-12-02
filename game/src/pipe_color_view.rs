//! Цвет трубы на клиенте: слой трубы получает цвет вида с прозрачностью самого слоя.
//! Образец — `PipeColorVisualizerSystem` клиента SS14 @ 2f4a2aad.

use astrocore_client::Sprite;
use astrocore_ecs::EventWorldExt;
use astrocore_net::{AppearanceChange, AppearanceWorldExt};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use crate::pipe_color::{PIPE_COLOR_VISUALS, PIPE_LAYER, PipeColorVisuals, visual_color};

fn on_appearance(world: &mut World, entity: Entity) {
    let Some(color) = world
        .appearance(entity, PIPE_COLOR_VISUALS)
        .and_then(visual_color)
    else {
        return;
    };
    let Some(mut sprite) = world.get::<Sprite>(entity).cloned() else {
        return;
    };
    let Some(layer) = sprite.layer_index(PIPE_LAYER) else {
        return;
    };
    let alpha = sprite.layers[layer].color.a;
    sprite.layers[layer].color = color.with_alpha(alpha);
    if let Some(mut current) = world.get_mut::<Sprite>(entity)
        && *current != sprite
    {
        *current = sprite;
    }
}

pub(crate) fn install(world: &mut World) {
    world.subscribe::<PipeColorVisuals, AppearanceChange>(|world, entity, _| {
        on_appearance(world, entity);
    });
}
