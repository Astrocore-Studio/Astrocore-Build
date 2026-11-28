//! Окна консолей записей на клиенте. Консоль записей станции: вид фильтра (имя, должность,
//! вид, отпечатки, ДНК), поле фильтра, «искать» и «сбросить», список по имени, карточка записи
//! с удалением (если консоль позволяет); выбор и фильтр — на клиенте. Консоль безопасности:
//! те же фильтры (смена вида фильтра сразу применяет набранный текст), отбор по статусу, список,
//! карточка (должность, отпечатки, ДНК, статус и причина), смена статуса — розыск, подозрение и
//! враждебность с полем причины; история проступков «чч:мм:сс — проступок» с добавлением и
//! удалением строки. Образец — `GeneralStationRecordConsoleWindow`, `GeneralRecord`,
//! `CriminalRecordsConsoleWindow`, `CrimeHistoryWindow`, их `BoundUserInterface` SS14 @
//! 2f4a2aad.
//!
//! Выпадающие списки SS14 — здесь ряды кнопок, всплывающие окна причины и истории — части окна.
//! В SS14 кнопки правки выключены без доступа; здесь доступ проверяет только сервер.

use astrocore_client::{
    Game, KeyboardFocus, UiAction, UiStyle, WindowKinds, spawn_button, spawn_label,
};
use astrocore_ui::{OpenUi, OpenUis, UiWorldExt};
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::prelude::*;
use bevy::ui::DeprecatedInteraction as Interaction;
use bevy_ecs::world::World as GameWorld;

use crate::criminal_records::{
    CRIMINAL_RECORDS_UI_KEY, CrimeHistory, CriminalRecordsConsoleMessage,
    CriminalRecordsConsoleState, SecurityStatus,
};
use crate::examine::loc;
use crate::station_records::{
    GENERAL_RECORDS_UI_KEY, GeneralStationRecord, GeneralStationRecordConsoleMessage,
    GeneralStationRecordConsoleState, StationRecordFilterType, StationRecordsFilter, build_listing,
};

const GENERAL_KIND: &str = "GeneralStationRecordConsoleBoundUserInterface";
const CRIMINAL_KIND: &str = "CriminalRecordsConsoleBoundUserInterface";
const FIELD: Color = Color::srgba(0.05, 0.06, 0.08, 1.0);
const FIELD_FOCUSED: Color = Color::srgba(0.10, 0.12, 0.18, 1.0);

/// Поле ввода окна.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordsField {
    GeneralFilter,
    CriminalFilter,
    Reason(SecurityStatus),
    HistoryLine,
}

/// Состояние окон на клиенте. Ресурс мира клиента.
#[derive(bevy_ecs::resource::Resource, Debug, Clone, Default)]
pub struct RecordsView {
    pub target: Option<bevy_ecs::entity::Entity>,
    /// Выбранная запись консоли станции (`ActiveKey` на клиенте).
    pub general_selected: Option<u32>,
    /// Применённый фильтр консоли станции.
    pub general_filter: Option<StationRecordsFilter>,
    /// Вид фильтра, выбранный в окне.
    pub filter_type: StationRecordFilterType,
    pub field: Option<RecordsField>,
    pub text: String,
    /// Окно истории открыто, выбранная строка.
    pub history_open: bool,
    pub history_index: Option<u32>,
}

fn view(world: &mut GameWorld) -> bevy_ecs::world::Mut<'_, RecordsView> {
    world.get_resource_or_insert_with(RecordsView::default)
}

fn redraw(world: &mut GameWorld) {
    if let Some(mut open) = world.get_resource_mut::<OpenUis>() {
        open.revision += 1;
    }
}

fn row(commands: &mut Commands, parent: Entity) -> Entity {
    commands
        .spawn((
            ChildOf(parent),
            Node {
                align_items: AlignItems::Center,
                column_gap: Val::Px(6.0),
                flex_wrap: FlexWrap::Wrap,
                margin: UiRect::top(Val::Px(4.0)),
                ..default()
            },
        ))
        .id()
}

fn column(commands: &mut Commands, parent: Entity, width: f32) -> Entity {
    commands
        .spawn((
            ChildOf(parent),
            Node {
                flex_direction: FlexDirection::Column,
                min_width: Val::Px(width),
                margin: UiRect::all(Val::Px(5.0)),
                ..default()
            },
        ))
        .id()
}

fn colored(commands: &mut Commands, parent: Entity, style: &UiStyle, text: &str, color: Color) {
    commands
        .spawn((ChildOf(parent), style.text(text, 14.0)))
        .insert(TextColor(color));
}

/// Кнопка; выбранная — в скобках.
fn choice(
    commands: &mut Commands,
    parent: Entity,
    style: &UiStyle,
    text: &str,
    selected: bool,
    action: UiAction,
) {
    let text = if selected {
        format!("[{text}]")
    } else {
        text.to_owned()
    };
    spawn_button(commands, parent, style, &text, action);
}

fn input_box(
    commands: &mut Commands,
    parent: Entity,
    style: &UiStyle,
    shown: String,
    focused: bool,
    action: UiAction,
) {
    commands.spawn((
        ChildOf(parent),
        Interaction::default(),
        Node {
            min_width: Val::Px(200.0),
            padding: UiRect::all(Val::Px(4.0)),
            ..default()
        },
        BackgroundColor(if focused { FIELD_FOCUSED } else { FIELD }),
        action,
        children![style.text(shown, 14.0)],
    ));
}

fn focus(entity: bevy_ecs::entity::Entity, field: RecordsField, text: String) -> UiAction {
    UiAction::new(move |world| {
        let mut v = view(world);
        if v.target != Some(entity) {
            *v = RecordsView {
                target: Some(entity),
                ..RecordsView::default()
            };
        }
        v.field = Some(field);
        v.text = text.clone();
        redraw(world);
    })
}

fn current(world: &GameWorld, entity: bevy_ecs::entity::Entity) -> RecordsView {
    world
        .get_resource::<RecordsView>()
        .filter(|v| v.target == Some(entity))
        .cloned()
        .unwrap_or(RecordsView {
            target: Some(entity),
            ..RecordsView::default()
        })
}

fn shown_text(view: &RecordsView, field: RecordsField, idle: &str) -> String {
    if view.field == Some(field) {
        format!("{}_", view.text)
    } else {
        idle.to_owned()
    }
}

fn na(world: &GameWorld) -> String {
    loc(world, "generic-not-available-shorthand", &[])
}

/// Имя вида по прототипу (`SpeciesPrototype.Name`).
fn species_name(world: &GameWorld, species: &str) -> String {
    world
        .get_resource::<astrocore_prototypes::Prototypes>()
        .and_then(|p| p.resolved_node("species", species))
        .and_then(|n| crate::entity_effects::text(n, "name"))
        .map_or_else(|| species.to_owned(), |name| loc(world, &name, &[]))
}

/// Карточка общей записи (`GeneralRecord`).
fn general_card(
    commands: &mut Commands,
    parent: Entity,
    world: &GameWorld,
    style: &UiStyle,
    record: &GeneralStationRecord,
) {
    colored(commands, parent, style, &record.name, Color::WHITE);
    let lines = [
        loc(
            world,
            "general-station-record-console-record-age",
            &[("age", record.age.to_string().into())],
        ),
        loc(
            world,
            "general-station-record-console-record-title",
            &[("job", record.job_title.clone().into())],
        ),
        loc(
            world,
            "general-station-record-console-record-species",
            &[("species", species_name(world, &record.species).into())],
        ),
        loc(
            world,
            "general-station-record-console-record-gender",
            &[("gender", record.gender.name().into())],
        ),
        loc(
            world,
            "general-station-record-console-record-fingerprint",
            &[(
                "fingerprint",
                record
                    .fingerprint
                    .clone()
                    .unwrap_or_else(|| na(world))
                    .into(),
            )],
        ),
        loc(
            world,
            "general-station-record-console-record-dna",
            &[(
                "dna",
                record.dna.clone().unwrap_or_else(|| na(world)).into(),
            )],
        ),
    ];
    for line in lines {
        spawn_label(commands, parent, style, &line);
    }
}

/// Записи для показа: имя → ключ, по имени (`SortItemsByText`).
pub fn sorted_listing(listing: impl IntoIterator<Item = (u32, String)>) -> Vec<(u32, String)> {
    let mut list: Vec<(u32, String)> = listing.into_iter().collect();
    list.sort_by(|a, b| a.1.cmp(&b.1));
    list
}

fn filter_type_row(
    commands: &mut Commands,
    parent: Entity,
    world: &GameWorld,
    style: &UiStyle,
    current_type: StationRecordFilterType,
    loc_prefix: &str,
    on_pick: impl Fn(StationRecordFilterType) -> UiAction,
) {
    let types = row(commands, parent);
    for kind in StationRecordFilterType::ALL {
        let key = kind.loc_key().replace("general-station-record", loc_prefix);
        choice(
            commands,
            types,
            style,
            &loc(world, &key, &[]),
            kind == current_type,
            on_pick(kind),
        );
    }
}

fn general_window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let state = ui
        .state::<GeneralStationRecordConsoleState>()
        .unwrap_or_default();
    let entity = ui.entity;
    let v = current(world, entity);
    // Фильтр: смена вида — сразу с пустым текстом (`FilterListingOfRecords()` без текста).
    filter_type_row(
        commands,
        content,
        world,
        style,
        v.filter_type,
        "general-station-record",
        |kind| {
            UiAction::new(move |world| {
                let mut v = view(world);
                v.target = Some(entity);
                if v.filter_type != kind {
                    v.filter_type = kind;
                    v.general_filter = Some(StationRecordsFilter {
                        kind,
                        value: String::new(),
                    });
                    v.text.clear();
                }
                redraw(world);
            })
        },
    );
    let filter_row = row(commands, content);
    let applied = v
        .general_filter
        .clone()
        .map(|f| f.value)
        .unwrap_or_default();
    let idle = if applied.is_empty() {
        loc(
            world,
            "general-station-record-for-filter-line-placeholder",
            &[],
        )
    } else {
        applied.clone()
    };
    input_box(
        commands,
        filter_row,
        style,
        shown_text(&v, RecordsField::GeneralFilter, &idle),
        v.field == Some(RecordsField::GeneralFilter),
        focus(entity, RecordsField::GeneralFilter, applied),
    );
    spawn_button(
        commands,
        filter_row,
        style,
        &loc(world, "general-station-record-console-search-records", &[]),
        UiAction::new(move |world| commit_field(world, entity, RecordsField::GeneralFilter)),
    );
    spawn_button(
        commands,
        filter_row,
        style,
        &loc(world, "general-station-record-console-reset-filters", &[]),
        UiAction::new(move |world| {
            let mut v = view(world);
            let kind = v.filter_type;
            v.general_filter = Some(StationRecordsFilter {
                kind,
                value: String::new(),
            });
            v.text.clear();
            v.field = None;
            redraw(world);
        }),
    );
    let body = row(commands, content);
    let list = column(commands, body, 250.0);
    let Some(records) = state.records else {
        spawn_label(
            commands,
            list,
            style,
            &loc(world, "general-station-record-console-empty-state", &[]),
        );
        return;
    };
    for (id, name) in sorted_listing(build_listing(&records, v.general_filter.as_ref())) {
        let selected = v.general_selected == Some(id);
        choice(
            commands,
            list,
            style,
            &name,
            selected,
            UiAction::new(move |world| {
                let mut v = view(world);
                v.target = Some(entity);
                v.general_selected = if selected { None } else { Some(id) };
                redraw(world);
            }),
        );
    }
    let card = column(commands, body, 300.0);
    let record = v.general_selected.and_then(|id| {
        records
            .iter()
            .find(|(k, _)| *k == id)
            .map(|(_, r)| r.clone())
    });
    match record {
        Some(record) => {
            general_card(commands, card, world, style, &record);
            if state.can_delete_entries
                && let Some(id) = v.general_selected
            {
                spawn_button(
                    commands,
                    card,
                    style,
                    &loc(world, "general-station-record-console-delete", &[]),
                    UiAction::new(move |world| {
                        world.send_ui_message(
                            entity,
                            GENERAL_RECORDS_UI_KEY,
                            &GeneralStationRecordConsoleMessage::Delete(id),
                        );
                    }),
                );
            }
        }
        None => {
            spawn_label(
                commands,
                card,
                style,
                &loc(
                    world,
                    "general-station-record-console-select-record-info",
                    &[],
                ),
            );
        }
    }
}

/// Строка истории (`UpdateHistory`): «чч:мм:сс - проступок».
pub fn history_line(entry: &CrimeHistory) -> String {
    let total = entry.add_time.max(0.0) as u64;
    format!(
        "{:02}:{:02}:{:02} - {}",
        total / 3600 % 24,
        total / 60 % 60,
        total % 60,
        entry.crime
    )
}

fn status_name(world: &GameWorld, status: SecurityStatus) -> String {
    loc(
        world,
        &format!("criminal-records-status-{}", status.lower()),
        &[],
    )
}

fn send(entity: bevy_ecs::entity::Entity, message: CriminalRecordsConsoleMessage) -> UiAction {
    UiAction::new(move |world| {
        world.send_ui_message(entity, CRIMINAL_RECORDS_UI_KEY, &message);
    })
}

fn criminal_window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let state = ui
        .state::<CriminalRecordsConsoleState>()
        .unwrap_or_default();
    let entity = ui.entity;
    let v = current(world, entity);
    let filter_type = state.filter.as_ref().map_or(v.filter_type, |f| f.kind);
    let filter_value = state
        .filter
        .as_ref()
        .map(|f| f.value.clone())
        .unwrap_or_default();
    // Смена вида фильтра сразу применяет набранный текст.
    let typed = filter_value.clone();
    filter_type_row(
        commands,
        content,
        world,
        style,
        filter_type,
        "criminal-records",
        |kind| {
            let value = typed.clone();
            UiAction::new(move |world| {
                if kind != filter_type {
                    world.send_ui_message(
                        entity,
                        CRIMINAL_RECORDS_UI_KEY,
                        &CriminalRecordsConsoleMessage::SetFilter(StationRecordsFilter {
                            kind,
                            value: value.clone(),
                        }),
                    );
                }
            })
        },
    );
    let filter_row = row(commands, content);
    let idle = if filter_value.is_empty() {
        loc(world, "criminal-records-filter-placeholder", &[])
    } else {
        filter_value.clone()
    };
    input_box(
        commands,
        filter_row,
        style,
        shown_text(&v, RecordsField::CriminalFilter, &idle),
        v.field == Some(RecordsField::CriminalFilter),
        focus(entity, RecordsField::CriminalFilter, filter_value),
    );
    // Отбор по статусу.
    let statuses = row(commands, content);
    for status in SecurityStatus::ALL {
        let name = if status == SecurityStatus::None {
            loc(world, "criminal-records-console-show-all", &[])
        } else {
            status_name(world, status)
        };
        let action = if status == state.filter_status {
            UiAction::new(|_| {})
        } else {
            send(
                entity,
                CriminalRecordsConsoleMessage::SetStatusFilter(status),
            )
        };
        choice(
            commands,
            statuses,
            style,
            &name,
            status == state.filter_status,
            action,
        );
    }
    let body = row(commands, content);
    let list = column(commands, body, 250.0);
    spawn_label(
        commands,
        list,
        style,
        &loc(world, "criminal-records-console-records-list-title", &[]),
    );
    let listing = state.record_listing.clone().unwrap_or_default();
    if listing.is_empty() {
        spawn_label(
            commands,
            list,
            style,
            &loc(world, "criminal-records-console-no-records", &[]),
        );
    }
    for (id, name) in sorted_listing(listing) {
        let selected = state.selected_key == Some(id);
        let target = if selected { None } else { Some(id) };
        choice(
            commands,
            list,
            style,
            &name,
            selected,
            send(entity, CriminalRecordsConsoleMessage::Select(target)),
        );
    }
    let card = column(commands, body, 320.0);
    let (Some(general), Some(criminal)) =
        (state.station_record.clone(), state.criminal_record.clone())
    else {
        spawn_label(
            commands,
            card,
            style,
            &loc(world, "criminal-records-console-select-record-info", &[]),
        );
        return;
    };
    colored(commands, card, style, &general.name, Color::WHITE);
    spawn_label(
        commands,
        card,
        style,
        &format!(
            "{} {}",
            loc(world, "crew-monitoring-ui-job-label", &[]),
            general.job_title
        ),
    );
    spawn_label(
        commands,
        card,
        style,
        &format!(
            "{} {}",
            loc(world, "general-station-record-prints-filter", &[]),
            general.fingerprint.clone().unwrap_or_else(|| na(world))
        ),
    );
    spawn_label(
        commands,
        card,
        style,
        &format!(
            "{} {}",
            loc(world, "general-station-record-dna-filter", &[]),
            general.dna.clone().unwrap_or_else(|| na(world))
        ),
    );
    if let Some(reason) = &criminal.reason {
        let key = if criminal.status == SecurityStatus::Suspected {
            "criminal-records-console-suspected-reason"
        } else {
            "criminal-records-console-wanted-reason"
        };
        let label = crate::examine::strip_markup(&loc(world, key, &[]));
        spawn_label(commands, card, style, &format!("{label}: {reason}"));
    }
    // Статус.
    spawn_label(
        commands,
        card,
        style,
        &loc(world, "criminal-records-console-status", &[]),
    );
    let status_row = row(commands, card);
    for status in SecurityStatus::ALL {
        let action = if status.needs_reason() {
            focus(entity, RecordsField::Reason(status), String::new())
        } else {
            send(
                entity,
                CriminalRecordsConsoleMessage::ChangeStatus(status, None),
            )
        };
        choice(
            commands,
            status_row,
            style,
            &status_name(world, status),
            status == criminal.status,
            action,
        );
    }
    if let Some(RecordsField::Reason(status)) = v.field {
        let reason_row = row(commands, card);
        spawn_label(
            commands,
            reason_row,
            style,
            &format!(
                "{}: {}",
                status_name(world, status),
                loc(world, "criminal-records-console-reason", &[])
            ),
        );
        input_box(
            commands,
            reason_row,
            style,
            format!("{}_", v.text),
            true,
            UiAction::new(|_| {}),
        );
    }
    // История.
    spawn_button(
        commands,
        card,
        style,
        &loc(world, "criminal-records-console-crime-history", &[]),
        UiAction::new(move |world| {
            let mut v = view(world);
            v.target = Some(entity);
            v.history_open = !v.history_open;
            v.history_index = None;
            redraw(world);
        }),
    );
    if !v.history_open {
        return;
    }
    if criminal.history.is_empty() {
        spawn_label(
            commands,
            card,
            style,
            &loc(world, "criminal-records-no-history", &[]),
        );
    }
    for (index, entry) in criminal.history.iter().enumerate() {
        let index = index as u32;
        let selected = v.history_index == Some(index);
        choice(
            commands,
            card,
            style,
            &history_line(entry),
            selected,
            UiAction::new(move |world| {
                let mut v = view(world);
                v.history_index = if selected { None } else { Some(index) };
                redraw(world);
            }),
        );
    }
    let edit = row(commands, card);
    input_box(
        commands,
        edit,
        style,
        shown_text(
            &v,
            RecordsField::HistoryLine,
            &loc(world, "criminal-records-history-placeholder", &[]),
        ),
        v.field == Some(RecordsField::HistoryLine),
        focus(entity, RecordsField::HistoryLine, String::new()),
    );
    spawn_button(
        commands,
        edit,
        style,
        &loc(world, "criminal-records-add-history", &[]),
        UiAction::new(move |world| commit_field(world, entity, RecordsField::HistoryLine)),
    );
    if let Some(index) = v.history_index {
        spawn_button(
            commands,
            edit,
            style,
            &loc(world, "criminal-records-delete-history", &[]),
            UiAction::new(move |world| {
                world.send_ui_message(
                    entity,
                    CRIMINAL_RECORDS_UI_KEY,
                    &CriminalRecordsConsoleMessage::DeleteHistory(index),
                );
                view(world).history_index = None;
                redraw(world);
            }),
        );
    }
}

/// Готово в поле (Enter или кнопка).
fn commit_field(world: &mut GameWorld, entity: bevy_ecs::entity::Entity, field: RecordsField) {
    let v = current(world, entity);
    let text = if v.field == Some(field) {
        v.text.clone()
    } else if field == RecordsField::GeneralFilter {
        v.general_filter
            .clone()
            .map(|f| f.value)
            .unwrap_or_default()
    } else {
        return;
    };
    let max = world
        .get_resource::<OpenUis>()
        .and_then(|o| o.list.iter().find(|ui| ui.entity == entity).cloned())
        .and_then(|ui| ui.state::<CriminalRecordsConsoleState>())
        .map_or(256, |s| s.max_string_length);
    match field {
        RecordsField::GeneralFilter => {
            let mut v = view(world);
            let kind = v.filter_type;
            v.general_filter = Some(StationRecordsFilter { kind, value: text });
        }
        RecordsField::CriminalFilter => {
            let kind = world
                .get_resource::<OpenUis>()
                .and_then(|o| o.list.iter().find(|ui| ui.entity == entity).cloned())
                .and_then(|ui| ui.state::<CriminalRecordsConsoleState>())
                .and_then(|s| s.filter.map(|f| f.kind))
                .unwrap_or_default();
            world.send_ui_message(
                entity,
                CRIMINAL_RECORDS_UI_KEY,
                &CriminalRecordsConsoleMessage::SetFilter(StationRecordsFilter {
                    kind,
                    value: text,
                }),
            );
        }
        RecordsField::Reason(status) => {
            // Окно причины: пустую или длинную не шлёт.
            let length = text.chars().count();
            if length >= 1 && length <= max {
                world.send_ui_message(
                    entity,
                    CRIMINAL_RECORDS_UI_KEY,
                    &CriminalRecordsConsoleMessage::ChangeStatus(status, Some(text)),
                );
            }
        }
        RecordsField::HistoryLine => {
            let length = text.chars().count();
            if length >= 1 && length <= max {
                world.send_ui_message(
                    entity,
                    CRIMINAL_RECORDS_UI_KEY,
                    &CriminalRecordsConsoleMessage::AddHistory(text),
                );
                view(world).history_index = None;
            }
        }
    }
    let mut v = view(world);
    v.field = None;
    v.text.clear();
    redraw(world);
}

fn window_open(world: &GameWorld, entity: bevy_ecs::entity::Entity) -> bool {
    world.get_resource::<OpenUis>().is_some_and(|o| {
        o.list
            .iter()
            .any(|ui| ui.entity == entity && (ui.kind == GENERAL_KIND || ui.kind == CRIMINAL_KIND))
    })
}

/// Набор в поле: Enter — готово, Escape — отмена, Backspace стирает.
fn keys(
    mut events: MessageReader<KeyboardInput>,
    mut game: ResMut<Game>,
    mut keyboard: ResMut<KeyboardFocus>,
) {
    let world = &mut game.0;
    let Some((target, field)) = world
        .get_resource::<RecordsView>()
        .and_then(|v| Some((v.target?, v.field?)))
    else {
        events.read().for_each(drop);
        return;
    };
    if !window_open(world, target) {
        view(world).field = None;
        keyboard.0 = false;
        events.read().for_each(drop);
        return;
    }
    for event in events.read() {
        if event.state != ButtonState::Pressed {
            continue;
        }
        match &event.logical_key {
            Key::Enter => {
                commit_field(world, target, field);
                break;
            }
            Key::Escape => {
                let mut v = view(world);
                v.field = None;
                v.text.clear();
                break;
            }
            Key::Backspace => {
                view(world).text.pop();
            }
            Key::Space => view(world).text.push(' '),
            Key::Character(chars) => view(world)
                .text
                .extend(chars.chars().filter(|c| !c.is_control() && *c != '`')),
            _ => continue,
        }
    }
    keyboard.0 = world
        .get_resource::<RecordsView>()
        .is_some_and(|v| v.field.is_some());
    redraw(world);
}

/// Окна консолей записей.
pub struct RecordsUiPlugin;

impl Plugin for RecordsUiPlugin {
    fn build(&self, app: &mut App) {
        let mut kinds = app.world_mut().resource_mut::<WindowKinds>();
        kinds.register(GENERAL_KIND, general_window);
        kinds.register(CRIMINAL_KIND, criminal_window);
        app.add_systems(PreUpdate, keys.after(bevy::input::InputSystems));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_lines_show_round_time() {
        let entry = CrimeHistory {
            add_time: 3725.0,
            crime: "arson".into(),
            initiator_name: None,
        };
        assert_eq!(history_line(&entry), "01:02:05 - arson");
        assert_eq!(
            sorted_listing([(2, "Bob".into()), (1, "Ada".into())]),
            [(1, "Ada".to_owned()), (2, "Bob".to_owned())]
        );
    }
}
