//! Вид облачка распылителя на клиенте: цвет спрайта — цвет раствора. Образец —
//! `VaporVisualizerSystem` клиента SS14 @ 2f4a2aad.
//!
//! Нет пока: проигрывания состояния `chempuff` заново при появлении (оно и так показано).

use astrocore_client::Sprite;
use astrocore_ecs::EventWorldExt;
use astrocore_math::Color;
use astrocore_net::{AppearanceChange, AppearanceValue, AppearanceWorldExt};
use bevy_ecs::world::World;

use crate::vapor::{VAPOR_COLOR, VaporVisuals};

pub(crate) fn install(world: &mut World) {
    world.subscribe::<VaporVisuals, AppearanceChange>(|world, entity, _| {
        let Some(AppearanceValue::Text(text)) = world.appearance(entity, VAPOR_COLOR).cloned()
        else {
            return;
        };
        let Some(color) = Color::parse(&text) else {
            return;
        };
        if let Some(mut sprite) = world.get_mut::<Sprite>(entity)
            && sprite.color != color
        {
            sprite.color = color;
        }
    });
}
