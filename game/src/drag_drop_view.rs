//! Перетаскивание на клиенте: каждый кадр игре передаются точка курсора на экране и
//! сущности под ним, и перетаскивание начинается или кончается (`DragDropSystem.Update`
//! клиента SS14 @ 2f4a2aad).

use astrocore_client::{Game, Hovered};
use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use crate::drag_drop::{DragPointer, update_client};

fn sync_pointer(
    window: Option<Single<&Window, With<PrimaryWindow>>>,
    hovered: Res<Hovered>,
    mut game: ResMut<Game>,
) {
    let world = &mut game.0;
    let screen = window.and_then(|window| window.cursor_position());
    if let Some(mut pointer) = world.get_resource_mut::<DragPointer>() {
        pointer.screen = screen;
        if pointer.hovered != hovered.entities {
            pointer.hovered.clone_from(&hovered.entities);
        }
    }
    update_client(world);
}

/// Перетаскивание мышью.
pub struct DragDropViewPlugin;

impl Plugin for DragDropViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, sync_pointer);
    }
}
