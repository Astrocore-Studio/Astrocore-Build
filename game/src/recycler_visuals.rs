//! Вид утилизатора на клиенте: состояние слоя `recycler-o{0|1|2}[bld]` — стоит, работает
//! (лента включена) или сломан, с кровью или без. Образец — `RecyclerVisualizerSystem`,
//! `RecyclerVisualsComponent` клиента SS14 @ 2f4a2aad.

use astrocore_client::Sprite;
use astrocore_ecs::EventWorldExt;
use astrocore_net::{AppearanceChange, AppearanceValue, AppearanceWorldExt};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use crate::conveyor::CONVEYOR_VISUALS;
use crate::material_reclaimer::{RecyclerVisuals, VISUALS_BLOODY, VISUALS_BROKEN};

/// Слой утилизатора (`RecyclerVisualLayers.Main`).
const MAIN_LAYER: &str = "enum.RecyclerVisualLayers.Main";

/// Состояние слоя по виду (`OnAppearanceChange`).
pub fn recycler_state(
    component: &RecyclerVisuals,
    running: bool,
    bloody: bool,
    broken: bool,
) -> String {
    let activity = if broken {
        2
    } else if running {
        1
    } else {
        0
    };
    let bloody_key = if bloody {
        component.bloody_key.as_str()
    } else {
        ""
    };
    format!("{}{activity}{bloody_key}", component.base_key)
}

fn on_appearance(world: &mut World, entity: Entity) {
    let Some(component) = world.get::<RecyclerVisuals>(entity).cloned() else {
        return;
    };
    let running = matches!(
        world.appearance(entity, CONVEYOR_VISUALS),
        Some(AppearanceValue::Text(state)) if state != "Off"
    );
    let flag = |key| {
        matches!(
            world.appearance(entity, key),
            Some(AppearanceValue::Bool(true))
        )
    };
    let state = recycler_state(
        &component,
        running,
        flag(VISUALS_BLOODY),
        flag(VISUALS_BROKEN),
    );
    let Some(mut sprite) = world.get::<Sprite>(entity).cloned() else {
        return;
    };
    let Some(layer) = sprite.layer_index(MAIN_LAYER) else {
        return;
    };
    sprite.layers[layer].state = Some(state);
    if let Some(mut current) = world.get_mut::<Sprite>(entity)
        && *current != sprite
    {
        *current = sprite;
    }
}

pub(crate) fn install(world: &mut World) {
    world.subscribe::<RecyclerVisuals, AppearanceChange>(|world, entity, _| {
        on_appearance(world, entity)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states_follow_running_broken_and_blood() {
        let c = RecyclerVisuals {
            bloody_key: "bld".into(),
            base_key: "recycler-o".into(),
        };
        assert_eq!(recycler_state(&c, false, false, false), "recycler-o0");
        assert_eq!(recycler_state(&c, true, true, false), "recycler-o1bld");
        assert_eq!(recycler_state(&c, true, false, true), "recycler-o2");
    }
}
