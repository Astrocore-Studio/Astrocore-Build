//! Фрагменты окон программ КПК на клиенте: заметки (список с «удалить», поле и «добавить»)
//! и манифест экипажа (станция, строки «имя — должность»). Образец — `NotekeeperUi`,
//! `NotekeeperUiFragment`, `CrewManifestUi`, `CrewManifestUiFragment` клиента
//! SS14 @ 2f4a2aad.
//!
//! Отличие: манифест — простым списком, без разбивки по отделам и значков должностей.

use astrocore_client::{UiStyle, spawn_button, spawn_label};
use bevy::prelude::*;
use bevy_ecs::world::World as GameWorld;

use crate::cartridge_loader_ui::{FragmentContext, ProgramFragments};
use crate::cartridges::{
    CrewManifestUiState, NotekeeperUiAction, NotekeeperUiMessage, NotekeeperUiState,
};
use crate::examine::loc;

/// Поле новой заметки (окно КПК).
const NOTE_FIELD: &str = "NotekeeperUi";
const PDA_KIND: &str = "PdaBoundUserInterface";

fn notekeeper(
    commands: &mut Commands,
    parent: Entity,
    context: &FragmentContext,
    world: &GameWorld,
    style: &UiStyle,
) {
    let state = context.state::<NotekeeperUiState>().unwrap_or_default();
    for note in &state.notes {
        let row = commands
            .spawn((
                ChildOf(parent),
                Node {
                    column_gap: Val::Px(6.0),
                    ..default()
                },
            ))
            .id();
        spawn_label(commands, row, style, note);
        spawn_button(
            commands,
            row,
            style,
            "X",
            context.send(NotekeeperUiMessage {
                action: NotekeeperUiAction::Remove,
                note: note.clone(),
            }),
        );
    }
    crate::text_field_ui::spawn_text_field_in(
        commands, parent, world, style, NOTE_FIELD, PDA_KIND, "",
    );
    let (loader, key) = (context.loader, context.key.clone());
    spawn_button(
        commands,
        parent,
        style,
        "+",
        astrocore_client::UiAction::new(move |world| {
            let note = crate::text_field_ui::take_text(world, NOTE_FIELD);
            if note.trim().is_empty() {
                return;
            }
            astrocore_ui::UiWorldExt::send_ui_message(
                world,
                loader,
                &key,
                &NotekeeperUiMessage {
                    action: NotekeeperUiAction::Add,
                    note,
                },
            );
        }),
    );
}

/// Строки манифеста.
pub fn manifest_lines(state: &CrewManifestUiState) -> Vec<String> {
    state
        .entries
        .iter()
        .flat_map(|e| e.entries.iter())
        .map(|entry| format!("{} — {}", entry.name, entry.job_title))
        .collect()
}

fn crew_manifest(
    commands: &mut Commands,
    parent: Entity,
    context: &FragmentContext,
    world: &GameWorld,
    style: &UiStyle,
) {
    let Some(state) = context.state::<CrewManifestUiState>() else {
        return;
    };
    spawn_label(commands, parent, style, &state.station_name);
    if state.entries.as_ref().is_none_or(|e| e.entries.is_empty()) {
        spawn_label(
            commands,
            parent,
            style,
            &loc(world, "crew-manifest-no-valid-station", &[]),
        );
        return;
    }
    for line in manifest_lines(&state) {
        spawn_label(commands, parent, style, &line);
    }
}

/// Фрагменты программ КПК.
pub struct CartridgesUiPlugin;

impl Plugin for CartridgesUiPlugin {
    fn build(&self, app: &mut App) {
        let mut fragments = app
            .world_mut()
            .get_resource_or_insert_with(ProgramFragments::default);
        fragments.register("NotekeeperUi", notekeeper);
        fragments.register("CrewManifestUi", crew_manifest);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crew_manifest::{CrewManifestEntries, CrewManifestEntry};

    #[test]
    fn manifest_lines_are_name_and_job() {
        let state = CrewManifestUiState {
            station_name: "Station".into(),
            entries: Some(CrewManifestEntries {
                entries: vec![CrewManifestEntry {
                    name: "Urist".into(),
                    job_title: "Captain".into(),
                    job_icon: String::new(),
                    job_prototype: "Captain".into(),
                }],
            }),
        };
        assert_eq!(manifest_lines(&state), vec!["Urist — Captain".to_owned()]);
    }
}
