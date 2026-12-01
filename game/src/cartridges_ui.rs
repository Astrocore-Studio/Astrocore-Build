//! Фрагменты окон программ КПК на клиенте: заметки (список с «удалить», поле и «добавить»),
//! манифест экипажа (станция, строки «имя — должность»), список разыскиваемых (каждый
//! человек — сведения, статус и история), новости (заголовок, «◀ n/m ▶», переключатель
//! уведомлений, текст, время и автор), NanoTask (задачи по важности, «изменить»,
//! «сделано», редактор задачи), NetProbe (таблица устройств), LogProbe (устройство, журнал,
//! «напечатать»). Образец — `NotekeeperUi`, `NotekeeperUiFragment`,
//! `CrewManifestUi`, `CrewManifestUiFragment`, `WantedListUi`, `WantedListUiFragment`,
//! `NewsReaderUi`, `NewsReaderUiFragment`, `NanoTaskUi`, `NanoTaskUiFragment`,
//! `NanoTaskItemControl`, `NanoTaskItemPopup`, `NetProbeUi`, `NetProbeUiFragment`,
//! `LogProbeUi`, `LogProbeUiFragment` клиента SS14 @ 2f4a2aad.
//!
//! Отличия: манифест — простым списком, без разбивки по отделам и значков должностей;
//! разыскиваемые — все сразу, без выбора человека из списка и без поиска; текст статьи —
//! без разметки; редактор задачи — часть окна КПК, а не отдельное окно; важность — ряд
//! кнопок, выбранная подсвечена.

use astrocore_client::{UiStyle, spawn_button, spawn_label};
use bevy::prelude::*;
use bevy_ecs::world::World as GameWorld;

use crate::cartridge_loader_ui::{FragmentContext, ProgramFragments};
use crate::cartridges::{
    CrewManifestUiState, LogProbePrintMessage, LogProbeUiState, NanoTaskItem, NanoTaskItemAndId,
    NanoTaskPriority, NanoTaskUiMessage, NanoTaskUiState, NetProbeUiState, NewsReaderUiAction,
    NewsReaderUiMessage, NewsReaderUiState, NotekeeperUiAction, NotekeeperUiMessage,
    NotekeeperUiState, WantedListUiState, WantedRecord,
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

/// Поля редактора задачи.
const TASK_DESCRIPTION: &str = "NanoTaskDescription";
const TASK_REQUESTER: &str = "NanoTaskRequester";
const SELECTED: Color = Color::srgb(0.25, 0.45, 0.7);

/// Открытый редактор задачи (`NanoTaskItemPopup`): какую задачу правит и выбранная
/// важность. Ресурс мира клиента.
#[derive(bevy_ecs::resource::Resource, Debug, Clone, Copy, Default)]
pub struct NanoTaskEditor {
    pub editing: Option<i32>,
    pub priority: NanoTaskPriority,
}

/// Задача из полей редактора (`MakeItem`): поля обрезаются до предела.
pub fn make_task(description: &str, requester: &str, priority: NanoTaskPriority) -> NanoTaskItem {
    let cut = |text: &str| {
        text.chars()
            .take(crate::cartridges::nano_task::MAXIMUM_STRING_LENGTH)
            .collect()
    };
    NanoTaskItem {
        description: cut(description),
        task_is_for: cut(requester),
        is_task_done: false,
        priority,
    }
}

/// Задачи важности по порядку и заголовок раздела с их числом (`UpdateState`).
pub fn task_sections(
    world: &GameWorld,
    tasks: &[NanoTaskItemAndId],
) -> Vec<(String, Vec<NanoTaskItemAndId>)> {
    use astrocore_loc::LocArg;
    [
        (
            NanoTaskPriority::High,
            "nano-task-ui-heading-high-priority-tasks",
        ),
        (
            NanoTaskPriority::Medium,
            "nano-task-ui-heading-medium-priority-tasks",
        ),
        (
            NanoTaskPriority::Low,
            "nano-task-ui-heading-low-priority-tasks",
        ),
    ]
    .into_iter()
    .map(|(priority, key)| {
        let list: Vec<NanoTaskItemAndId> = tasks
            .iter()
            .filter(|t| t.data.priority == priority)
            .cloned()
            .collect();
        let heading = loc(world, key, &[("amount", LocArg::from(list.len() as i64))]);
        (heading, list)
    })
    .collect()
}

/// Открыть редактор с задачей или пустым (`ResetInputs`, `SetEditingTaskId`).
fn open_task_editor(world: &mut GameWorld, task: Option<NanoTaskItemAndId>) {
    let (description, requester, priority) = task.as_ref().map_or(
        (String::new(), String::new(), NanoTaskPriority::Medium),
        |t| {
            (
                t.data.description.clone(),
                t.data.task_is_for.clone(),
                t.data.priority,
            )
        },
    );
    crate::text_field_ui::set_text(world, TASK_DESCRIPTION, &description);
    crate::text_field_ui::set_text(world, TASK_REQUESTER, &requester);
    world.insert_resource(NanoTaskEditor {
        editing: task.map(|t| t.id),
        priority,
    });
    if let Some(mut open) = world.get_resource_mut::<astrocore_ui::OpenUis>() {
        open.revision += 1;
    }
}

fn close_task_editor(world: &mut GameWorld) {
    world.remove_resource::<NanoTaskEditor>();
    crate::text_field_ui::take_text(world, TASK_DESCRIPTION);
    crate::text_field_ui::take_text(world, TASK_REQUESTER);
    if let Some(mut open) = world.get_resource_mut::<astrocore_ui::OpenUis>() {
        open.revision += 1;
    }
}

/// Задача из редактора.
fn editor_task(world: &GameWorld) -> NanoTaskItem {
    let priority = world
        .get_resource::<NanoTaskEditor>()
        .map(|e| e.priority)
        .unwrap_or_default();
    make_task(
        &crate::text_field_ui::field(world, TASK_DESCRIPTION).text,
        &crate::text_field_ui::field(world, TASK_REQUESTER).text,
        priority,
    )
}

fn task_editor(
    commands: &mut Commands,
    parent: Entity,
    context: &FragmentContext,
    world: &GameWorld,
    style: &UiStyle,
    editor: NanoTaskEditor,
) {
    let text = |key: &str| loc(world, key, &[]);
    spawn_label(commands, parent, style, &text("nano-task-ui-item-title"));
    let row = |commands: &mut Commands| {
        commands
            .spawn((
                ChildOf(parent),
                Node {
                    column_gap: Val::Px(6.0),
                    ..default()
                },
            ))
            .id()
    };
    let priorities = row(commands);
    for (priority, key) in [
        (NanoTaskPriority::Low, "nano-task-ui-priority-low"),
        (NanoTaskPriority::Medium, "nano-task-ui-priority-medium"),
        (NanoTaskPriority::High, "nano-task-ui-priority-high"),
    ] {
        let button = spawn_button(
            commands,
            priorities,
            style,
            &text(key),
            astrocore_client::UiAction::new(move |world| {
                if let Some(mut editor) = world.get_resource_mut::<NanoTaskEditor>() {
                    editor.priority = priority;
                }
                if let Some(mut open) = world.get_resource_mut::<astrocore_ui::OpenUis>() {
                    open.revision += 1;
                }
            }),
        );
        if editor.priority == priority {
            commands.entity(button).insert(BackgroundColor(SELECTED));
        }
    }
    spawn_label(
        commands,
        parent,
        style,
        &text("nano-task-ui-description-label"),
    );
    crate::text_field_ui::spawn_text_field_in(
        commands,
        parent,
        world,
        style,
        TASK_DESCRIPTION,
        PDA_KIND,
        &text("nano-task-ui-description-placeholder"),
    );
    spawn_label(
        commands,
        parent,
        style,
        &text("nano-task-ui-requester-label"),
    );
    crate::text_field_ui::spawn_text_field_in(
        commands,
        parent,
        world,
        style,
        TASK_REQUESTER,
        PDA_KIND,
        &text("nano-task-ui-requester-placeholder"),
    );
    let buttons = row(commands);
    let send = |message_of: fn(&GameWorld, Option<i32>) -> Option<NanoTaskUiMessage>,
                close: bool| {
        let (loader, key) = (context.loader, context.key.clone());
        astrocore_client::UiAction::new(move |world| {
            let editing = world
                .get_resource::<NanoTaskEditor>()
                .and_then(|e| e.editing);
            if let Some(message) = message_of(world, editing) {
                astrocore_ui::UiWorldExt::send_ui_message(world, loader, &key, &message);
            }
            if close {
                close_task_editor(world);
            }
        })
    };
    spawn_button(
        commands,
        buttons,
        style,
        &text("nano-task-ui-cancel"),
        astrocore_client::UiAction::new(close_task_editor),
    );
    spawn_button(
        commands,
        buttons,
        style,
        &text("nano-task-ui-print"),
        send(
            |world, _| Some(NanoTaskUiMessage::PrintTask(editor_task(world))),
            false,
        ),
    );
    if editor.editing.is_some() {
        spawn_button(
            commands,
            buttons,
            style,
            &text("nano-task-ui-delete"),
            send(
                |_, editing| editing.map(NanoTaskUiMessage::DeleteTask),
                true,
            ),
        );
    }
    spawn_button(
        commands,
        buttons,
        style,
        &text("nano-task-ui-save"),
        send(
            |world, editing| {
                let data = editor_task(world);
                Some(match editing {
                    Some(id) => NanoTaskUiMessage::UpdateTask(NanoTaskItemAndId { id, data }),
                    None => NanoTaskUiMessage::AddTask(data),
                })
            },
            true,
        ),
    );
}

fn nano_task(
    commands: &mut Commands,
    parent: Entity,
    context: &FragmentContext,
    world: &GameWorld,
    style: &UiStyle,
) {
    let state = context.state::<NanoTaskUiState>().unwrap_or_default();
    if let Some(editor) = world.get_resource::<NanoTaskEditor>().copied() {
        task_editor(commands, parent, context, world, style, editor);
        return;
    }
    for (heading, tasks) in task_sections(world, &state.tasks) {
        spawn_label(commands, parent, style, &heading);
        for task in tasks {
            let row = commands
                .spawn((
                    ChildOf(parent),
                    Node {
                        column_gap: Val::Px(6.0),
                        ..default()
                    },
                ))
                .id();
            let label = format!("{} — {}", task.data.description, task.data.task_is_for);
            if task.data.is_task_done {
                spawn_label(commands, row, style, &label);
            } else {
                let open = task.clone();
                spawn_button(
                    commands,
                    row,
                    style,
                    &label,
                    astrocore_client::UiAction::new(move |world| {
                        open_task_editor(world, Some(open.clone()));
                    }),
                );
            }
            let done = if task.data.is_task_done {
                "nano-task-ui-revert-done"
            } else {
                "nano-task-ui-done"
            };
            let mut toggled = task.clone();
            toggled.data.is_task_done = !toggled.data.is_task_done;
            spawn_button(
                commands,
                row,
                style,
                &loc(world, done, &[]),
                context.send(NanoTaskUiMessage::UpdateTask(toggled)),
            );
        }
    }
    spawn_button(
        commands,
        parent,
        style,
        &loc(world, "nano-task-ui-new-task", &[]),
        astrocore_client::UiAction::new(|world| open_task_editor(world, None)),
    );
}

/// Строки таблицы: заголовок и ряды, разделённые « | ».
fn table(
    commands: &mut Commands,
    parent: Entity,
    style: &UiStyle,
    header: &[String],
    rows: Vec<Vec<String>>,
) {
    spawn_label(commands, parent, style, &header.join(" | "));
    for row in rows {
        spawn_label(commands, parent, style, &row.join(" | "));
    }
}

fn net_probe(
    commands: &mut Commands,
    parent: Entity,
    context: &FragmentContext,
    world: &GameWorld,
    style: &UiStyle,
) {
    let state = context.state::<NetProbeUiState>().unwrap_or_default();
    let header = [
        "net-probe-label-name",
        "net-probe-label-address",
        "net-probe-label-frequency",
        "net-probe-label-network",
    ]
    .map(|key| loc(world, key, &[]));
    let rows = state
        .probed_devices
        .into_iter()
        .map(|d| vec![d.name, d.address, d.frequency, d.net_id])
        .collect();
    table(commands, parent, style, &header, rows);
}

/// Ряды журнала: номер, время до секунды, кто прошёл (`AddAccessLog`).
pub fn log_probe_rows(state: &LogProbeUiState) -> Vec<Vec<String>> {
    state
        .pulled_logs
        .iter()
        .enumerate()
        .map(|(index, log)| {
            vec![
                (index + 1).to_string(),
                crate::cartridges::log_probe::time_span_text(std::time::Duration::from_secs(
                    log.time.as_secs(),
                )),
                log.accessor.clone(),
            ]
        })
        .collect()
}

fn log_probe(
    commands: &mut Commands,
    parent: Entity,
    context: &FragmentContext,
    world: &GameWorld,
    style: &UiStyle,
) {
    let state = context.state::<LogProbeUiState>().unwrap_or_default();
    spawn_label(commands, parent, style, &state.entity_name);
    let print = loc(world, "log-probe-print-button", &[]);
    if state.entity_name.is_empty() {
        spawn_label(commands, parent, style, &print);
    } else {
        spawn_button(
            commands,
            parent,
            style,
            &print,
            context.send(LogProbePrintMessage),
        );
    }
    let header = [
        "log-probe-label-number",
        "log-probe-label-time",
        "log-probe-label-accessor",
    ]
    .map(|key| loc(world, key, &[]));
    table(commands, parent, style, &header, log_probe_rows(&state));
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
        fragments.register("NanoTaskUi", nano_task);
        fragments.register("NetProbeUi", net_probe);
        fragments.register("LogProbeUi", log_probe);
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

    #[test]
    fn tasks_split_by_priority_and_fields_are_cut() {
        let world = GameWorld::new();
        let task = |id, priority| NanoTaskItemAndId {
            id,
            data: NanoTaskItem {
                priority,
                ..Default::default()
            },
        };
        let tasks = [
            task(1, NanoTaskPriority::Low),
            task(2, NanoTaskPriority::High),
            task(3, NanoTaskPriority::Low),
        ];
        let sections = task_sections(&world, &tasks);
        let ids: Vec<Vec<i32>> = sections
            .iter()
            .map(|(_, list)| list.iter().map(|t| t.id).collect())
            .collect();
        assert_eq!(ids, vec![vec![2], vec![], vec![1, 3]]);
        let item = make_task(&"x".repeat(40), "Cargo", NanoTaskPriority::High);
        assert_eq!(item.description.len(), 30);
        assert!(item.validate());
    }

    #[test]
    fn log_probe_rows_are_numbered_with_whole_seconds() {
        let state = LogProbeUiState {
            entity_name: "door".into(),
            pulled_logs: vec![crate::cartridges::PulledAccessLog {
                time: std::time::Duration::from_millis(90_061_700),
                accessor: "Bob".into(),
            }],
        };
        assert_eq!(
            log_probe_rows(&state),
            vec![vec![
                "1".to_owned(),
                "1.01:01:01".to_owned(),
                "Bob".to_owned()
            ]]
        );
    }
}
