use bevy_ecs::world::World as GameWorld;

use super::menu::{home_lines, station_time_text};
use super::ringtone::{RingtoneEdit, shown_notes, step_note};
use crate::pda::ringer::{Note, RingerUiState};
use crate::pda::system::{PdaIdInfoText, PdaUpdateState};
use crate::testing::world_with;

#[test]
fn home_page_lines_follow_ss14() {
    let world: GameWorld = world_with("");
    let mut state = PdaUpdateState {
        pda_owner_info: PdaIdInfoText {
            actual_owner_name: Some("Urist".into()),
            id_owner: Some("Urist".into()),
            ..PdaIdInfoText::default()
        },
        ..PdaUpdateState::default()
    };
    let lines = home_lines(&world, &state, 3725.0);
    assert_eq!(lines[0], "comp-pda-ui-owner");
    assert_eq!(lines[1], "comp-pda-ui");
    assert_eq!(lines[2], "comp-pda-ui-station");
    assert_eq!(lines.len(), 6);
    state.pda_owner_info = PdaIdInfoText::default();
    let lines = home_lines(&world, &state, 0.0);
    assert_eq!(lines[0], "comp-pda-ui-blank");
    assert_eq!(station_time_text(3725.0), "01:02:05");
}

#[test]
fn ringtone_editing_steps_and_resets_on_new_state() {
    assert_eq!(step_note(Note::Gsharp, true), Note::A);
    assert_eq!(step_note(Note::A, false), Note::Gsharp);
    let mut world: GameWorld = world_with("");
    let ringer = world.spawn_empty().id();
    let state = RingerUiState {
        ringtone: vec![Note::C; 6],
        active: false,
    };
    assert_eq!(shown_notes(None, ringer, &state), vec![Note::C; 6]);
    let edit = RingtoneEdit {
        ringer: Some(ringer),
        base: vec![Note::C; 6],
        notes: vec![Note::D; 6],
    };
    assert_eq!(shown_notes(Some(&edit), ringer, &state), vec![Note::D; 6]);
    // Сервер прислал другую мелодию — набор сброшен.
    let changed = RingerUiState {
        ringtone: vec![Note::E; 6],
        active: false,
    };
    assert_eq!(shown_notes(Some(&edit), ringer, &changed), vec![Note::E; 6]);
}
