//! Вид камеры наблюдения на клиенте: состояние слоя камеры по её виду (включена, на неё
//! смотрят, выключена) из спрайтов компонента. Образец — `SurveillanceCameraVisualsSystem`,
//! `SurveillanceCameraVisualsComponent` клиента SS14 @ 2f4a2aad.

use astrocore_client::Sprite;
use astrocore_ecs::EventWorldExt;
use astrocore_net::{AppearanceChange, AppearanceValue, AppearanceWorldExt};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use crate::surveillance_camera::components::{
    SurveillanceCameraSprites, VISUALS_KEY, VISUALS_LAYER,
};

/// Состояние слоя по виду (`OnAppearanceChange`): вида нет в списке — не менять.
pub fn camera_state(component: &SurveillanceCameraSprites, visuals: &str) -> Option<String> {
    component.sprites.get(visuals).cloned()
}

fn on_appearance(world: &mut World, entity: Entity) {
    let Some(component) = world.get::<SurveillanceCameraSprites>(entity).cloned() else {
        return;
    };
    let Some(AppearanceValue::Text(visuals)) = world.appearance(entity, VISUALS_KEY).cloned()
    else {
        return;
    };
    let Some(state) = camera_state(&component, &visuals) else {
        return;
    };
    let Some(mut sprite) = world.get::<Sprite>(entity).cloned() else {
        return;
    };
    let Some(layer) = sprite.layer_index(VISUALS_LAYER) else {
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
    world.subscribe::<SurveillanceCameraSprites, AppearanceChange>(|world, entity, _| {
        on_appearance(world, entity);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layer_follows_the_camera_visuals() {
        let component = SurveillanceCameraSprites {
            sprites: [
                ("Active".to_owned(), "camera".to_owned()),
                ("InUse".to_owned(), "camera_in_use".to_owned()),
            ]
            .into_iter()
            .collect(),
        };
        assert_eq!(
            camera_state(&component, "InUse").as_deref(),
            Some("camera_in_use")
        );
        assert_eq!(camera_state(&component, "Disabled"), None);
    }
}
