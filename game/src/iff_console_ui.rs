//! Окно консоли IFF на клиенте: «Показывать IFF» — «вкл» и «выкл»; нажатая — по нынешним
//! флагам грида, обе выключены, если консоль ничего не разрешает. Образец —
//! `IFFConsoleWindow`, `IFFConsoleBoundUserInterface` SS14 @ 2f4a2aad.
//!
//! Отличие: нажатая кнопка помечена цветом (у нас нет групп кнопок).

use astrocore_client::{UiAction, UiStyle, WindowKinds, spawn_button, spawn_label};
use astrocore_ui::{OpenUi, UiWorldExt};
use bevy::prelude::*;
use bevy_ecs::world::World as GameWorld;

use crate::examine::loc;
use crate::shuttles::iff::{
    IFF_CONSOLE_UI_KEY, IFF_CONSOLE_UI_KIND, IffConsoleUiState, IffShowIff, flags,
};

const PRESSED: Color = Color::srgba(0.20, 0.45, 0.25, 0.5);
const DISABLED: Color = Color::srgba(0.3, 0.3, 0.3, 0.5);

fn window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let state = ui.state::<IffConsoleUiState>().unwrap_or_default();
    let uid = ui.entity;
    spawn_label(
        commands,
        content,
        style,
        &loc(world, "iff-console-show-iff-label", &[]),
    );
    let enabled = state.allowed_flags & (flags::HIDE_LABEL | flags::HIDE) != 0;
    let hidden = state.flags & (flags::HIDE_LABEL | flags::HIDE) != 0;
    for (key, show) in [("iff-console-on", true), ("iff-console-off", false)] {
        let action = if enabled {
            UiAction::new(move |world| {
                world.send_ui_message(uid, IFF_CONSOLE_UI_KEY, &IffShowIff { show });
            })
        } else {
            UiAction::new(|_| {})
        };
        let button = spawn_button(commands, content, style, &loc(world, key, &[]), action);
        if !enabled {
            commands.entity(button).insert(BackgroundColor(DISABLED));
        } else if show != hidden {
            commands.entity(button).insert(BackgroundColor(PRESSED));
        }
    }
}

/// Окно консоли IFF.
pub struct IffConsoleUiPlugin;

impl Plugin for IffConsoleUiPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .resource_mut::<WindowKinds>()
            .register(IFF_CONSOLE_UI_KIND, window);
    }
}
