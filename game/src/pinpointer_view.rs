//! Стрелка пинпоинтера на клиенте: каждый кадр слой экрана поворачивается на угол до цели
//! с поправкой на поворот камеры; на месте цели — прямо. Образец — `PinpointerSystem`
//! клиента SS14 @ 2f4a2aad.

use astrocore_client::{Eye, Game, Sprite};
use astrocore_math::Angle;
use bevy::prelude::*;
use bevy_ecs::entity::Entity;

use crate::pinpointer::{Distance, Pinpointer, SCREEN_LAYER};

/// Поворот слоя экрана: к цели, на месте или без цели — прямо.
pub fn screen_rotation(pinpointer: &Pinpointer, eye_rotation: Angle) -> Angle {
    match pinpointer.distance_to_target {
        Distance::Close | Distance::Medium | Distance::Far => pinpointer.arrow_angle + eye_rotation,
        Distance::Reached | Distance::Unknown => Angle::ZERO,
    }
}

fn rotate_arrows(eye: Res<Eye>, mut game: ResMut<Game>) {
    let world = &mut game.0;
    let pinpointers: Vec<(Entity, Pinpointer)> = world
        .query::<(Entity, &Pinpointer)>()
        .iter(world)
        .filter(|(_, p)| p.has_target())
        .map(|(e, p)| (e, p.clone()))
        .collect();
    for (entity, pinpointer) in pinpointers {
        let rotation = screen_rotation(&pinpointer, eye.rotation);
        let Some(mut sprite) = world.get_mut::<Sprite>(entity) else {
            continue;
        };
        let Some(index) = sprite.layer_index(SCREEN_LAYER) else {
            continue;
        };
        if sprite.layers[index].rotation != rotation {
            sprite.layers[index].rotation = rotation;
        }
    }
}

/// Стрелки пинпоинтеров.
pub struct PinpointerViewPlugin;

impl Plugin for PinpointerViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, rotate_arrows);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_arrow_turns_with_the_camera_until_the_target_is_reached() {
        let mut pinpointer: Pinpointer =
            astrocore_data::from_node(&astrocore_data::parse_yaml("{}").unwrap()).unwrap();
        pinpointer.arrow_angle = Angle(1.0);
        pinpointer.distance_to_target = Distance::Far;
        assert_eq!(screen_rotation(&pinpointer, Angle(0.5)), Angle(1.5));
        pinpointer.distance_to_target = Distance::Reached;
        assert_eq!(screen_rotation(&pinpointer, Angle(0.5)), Angle::ZERO);
    }
}
