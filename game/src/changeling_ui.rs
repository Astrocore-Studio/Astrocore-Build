//! Окно выбора облика генокрада: личности кнопками (текущая подсвечена), ниже — выброс
//! личностей, если безопасных больше одной. Образец — `ChangelingTransformBoundUserInterface`
//! клиента SS14 @ 2f4a2aad.
//!
//! Отличие: список кнопок вместо кругового меню с картинками тел.

use astrocore_client::{UiAction, UiStyle, WindowKinds, spawn_button, spawn_label};
use astrocore_loc::LocArg;
use astrocore_ui::{OpenUi, UiWorldExt};
use bevy::prelude::*;
use bevy_ecs::world::World as GameWorld;

use crate::changeling::components::{
    ChangelingTransformIdentityDrop, ChangelingTransformIdentitySelect, ChangelingTransformUiState,
    TRANSFORM_UI_KEY, TRANSFORM_UI_KIND, TransformIdentityEntry,
};
use crate::examine::loc;

const SELECTED: Color = Color::srgba(0.20, 0.45, 0.25, 0.5);
const DISABLED: Color = Color::srgba(0.30, 0.32, 0.36, 0.5);

/// Подпись личности: имя и должность.
pub fn entry_label(world: &GameWorld, entry: &TransformIdentityEntry) -> String {
    let name = loc(
        world,
        "changeling-transform-bui-select-entity",
        &[("entity", LocArg::from(entry.name.clone()))],
    );
    match &entry.job {
        Some(job) => format!("{name} ({job})"),
        None => name,
    }
}

fn window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let ling = ui.entity;
    let state = ui.state::<ChangelingTransformUiState>().unwrap_or_default();
    for entry in &state.identities {
        let message = ChangelingTransformIdentitySelect {
            identity: entry.identity,
        };
        let button = spawn_button(
            commands,
            content,
            style,
            &entry_label(world, entry),
            UiAction::new(move |world| {
                world.send_ui_message(ling, TRANSFORM_UI_KEY, &message);
            }),
        );
        if entry.current {
            commands.entity(button).insert(BackgroundColor(SELECTED));
        }
    }
    if !state.can_drop {
        return;
    }
    spawn_label(
        commands,
        content,
        style,
        &loc(world, "changeling-transform-bui-drop-identity-menu", &[]),
    );
    for entry in &state.identities {
        let text = if entry.current {
            loc(
                world,
                "changeling-transform-bui-drop-identity-cannot-drop",
                &[],
            )
        } else {
            loc(
                world,
                "changeling-transform-bui-drop-identity-entity",
                &[("entity", LocArg::from(entry.name.clone()))],
            )
        };
        let message = ChangelingTransformIdentityDrop {
            identity: entry.identity,
        };
        let button = spawn_button(
            commands,
            content,
            style,
            &text,
            UiAction::new(move |world| {
                world.send_ui_message(ling, TRANSFORM_UI_KEY, &message);
            }),
        );
        if !entry.droppable {
            commands.entity(button).insert(BackgroundColor(DISABLED));
        }
    }
}

/// Окно выбора облика.
pub struct ChangelingUiPlugin;

impl Plugin for ChangelingUiPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .resource_mut::<WindowKinds>()
            .register(TRANSFORM_UI_KIND, window);
    }
}
