//! Ослепление на клиенте: после вспышки экран чёрный и проясняется к концу ослепления
//! (прозрачность `1 − t⁸`). Образец — `FlashSystem` и `FlashOverlay` клиента SS14 @ 2f4a2aad,
//! вариант с `accessibility.reduced_motion` (`DisableFlashEffect`): шейдера с «призраками»
//! снимка экрана нет.

use astrocore_client::Game;
use astrocore_net::{NetEvent, NetEventWorldExt};
use bevy::prelude::*;
use bevy_ecs::world::World as GameWorld;

use crate::flash::Flashed;

/// Идущее ослепление: сколько длится и сколько прошло. Ресурс мира клиента.
#[derive(bevy_ecs::resource::Resource, Debug, Default, Clone, Copy)]
struct Blinded {
    duration: f32,
    elapsed: f32,
}

/// Чёрный слой поверх экрана.
#[derive(Component)]
struct FlashLayer;

/// Прозрачность затемнения (`1 - percentComplete^8`).
pub fn flash_alpha(elapsed: f32, duration: f32) -> f32 {
    if duration <= 0.0 {
        return 0.0;
    }
    let percent = (elapsed / duration).clamp(0.0, 1.0);
    1.0 - percent.powf(8.0)
}

fn on_flashed(world: &mut GameWorld, event: &mut NetEvent<Flashed>) {
    world.insert_resource(Blinded {
        duration: event.event.duration,
        elapsed: 0.0,
    });
}

fn spawn_layer(mut commands: Commands) {
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            ..default()
        },
        BackgroundColor(Color::BLACK),
        GlobalZIndex(-5),
        Visibility::Hidden,
        FlashLayer,
    ));
}

fn update_layer(
    time: Res<Time>,
    mut game: ResMut<Game>,
    mut layer: Query<(&mut BackgroundColor, &mut Visibility), With<FlashLayer>>,
) {
    let world = &mut game.0;
    let alpha = match world.get_resource_mut::<Blinded>() {
        Some(mut blinded) => {
            blinded.elapsed += time.delta_secs();
            flash_alpha(blinded.elapsed, blinded.duration)
        }
        None => 0.0,
    };
    for (mut color, mut visibility) in &mut layer {
        *visibility = if alpha > 0.0 {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        color.0 = Color::srgba(0.0, 0.0, 0.0, alpha);
    }
}

/// Ослепление в мире клиента.
pub(crate) fn install(world: &mut GameWorld) {
    world.subscribe_net_event::<Flashed>(on_flashed);
}

/// Чёрный слой ослепления.
pub struct FlashViewPlugin;

impl Plugin for FlashViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_layer)
            .add_systems(Update, update_layer);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blindness_fades_out_at_the_end() {
        assert_eq!(flash_alpha(0.0, 5.0), 1.0);
        assert!(flash_alpha(2.5, 5.0) > 0.99);
        assert!(flash_alpha(4.5, 5.0) < 0.6);
        assert_eq!(flash_alpha(5.0, 5.0), 0.0);
    }
}
