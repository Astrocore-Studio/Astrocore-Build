//! Вид разлома карпов на клиенте: цвет рисунка и света по состоянию (заряжается — синий,
//! почти заряжен — фиолетовый, заряжен — золотой). Образец — `DragonSystem` клиента
//! SS14 @ 2f4a2aad.

use astrocore_client::Sprite;
use astrocore_ecs::EventWorldExt;
use astrocore_light::PointLight;
use astrocore_math::Color;
use astrocore_net::{AppearanceChange, AppearanceValue, AppearanceWorldExt};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use crate::dragon::{DragonRift, RIFT_STATE_VISUALS};

/// Цвета рисунка и света по состоянию (`OnRiftHandleState`).
pub fn rift_colors(state: &str) -> Option<(Color, Color)> {
    let (sprite, light) = match state {
        "Charging" => ("#569fff", "#366db5"),
        "AlmostFinished" => ("#cf4cff", "#9e2fc1"),
        "Finished" => ("#edbc36", "#cbaf20"),
        _ => return None,
    };
    Some((Color::from_hex(sprite)?, Color::from_hex(light)?))
}

fn on_appearance(world: &mut World, rift: Entity) {
    let Some(AppearanceValue::Text(state)) = world.appearance(rift, RIFT_STATE_VISUALS) else {
        return;
    };
    let Some((sprite_color, light_color)) = rift_colors(state) else {
        return;
    };
    if let Some(mut sprite) = world.get_mut::<Sprite>(rift)
        && let Some(layer) = sprite.layers.first_mut()
        && layer.color != sprite_color
    {
        layer.color = sprite_color;
    }
    if let Some(mut light) = world.get_mut::<PointLight>(rift)
        && light.color != light_color
    {
        light.color = light_color;
    }
}

pub(crate) fn install(world: &mut World) {
    world.subscribe::<DragonRift, AppearanceChange>(|world, rift, _| on_appearance(world, rift));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rift_colors_follow_state() {
        let (sprite, light) = rift_colors("AlmostFinished").unwrap();
        assert_eq!(sprite, Color::from_hex("#cf4cff").unwrap());
        assert_eq!(light, Color::from_hex("#9e2fc1").unwrap());
        assert!(rift_colors("Unknown").is_none());
    }
}
