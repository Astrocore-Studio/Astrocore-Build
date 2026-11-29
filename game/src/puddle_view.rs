//! Вид лужи на клиенте: малая лужа — состояние `{база}a`, средняя — `{база}b`, обе без
//! сглаживания; большая сглаживается с соседями; цвет спрайта — цвет раствора. Образец —
//! `PuddleSystem.OnPuddleAppearance` клиента SS14 @ 2f4a2aad.

use astrocore_client::Sprite;
use astrocore_ecs::EventWorldExt;
use astrocore_math::Color;
use astrocore_net::{AppearanceChange, AppearanceValue, AppearanceWorldExt};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use crate::puddle::{
    LOW_THRESHOLD, MEDIUM_THRESHOLD, PUDDLE_CURRENT_VOLUME, PUDDLE_SOLUTION_COLOR, Puddle,
};

/// Ключ слоя лужи (`PuddleKey`).
const PUDDLE_KEY: &str = "direction";

fn update(world: &mut World, puddle: Entity) {
    let Some(state) = world.get::<Puddle>(puddle).map(|p| p.puddle_state.clone()) else {
        return;
    };
    let Some(mut sprite) = world.get::<Sprite>(puddle).cloned() else {
        return;
    };
    let volume = match world.appearance(puddle, PUDDLE_CURRENT_VOLUME) {
        Some(AppearanceValue::Float(v)) => *v,
        _ => 1.0,
    };
    let before = sprite.clone();
    let small = if volume < LOW_THRESHOLD {
        Some(format!("{state}a"))
    } else if volume < MEDIUM_THRESHOLD {
        Some(format!("{state}b"))
    } else {
        None
    };
    match &small {
        Some(layer_state) => {
            if let Some(index) = sprite.layer_index(PUDDLE_KEY) {
                sprite.layers[index].state = Some(layer_state.clone());
            }
            crate::smooth::set_enabled(world, puddle, false, false);
        }
        None => crate::smooth::set_enabled(world, puddle, true, true),
    }
    let color = match world.appearance(puddle, PUDDLE_SOLUTION_COLOR) {
        Some(AppearanceValue::Text(text)) => Color::parse(text).unwrap_or(sprite.color),
        _ => sprite.color,
    };
    sprite.color = color;
    if sprite != before
        && let Some(mut current) = world.get_mut::<Sprite>(puddle)
    {
        // Сглаживание могло поменять слои: берём их, меняем цвет и малое состояние.
        current.color = sprite.color;
        if let (Some(state), Some(index)) = (small, current.layer_index(PUDDLE_KEY)) {
            current.layers[index].state = Some(state);
        }
    }
}

pub(crate) fn install(world: &mut World) {
    world.subscribe::<Puddle, AppearanceChange>(|world, puddle, _| update(world, puddle));
}

#[cfg(test)]
mod tests {
    use astrocore_ecs::LifecycleWorldExt;

    use super::*;

    #[test]
    fn small_puddles_use_their_own_states_and_take_the_solution_color() {
        let mut world = crate::testing::world_with("");
        install(&mut world);
        let sprite: Sprite = astrocore_data::from_node(
            &astrocore_data::parse_yaml(
                "sprite: Fluids/puddle.rsi\nlayers:\n- state: splat0\n  map: [ direction ]\n",
            )
            .unwrap(),
        )
        .unwrap();
        let puddle = world.spawn_uninitialized();
        world.entity_mut(puddle).insert((
            sprite,
            Puddle::default(),
            astrocore_net::Appearance::default(),
        ));
        world.set_appearance(puddle, PUDDLE_CURRENT_VOLUME, 0.1f32);
        let state = |world: &World| world.get::<Sprite>(puddle).unwrap().layers[0].state.clone();
        assert_eq!(state(&world).as_deref(), Some("splata"));
        world.set_appearance(puddle, PUDDLE_CURRENT_VOLUME, 0.5f32);
        assert_eq!(state(&world).as_deref(), Some("splatb"));
        world.set_appearance(puddle, PUDDLE_SOLUTION_COLOR, "#FF0000B3");
        let color = world.get::<Sprite>(puddle).unwrap().color;
        assert!((color.r - 1.0).abs() < 1e-3 && color.g < 1e-3);
    }
}
