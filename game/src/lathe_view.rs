//! Вид фабрикатора на клиенте: слой `LatheVisualLayers.IsRunning` — рисунок «печатает» или
//! «ждёт», слой питания виден только с питанием и тоже меняет рисунок. Образец — клиентский
//! `LatheSystem.OnAppearanceChange` SS14 @ 2f4a2aad.

use astrocore_client::Sprite;
use astrocore_ecs::EventWorldExt;
use astrocore_net::{AppearanceChange, AppearanceValue, AppearanceWorldExt};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use crate::lathe::{IS_RUNNING_VISUALS, Lathe, POWERED_LAYER, RUNNING_LAYER};
use crate::power::POWERED_VISUALS;

fn update(world: &mut World, entity: Entity) {
    let Some(lathe) = world.get::<Lathe>(entity).cloned() else {
        return;
    };
    let Some(mut sprite) = world.get::<Sprite>(entity).cloned() else {
        return;
    };
    let before = sprite.clone();
    let running = match world.appearance(entity, IS_RUNNING_VISUALS) {
        Some(AppearanceValue::Bool(running)) => Some(*running),
        _ => None,
    };
    if let Some(running) = running
        && let Some(index) = sprite.layer_index(RUNNING_LAYER)
        && let (Some(run), Some(idle)) = (&lathe.running_state, &lathe.idle_state)
    {
        sprite.layers[index].state = Some(if running { run } else { idle }.clone());
    }
    if let Some(AppearanceValue::Bool(powered)) = world.appearance(entity, POWERED_VISUALS)
        && let Some(index) = sprite.layer_index(POWERED_LAYER)
    {
        sprite.layers[index].visible = *powered;
        if let (Some(run), Some(idle)) = (&lathe.unlit_running_state, &lathe.unlit_idle_state) {
            let state = if running.unwrap_or(false) { run } else { idle };
            sprite.layers[index].state = Some(state.clone());
        }
    }
    if sprite != before
        && let Some(mut current) = world.get_mut::<Sprite>(entity)
    {
        *current = sprite;
    }
}

pub(crate) fn install(world: &mut World) {
    world.subscribe::<Lathe, AppearanceChange>(|world, entity, _| update(world, entity));
}
