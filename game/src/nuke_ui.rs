//! Окно ядерной бомбы на клиенте: две строки состояния, клавиатура 1–9, «C», 0, «E» и
//! кнопки «извлечь», «закрепить», «взвести»/«разминировать». Образец — `NukeMenu`,
//! `NukeBoundUserInterface` клиента SS14 @ 2f4a2aad.
//!
//! Отличие: нажатая «закрепить» помечена цветом, выключенные кнопки — серым текстом (у нас
//! нет кнопок-переключателей и выключенных кнопок).

use astrocore_client::{UiAction, UiStyle, WindowKinds, spawn_button, spawn_label};
use astrocore_loc::LocArg;
use astrocore_ui::{OpenUi, UiWorldExt};
use bevy::prelude::*;
use bevy_ecs::world::World as GameWorld;

use crate::examine::loc;
use crate::item_slots::ItemSlotButtonPressed;
use crate::nuke::{
    NUKE_DISK_SLOT, NUKE_UI_KEY, NUKE_UI_KIND, NukeMessage, NukeStatus, NukeUiState,
};

const PRESSED: Color = Color::srgba(0.20, 0.45, 0.25, 0.5);
const DISABLED: Color = Color::srgb(0.45, 0.45, 0.5);

/// Набранный код звёздочками и пропусками (`VisualizeCode`).
pub fn visualize_code(length: usize, max: usize) -> String {
    format!(
        "{}{}",
        "*".repeat(length),
        "_".repeat(max.saturating_sub(length))
    )
}

/// Строки состояния и надпись кнопки взвода (`UpdateState`).
pub fn status_lines(world: &GameWorld, state: &NukeUiState) -> (String, String, String) {
    let text = |key: &str| loc(world, key, &[]);
    let time = |key: &str, value: i32| loc(world, key, &[("time", LocArg::from(i64::from(value)))]);
    let mut arm = text("nuke-user-interface-arm-button");
    let (first, second) = match state.status {
        NukeStatus::AwaitDisk => (
            text("nuke-user-interface-first-status-device-locked"),
            text("nuke-user-interface-second-status-await-disk"),
        ),
        NukeStatus::AwaitCode => (
            text("nuke-user-interface-first-status-input-code"),
            loc(
                world,
                "nuke-user-interface-second-status-current-code",
                &[(
                    "code",
                    LocArg::from(visualize_code(
                        state.entered_code_length,
                        state.max_code_length,
                    )),
                )],
            ),
        ),
        NukeStatus::AwaitArm => (
            text("nuke-user-interface-first-status-device-ready"),
            time(
                "nuke-user-interface-second-status-time",
                state.remaining_time,
            ),
        ),
        NukeStatus::Armed => {
            arm = text("nuke-user-interface-disarm-button");
            (
                text("nuke-user-interface-first-status-device-armed"),
                time(
                    "nuke-user-interface-second-status-time",
                    state.remaining_time,
                ),
            )
        }
        NukeStatus::Cooldown => (
            text("nuke-user-interface-first-status-device-cooldown"),
            time(
                "nuke-user-interface-second-status-cooldown-time",
                state.cooldown_time,
            ),
        ),
    };
    (first, second, arm)
}

/// Включены ли «извлечь», «закрепить» и «взвести».
pub fn buttons_enabled(state: &NukeUiState) -> (bool, bool, bool) {
    let armed = state.status == NukeStatus::Armed;
    (
        state.disk_inserted && !armed && state.is_anchored,
        !armed,
        state.allow_arm && state.is_anchored,
    )
}

fn row(commands: &mut Commands, parent: Entity) -> Entity {
    commands
        .spawn((
            ChildOf(parent),
            Node {
                column_gap: Val::Px(6.0),
                ..default()
            },
        ))
        .id()
}

fn button(
    commands: &mut Commands,
    parent: Entity,
    style: &UiStyle,
    text: &str,
    enabled: bool,
    action: UiAction,
) -> Entity {
    if enabled {
        spawn_button(commands, parent, style, text, action)
    } else {
        commands
            .spawn((ChildOf(parent), style.text(text, 14.0)))
            .insert(TextColor(DISABLED))
            .id()
    }
}

fn window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let state = ui.state::<NukeUiState>().unwrap_or_default();
    let entity = ui.entity;
    let send = |message: NukeMessage| {
        UiAction::new(move |world| world.send_ui_message(entity, NUKE_UI_KEY, &message))
    };
    let (first, second, arm) = status_lines(world, &state);
    spawn_label(commands, content, style, &first);
    spawn_label(commands, content, style, &second);
    // Клавиатура: 1–9, затем «C», 0, «E».
    let keys: [(&str, NukeMessage); 12] = [
        ("1", NukeMessage::Keypad(1)),
        ("2", NukeMessage::Keypad(2)),
        ("3", NukeMessage::Keypad(3)),
        ("4", NukeMessage::Keypad(4)),
        ("5", NukeMessage::Keypad(5)),
        ("6", NukeMessage::Keypad(6)),
        ("7", NukeMessage::Keypad(7)),
        ("8", NukeMessage::Keypad(8)),
        ("9", NukeMessage::Keypad(9)),
        ("C", NukeMessage::KeypadClear),
        ("0", NukeMessage::Keypad(0)),
        ("E", NukeMessage::KeypadEnter),
    ];
    for chunk in keys.chunks(3) {
        let line = row(commands, content);
        for (label, message) in chunk {
            spawn_button(commands, line, style, label, send(message.clone()));
        }
    }
    let (eject, anchor, arm_enabled) = buttons_enabled(&state);
    let line = row(commands, content);
    button(
        commands,
        line,
        style,
        &loc(world, "nuke-user-interface-eject-button", &[]),
        eject,
        UiAction::new(move |world| {
            world.send_ui_message(
                entity,
                NUKE_UI_KEY,
                &ItemSlotButtonPressed::new(NUKE_DISK_SLOT),
            );
        }),
    );
    let anchor_button = button(
        commands,
        line,
        style,
        &loc(world, "nuke-user-interface-anchor-button", &[]),
        anchor,
        send(NukeMessage::Anchor),
    );
    if anchor && state.is_anchored {
        commands
            .entity(anchor_button)
            .insert(BackgroundColor(PRESSED));
    }
    button(
        commands,
        line,
        style,
        &arm,
        arm_enabled,
        send(NukeMessage::Arm),
    );
}

/// Окно ядерной бомбы.
pub struct NukeUiPlugin;

impl Plugin for NukeUiPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .resource_mut::<WindowKinds>()
            .register(NUKE_UI_KIND, window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_is_stars_then_blanks() {
        assert_eq!(visualize_code(2, 6), "**____");
        assert_eq!(visualize_code(6, 6), "******");
    }

    #[test]
    fn armed_bomb_cannot_be_ejected_or_unanchored() {
        let mut state = NukeUiState {
            disk_inserted: true,
            is_anchored: true,
            allow_arm: true,
            status: NukeStatus::AwaitArm,
            ..NukeUiState::default()
        };
        assert_eq!(buttons_enabled(&state), (true, true, true));
        state.status = NukeStatus::Armed;
        assert_eq!(buttons_enabled(&state), (false, false, true));
        state.is_anchored = false;
        assert_eq!(buttons_enabled(&state), (false, false, false));
        let world = GameWorld::new();
        let (first, _, arm) = status_lines(&world, &state);
        assert_eq!(first, "nuke-user-interface-first-status-device-armed");
        assert_eq!(arm, "nuke-user-interface-disarm-button");
    }
}
