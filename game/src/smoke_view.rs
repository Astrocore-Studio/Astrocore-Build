//! Вид дыма и пены на клиенте: цвет спрайта — цвет раствора облака. Образец —
//! `SmokeVisualizerSystem` клиента SS14 @ 2f4a2aad.

use astrocore_client::Sprite;
use astrocore_ecs::EventWorldExt;
use astrocore_math::Color;
use astrocore_net::{AppearanceChange, AppearanceValue, AppearanceWorldExt};
use bevy_ecs::world::World;

use crate::smoke::{SMOKE_COLOR, SmokeVisuals};

pub(crate) fn install(world: &mut World) {
    world.subscribe::<SmokeVisuals, AppearanceChange>(|world, entity, _| {
        let Some(AppearanceValue::Text(text)) = world.appearance(entity, SMOKE_COLOR).cloned()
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
