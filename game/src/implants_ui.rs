//! Окно выбора импланта для извлечения: список имплантов имплантера, выбранный
//! подсвечен. Образец — `DeimplantBoundUserInterface`, `DeimplantChoiceWindow` клиента
//! SS14 @ 2f4a2aad.
//!
//! Отличие: список кнопок вместо выпадающего списка.

use astrocore_client::{UiAction, UiStyle, WindowKinds, spawn_button, spawn_label};
use astrocore_loc::EntityNames;
use astrocore_ui::{OpenUi, UiWorldExt};
use bevy::prelude::*;
use bevy_ecs::world::World as GameWorld;

use crate::examine::loc;
use crate::implants::implanter::{DEIMPLANT_UI_KEY, DeimplantChangeVerbMessage, DeimplantUiState};

const SELECTED: Color = Color::srgba(0.20, 0.30, 0.45, 1.0);

/// Название прототипа импланта.
pub fn implant_name(world: &GameWorld, prototype: &str) -> String {
    world
        .get_resource::<EntityNames>()
        .and_then(|n| n.get(prototype)?.name.clone())
        .unwrap_or_else(|| prototype.to_owned())
}

fn window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let implanter = ui.entity;
    let state = ui.state::<DeimplantUiState>().unwrap_or_default();
    spawn_label(
        commands,
        content,
        style,
        &loc(world, "implanter-set-draw-window", &[]),
    );
    spawn_label(
        commands,
        content,
        style,
        &loc(world, "implanter-set-draw-info", &[]),
    );
    spawn_label(
        commands,
        content,
        style,
        &loc(world, "implanter-set-draw-type", &[]),
    );
    for implant in state.implants {
        let message = DeimplantChangeVerbMessage {
            implant: implant.clone(),
        };
        let button = spawn_button(
            commands,
            content,
            style,
            &implant_name(world, &implant),
            UiAction::new(move |world| {
                world.send_ui_message(implanter, DEIMPLANT_UI_KEY, &message);
            }),
        );
        if state.chosen.as_deref() == Some(implant.as_str()) {
            commands.entity(button).insert(BackgroundColor(SELECTED));
        }
    }
}

/// Окно выбора импланта.
pub struct ImplantsUiPlugin;

impl Plugin for ImplantsUiPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .resource_mut::<WindowKinds>()
            .register("DeimplantBoundUserInterface", window);
    }
}
