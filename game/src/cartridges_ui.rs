//! Фрагменты окон программ КПК на клиенте: заметки (список с «удалить», поле и «добавить»),
//! манифест экипажа (станция, строки «имя — должность»), список разыскиваемых (каждый
//! человек — сведения, статус и история), новости (заголовок, «◀ n/m ▶», переключатель
//! уведомлений, текст, время и автор). Образец — `NotekeeperUi`, `NotekeeperUiFragment`,
//! `CrewManifestUi`, `CrewManifestUiFragment`, `WantedListUi`, `WantedListUiFragment`,
//! `NewsReaderUi`, `NewsReaderUiFragment` клиента SS14 @ 2f4a2aad.
//!
//! Отличия: манифест — простым списком, без разбивки по отделам и значков должностей;
//! разыскиваемые — все сразу, без выбора человека из списка и без поиска; текст статьи —
//! без разметки.

use astrocore_client::{UiStyle, spawn_button, spawn_label};
use bevy::prelude::*;
use bevy_ecs::world::World as GameWorld;

use crate::cartridge_loader_ui::{FragmentContext, ProgramFragments};
use crate::cartridges::{
    CrewManifestUiState, NewsReaderUiAction, NewsReaderUiMessage, NewsReaderUiState,
    NotekeeperUiAction, NotekeeperUiMessage, NotekeeperUiState, WantedListUiState, WantedRecord,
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

/// Строки человека в списке разыскиваемых (`OnItemSelected`): имя, возраст, должность,
/// вид, пол, причина, статус, кто поставил, затем история «время — проступок — кто».
pub fn wanted_lines(world: &GameWorld, record: &WantedRecord) -> Vec<String> {
    use astrocore_loc::LocArg;
    let info = &record.target_info;
    let text = |key: &str, arg: &str, value: LocArg| {
        crate::examine::strip_markup(&loc(world, key, &[(arg, value)]))
    };
    let mut lines = vec![
        info.name.clone(),
        text(
            "wanted-list-age-label",
            "age",
            LocArg::from(i64::from(info.age)),
        ),
        text(
            "wanted-list-job-label",
            "job",
            LocArg::from(info.job_title.to_lowercase()),
        ),
        text(
            "wanted-list-species-label",
            "species",
            LocArg::from(info.species.to_lowercase()),
        ),
        text(
            "wanted-list-gender-label",
            "gender",
            LocArg::from(format!("{:?}", info.gender)),
        ),
        text(
            "wanted-list-reason-label",
            "reason",
            LocArg::from(
                record
                    .reason
                    .clone()
                    .unwrap_or_else(|| loc(world, "wanted-list-unknown-reason-label", &[])),
            ),
        ),
        text(
            "wanted-list-status-label",
            "status",
            LocArg::from(format!("{:?}", record.status).to_lowercase()),
        ),
        text(
            "wanted-list-initiator-label",
            "initiator",
            LocArg::from(
                record
                    .initiator
                    .clone()
                    .unwrap_or_else(|| loc(world, "wanted-list-unknown-initiator-label", &[])),
            ),
        ),
    ];
    for entry in &record.history {
        let total = entry.add_time.max(0.0) as u64;
        lines.push(format!(
            "{:02}:{:02}:{:02} — {} — {}",
            total / 3600,
            total / 60 % 60,
            total % 60,
            entry.crime,
            entry.initiator_name.clone().unwrap_or_else(|| loc(
                world,
                "wanted-list-unknown-initiator-label",
                &[]
            ))
        ));
    }
    lines
}

fn wanted_list(
    commands: &mut Commands,
    parent: Entity,
    context: &FragmentContext,
    world: &GameWorld,
    style: &UiStyle,
) {
    let state = context.state::<WantedListUiState>().unwrap_or_default();
    if state.records.is_empty() {
        spawn_label(
            commands,
            parent,
            style,
            &loc(world, "wanted-list-label-no-records", &[]),
        );
        return;
    }
    for record in &state.records {
        for line in wanted_lines(world, record) {
            spawn_label(commands, parent, style, &line);
        }
    }
}

/// Строки статьи (`UpdateState`, `UpdateEmptyState`): заголовок, номер, текст, время,
/// автор; без статей — «статей нет».
pub fn news_lines(world: &GameWorld, state: &NewsReaderUiState) -> Vec<String> {
    let NewsReaderUiState::Article {
        article,
        target_num,
        total_num,
        ..
    } = state
    else {
        return vec![loc(world, "news-read-ui-not-found-text", &[])];
    };
    let author = article
        .author
        .clone()
        .unwrap_or_else(|| loc(world, "news-read-ui-no-author", &[]));
    vec![
        article.title.clone(),
        format!("{target_num}/{total_num}"),
        crate::examine::strip_markup(&article.content),
        format!(
            "{} {}",
            loc(world, "news-read-ui-time-prefix-text", &[]),
            crate::news_writer_ui::share_time_text(article.share_time)
        ),
        crate::examine::strip_markup(&format!(
            "{} {author}",
            loc(world, "news-read-ui-author-prefix", &[])
        )),
    ]
}

fn news_reader(
    commands: &mut Commands,
    parent: Entity,
    context: &FragmentContext,
    world: &GameWorld,
    style: &UiStyle,
) {
    let Some(state) = context.state::<NewsReaderUiState>() else {
        return;
    };
    let notification_on = match &state {
        NewsReaderUiState::Article {
            notification_on, ..
        }
        | NewsReaderUiState::Empty { notification_on } => *notification_on,
    };
    let row = commands
        .spawn((
            ChildOf(parent),
            Node {
                column_gap: Val::Px(6.0),
                ..default()
            },
        ))
        .id();
    let button = |key: &str| loc(world, key, &[]);
    spawn_button(
        commands,
        row,
        style,
        &button("news-read-ui-prev-text"),
        context.send(NewsReaderUiMessage(NewsReaderUiAction::Prev)),
    );
    spawn_button(
        commands,
        row,
        style,
        &button("news-read-ui-next-text"),
        context.send(NewsReaderUiMessage(NewsReaderUiAction::Next)),
    );
    spawn_button(
        commands,
        row,
        style,
        &button(if notification_on {
            "news-read-ui-notification-on"
        } else {
            "news-read-ui-notification-off"
        }),
        context.send(NewsReaderUiMessage(NewsReaderUiAction::NotificationSwitch)),
    );
    for line in news_lines(world, &state) {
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
        fragments.register("WantedListUi", wanted_list);
        fragments.register("NewsReaderUi", news_reader);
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

    #[test]
    fn a_wanted_person_shows_details_then_history() {
        let world = GameWorld::new();
        let record = WantedRecord {
            target_info: crate::station_records::GeneralStationRecord {
                name: "Bob".into(),
                ..Default::default()
            },
            status: crate::criminal_records::SecurityStatus::Wanted,
            reason: None,
            initiator: None,
            history: vec![crate::criminal_records::CrimeHistory {
                add_time: 3725.0,
                crime: "theft".into(),
                initiator_name: Some("Sec".into()),
            }],
        };
        let lines = wanted_lines(&world, &record);
        assert_eq!(lines.len(), 9);
        assert_eq!(lines[0], "Bob");
        assert_eq!(lines[8], "01:02:05 — theft — Sec");
    }

    #[test]
    fn a_news_article_shows_number_time_and_author() {
        let world = GameWorld::new();
        let state = NewsReaderUiState::Article {
            article: crate::news::NewsArticle {
                title: "Hi".into(),
                content: "[bold]Text[/bold]".into(),
                author: None,
                share_time: std::time::Duration::from_secs(61),
            },
            target_num: 1,
            total_num: 2,
            notification_on: true,
        };
        let lines = news_lines(&world, &state);
        assert_eq!(lines[1], "1/2");
        assert_eq!(lines[2], "Text");
        assert_eq!(lines[3], "news-read-ui-time-prefix-text 00:01:01");
        let empty = NewsReaderUiState::Empty {
            notification_on: false,
        };
        assert_eq!(
            news_lines(&world, &empty),
            vec!["news-read-ui-not-found-text"]
        );
    }
}
