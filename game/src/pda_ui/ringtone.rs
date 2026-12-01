//! Окно звонка КПК: шесть нот мелодии, «проверить» (недоступна, пока мелодия играет) и
//! «задать». Образец — `RingtoneMenu`, `RingerBoundUserInterface` клиента SS14 @ 2f4a2aad.
//!
//! Отличие: ноту не вводят текстом, а листают кнопками «‹» и «›» по всем двенадцати нотам;
//! поля обновляются с сервера при каждом новом состоянии.

use astrocore_client::{UiAction, UiStyle, spawn_button, spawn_label};
use astrocore_ui::{OpenUi, OpenUis, UiWorldExt};
use bevy::prelude::*;
use bevy_ecs::entity::Entity as GameEntity;
use bevy_ecs::world::World as GameWorld;

use crate::examine::loc;
use crate::pda::ringer::{
    Note, RINGER_UI_KEY, RINGTONE_LENGTH, RingerPlayRingtoneMessage, RingerSetRingtoneMessage,
    RingerUiState,
};

/// Набираемая мелодия. Ресурс мира клиента.
#[derive(bevy_ecs::resource::Resource, Debug, Clone, Default, PartialEq)]
pub struct RingtoneEdit {
    pub ringer: Option<GameEntity>,
    /// Мелодия с сервера, на которой начат набор.
    pub base: Vec<Note>,
    pub notes: Vec<Note>,
}

/// Соседняя нота по кругу.
pub fn step_note(note: Note, forward: bool) -> Note {
    let index = Note::ALL.iter().position(|n| *n == note).unwrap_or(0);
    let len = Note::ALL.len();
    let next = if forward {
        (index + 1) % len
    } else {
        (index + len - 1) % len
    };
    Note::ALL[next]
}

/// Ноты в окне: набранные, если набор начат на этой же мелодии с сервера, иначе с
/// сервера (`Update`).
pub fn shown_notes(
    edit: Option<&RingtoneEdit>,
    ringer: GameEntity,
    state: &RingerUiState,
) -> Vec<Note> {
    let mut notes = match edit {
        Some(e) if e.ringer == Some(ringer) && e.base == state.ringtone => e.notes.clone(),
        _ => state.ringtone.clone(),
    };
    notes.resize(RINGTONE_LENGTH, Note::A);
    notes
}

fn change_note(world: &mut GameWorld, ringer: GameEntity, index: usize, forward: bool) {
    let state = world
        .get_resource::<OpenUis>()
        .and_then(|o| {
            o.list
                .iter()
                .find(|u| u.entity == ringer && u.key == RINGER_UI_KEY)
                .and_then(|u| u.state::<RingerUiState>())
        })
        .unwrap_or_default();
    let notes = shown_notes(world.get_resource::<RingtoneEdit>(), ringer, &state);
    let mut edit = RingtoneEdit {
        ringer: Some(ringer),
        base: state.ringtone.clone(),
        notes,
    };
    edit.notes[index] = step_note(edit.notes[index], forward);
    world.insert_resource(edit);
    if let Some(mut open) = world.get_resource_mut::<OpenUis>() {
        open.revision += 1;
    }
}

pub(super) fn window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let ringer = ui.entity;
    let state = ui.state::<RingerUiState>().unwrap_or_default();
    let notes = shown_notes(world.get_resource::<RingtoneEdit>(), ringer, &state);
    spawn_label(
        commands,
        content,
        style,
        &loc(world, "comp-ringer-ui-menu-title", &[]),
    );
    let row = commands
        .spawn((
            ChildOf(content),
            Node {
                column_gap: Val::Px(6.0),
                ..default()
            },
        ))
        .id();
    for (index, note) in notes.iter().enumerate() {
        let column = commands
            .spawn((
                ChildOf(row),
                Node {
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ))
            .id();
        spawn_button(
            commands,
            column,
            style,
            "›",
            UiAction::new(move |world| change_note(world, ringer, index, true)),
        );
        spawn_label(commands, column, style, &note.label());
        spawn_button(
            commands,
            column,
            style,
            "‹",
            UiAction::new(move |world| change_note(world, ringer, index, false)),
        );
    }
    let buttons = commands
        .spawn((
            ChildOf(content),
            Node {
                column_gap: Val::Px(6.0),
                ..default()
            },
        ))
        .id();
    let test = loc(world, "comp-ringer-ui-test-ringtone-button", &[]);
    if state.active {
        super::disabled_button(commands, buttons, style, &test);
    } else {
        spawn_button(
            commands,
            buttons,
            style,
            &test,
            UiAction::new(move |world| {
                world.send_ui_message(ringer, RINGER_UI_KEY, &RingerPlayRingtoneMessage);
            }),
        );
    }
    let message = RingerSetRingtoneMessage { ringtone: notes };
    spawn_button(
        commands,
        buttons,
        style,
        &loc(world, "comp-ringer-ui-set-ringtone-button", &[]),
        UiAction::new(move |world| world.send_ui_message(ringer, RINGER_UI_KEY, &message)),
    );
}
