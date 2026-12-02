//! Записи безопасности: к каждой общей записи — криминальная (статус, причина, кто поставил,
//! история проступков со временем раунда). Консоль безопасности: список экипажа с фильтром и
//! отбором по статусу, выбор человека, смена статуса (розыск, подозрение и враждебность — с
//! причиной), задержание само пишет строку в историю, сообщение о смене статуса по радио
//! безопасности, история — добавить и удалить строку; всё — с доступом консоли. Образец —
//! `CriminalRecordsSystem`, `CriminalRecordsConsoleSystem`, `CriminalRecord`, `CrimeHistory`,
//! `CriminalRecordsConsoleComponent`, `CriminalRecordsUi`, `SecurityStatus` SS14 @ 2f4a2aad.
//!
//! Значок статуса над человеком (`CriminalRecordComponent`, `SetCriminalIcon`,
//! `UpdateCriminalIdentity`): при смене статуса — у всех с `Identity` и тем же именем; виден
//! в очках СБ (`status_icon`).
//!
//! Нет пока: взлома консоли (`CriminalRecordsHacker`), проверки значка при смене опознания
//! (`CheckNewIdentity`, нет системы опознания). Имя для журнала и значка — имя сущности. Как
//! в SS14, открытое окно консоли не обновляется от изменений с других консолей.

use astrocore_ecs::{EventWorldExt, RegistryWorldExt};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_net::NetRegistryWorldExt;
use astrocore_ui::{BoundUiMessage, BoundUiOpened, UiWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::examine::loc;
use crate::popups::{PopupType, PopupWorldExt};
use crate::station_records::{
    self, GeneralRecordCreated, GeneralStationRecord, StationRecordKey, StationRecords,
    StationRecordsFilter,
};

/// Окно консоли (`CriminalRecordsConsoleKey.Key`).
pub const CRIMINAL_RECORDS_UI_KEY: &str = "enum.CriminalRecordsConsoleKey.Key";

/// Статус безопасности (`SecurityStatus`).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum SecurityStatus {
    #[default]
    None,
    Suspected,
    Wanted,
    Hostile,
    Detained,
    Paroled,
    Discharged,
    Eliminated,
}

impl SecurityStatus {
    pub const ALL: [Self; 8] = [
        Self::None,
        Self::Suspected,
        Self::Wanted,
        Self::Hostile,
        Self::Detained,
        Self::Paroled,
        Self::Discharged,
        Self::Eliminated,
    ];

    /// Имя в нижнем регистре, как в ключах строк.
    pub fn lower(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Suspected => "suspected",
            Self::Wanted => "wanted",
            Self::Hostile => "hostile",
            Self::Detained => "detained",
            Self::Paroled => "paroled",
            Self::Discharged => "discharged",
            Self::Eliminated => "eliminated",
        }
    }

    /// Нужна ли причина.
    pub fn needs_reason(self) -> bool {
        matches!(self, Self::Wanted | Self::Suspected | Self::Hostile)
    }

    /// Значок статуса в `security_icons.rsi` (`GetStatusIcon` окна).
    pub fn hud_icon(self) -> &'static str {
        match self {
            Self::Paroled => "hud_paroled",
            Self::Wanted => "hud_wanted",
            Self::Detained => "hud_incarcerated",
            Self::Discharged => "hud_discharged",
            Self::Suspected => "hud_suspected",
            Self::Hostile => "hud_hostile",
            Self::Eliminated => "hud_eliminated",
            Self::None => "SecurityIconNone",
        }
    }
}

/// Строка истории (`CrimeHistory`): время раунда, с.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CrimeHistory {
    pub add_time: f64,
    pub crime: String,
    pub initiator_name: Option<String>,
}

/// Криминальная запись (`CriminalRecord`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CriminalRecord {
    pub status: SecurityStatus,
    pub reason: Option<String>,
    pub initiator_name: Option<String>,
    pub history: Vec<CrimeHistory>,
}

fn security() -> String {
    "Security".into()
}
fn max_length() -> usize {
    256
}

/// Консоль безопасности (`CriminalRecordsConsoleComponent`): выбор и фильтры — на консоли.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CriminalRecordsConsole {
    #[serde(skip)]
    pub active_key: Option<u32>,
    #[serde(skip)]
    pub filter: Option<StationRecordsFilter>,
    #[serde(skip)]
    pub filter_status: SecurityStatus,
    #[serde(default = "security")]
    pub security_channel: String,
    #[serde(default = "max_length")]
    pub max_string_length: usize,
}

/// Состояние окна (`CriminalRecordsConsoleState`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CriminalRecordsConsoleState {
    pub selected_key: Option<u32>,
    pub criminal_record: Option<CriminalRecord>,
    pub station_record: Option<GeneralStationRecord>,
    pub filter_status: SecurityStatus,
    pub record_listing: Option<Vec<(u32, String)>>,
    pub filter: Option<StationRecordsFilter>,
    pub max_string_length: usize,
}

/// Действия в окне (`SelectStationRecord`, `SetStationRecordFilter`,
/// `CriminalRecordChangeStatus`, `CriminalRecordAddHistory`, `CriminalRecordDeleteHistory`,
/// `CriminalRecordSetStatusFilter`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CriminalRecordsConsoleMessage {
    Select(Option<u32>),
    SetFilter(StationRecordsFilter),
    ChangeStatus(SecurityStatus, Option<String>),
    AddHistory(String),
    DeleteHistory(u32),
    SetStatusFilter(SecurityStatus),
}

/// Запись изменилась (`CriminalRecordChangedEvent`). Широковещательно.
#[derive(Debug, Clone)]
pub struct CriminalRecordChanged {
    pub record: CriminalRecord,
}

/// Строка истории добавлена (`CriminalHistoryAddedEvent`). Широковещательно.
#[derive(Debug, Clone)]
pub struct CriminalHistoryAdded {
    pub history: CrimeHistory,
}

/// Строка истории удалена (`CriminalHistoryRemovedEvent`). Широковещательно.
#[derive(Debug, Clone)]
pub struct CriminalHistoryRemoved {
    pub history: CrimeHistory,
}

fn wanted_icon() -> String {
    "SecurityIconWanted".into()
}

/// Значок статуса на человеке (`CriminalRecordComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CriminalRecordIcon {
    #[serde(default = "wanted_icon")]
    pub status_icon: String,
}

impl Default for CriminalRecordIcon {
    fn default() -> Self {
        Self {
            status_icon: wanted_icon(),
        }
    }
}

/// Опознаваемое существо (`IdentityComponent`): по его имени находят значок статуса.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {}

/// Поставить значок по статусу (`SetCriminalIcon`); у «нет» значок прежний.
pub fn set_criminal_icon(world: &mut World, status: SecurityStatus, entity: Entity) {
    let current = world
        .get::<CriminalRecordIcon>(entity)
        .cloned()
        .unwrap_or_default();
    let icon = match status {
        SecurityStatus::Paroled => "SecurityIconParoled",
        SecurityStatus::Wanted => "SecurityIconWanted",
        SecurityStatus::Detained => "SecurityIconIncarcerated",
        SecurityStatus::Discharged => "SecurityIconDischarged",
        SecurityStatus::Suspected => "SecurityIconSuspected",
        SecurityStatus::Hostile => "SecurityIconHostile",
        SecurityStatus::Eliminated => "SecurityIconEliminated",
        SecurityStatus::None => current.status_icon.as_str(),
    }
    .to_owned();
    if world
        .get::<CriminalRecordIcon>(entity)
        .map(|c| &c.status_icon)
        != Some(&icon)
    {
        world
            .entity_mut(entity)
            .insert(CriminalRecordIcon { status_icon: icon });
    }
}

/// Значки всех с этим именем (`UpdateCriminalIdentity`): «нет» снимает значок.
pub fn update_criminal_identity(world: &mut World, name: &str, status: SecurityStatus) {
    let people: Vec<Entity> = world
        .query_filtered::<Entity, bevy_ecs::query::With<Identity>>()
        .iter(world)
        .collect();
    for entity in people {
        if world.entity_name(entity) != name {
            continue;
        }
        if status == SecurityStatus::None {
            if world.get::<CriminalRecordIcon>(entity).is_some() {
                world.entity_mut(entity).remove::<CriminalRecordIcon>();
            }
        } else {
            set_criminal_icon(world, status, entity);
        }
    }
}

// API (`CriminalRecordsSystem`).

/// Сменить статус, если он другой (`TryChangeStatus`).
pub fn try_change_status(
    world: &mut World,
    key: StationRecordKey,
    status: SecurityStatus,
    reason: Option<String>,
    initiator: Option<String>,
) -> bool {
    match station_records::record::<CriminalRecord>(world, key) {
        Some(record) if record.status != status => {
            overwrite_status(world, key, status, reason, initiator);
            true
        }
        _ => false,
    }
}

/// Записать статус (`OverwriteStatus`).
pub fn overwrite_status(
    world: &mut World,
    key: StationRecordKey,
    status: SecurityStatus,
    reason: Option<String>,
    initiator: Option<String>,
) {
    let mut changed = None;
    station_records::modify_record::<CriminalRecord>(world, key, |record| {
        record.status = status;
        record.reason = reason;
        record.initiator_name = initiator;
        changed = Some(record.clone());
    });
    let name = station_records::record::<GeneralStationRecord>(world, key)
        .map(|r| r.name)
        .unwrap_or_default();
    if !name.is_empty() {
        update_criminal_identity(world, &name, status);
    }
    station_records::synchronize(world, key);
    if let Some(record) = changed {
        world.raise_broadcast(&mut CriminalRecordChanged { record });
    }
}

/// Добавить строку истории (`TryAddHistory`).
pub fn try_add_history(world: &mut World, key: StationRecordKey, entry: CrimeHistory) -> bool {
    let added = station_records::modify_record::<CriminalRecord>(world, key, |record| {
        record.history.push(entry.clone());
    });
    if added {
        world.raise_broadcast(&mut CriminalHistoryAdded { history: entry });
    }
    added
}

/// Строка истории со временем раунда.
pub fn try_add_history_line(
    world: &mut World,
    key: StationRecordKey,
    line: &str,
    initiator: Option<String>,
) -> bool {
    let entry = CrimeHistory {
        add_time: crate::game_ticker::round_duration(world).as_secs_f64(),
        crime: line.to_owned(),
        initiator_name: initiator,
    };
    try_add_history(world, key, entry)
}

/// Удалить строку истории (`TryDeleteHistory`).
pub fn try_delete_history(world: &mut World, key: StationRecordKey, index: u32) -> bool {
    let mut removed = None;
    station_records::modify_record::<CriminalRecord>(world, key, |record| {
        if (index as usize) < record.history.len() {
            removed = Some(record.history.remove(index as usize));
        }
    });
    match removed {
        Some(history) => {
            world.raise_broadcast(&mut CriminalHistoryRemoved { history });
            true
        }
        None => false,
    }
}

// Консоль (`CriminalRecordsConsoleSystem`).

fn update_console(world: &mut World, console: Entity) {
    let Some(component) = world.get::<CriminalRecordsConsole>(console).cloned() else {
        return;
    };
    let station = crate::stations::owning_station(world, console)
        .filter(|s| world.get::<StationRecords>(*s).is_some());
    let Some(station) = station else {
        world.set_ui_state(
            console,
            CRIMINAL_RECORDS_UI_KEY,
            &CriminalRecordsConsoleState {
                max_string_length: component.max_string_length,
                ..CriminalRecordsConsoleState::default()
            },
        );
        return;
    };
    let general = station_records::records_of_type::<GeneralStationRecord>(world, station);
    let mut listing: Vec<(u32, String)> =
        station_records::build_listing(&general, component.filter.as_ref())
            .into_iter()
            .collect();
    // «Все» — без отбора по статусу.
    if component.filter_status != SecurityStatus::None {
        listing.retain(|(id, _)| {
            station_records::record::<CriminalRecord>(world, StationRecordKey { id: *id, station })
                .is_some_and(|r| r.status == component.filter_status)
        });
    }
    let mut state = CriminalRecordsConsoleState {
        record_listing: Some(listing),
        filter: component.filter.clone(),
        filter_status: component.filter_status,
        max_string_length: component.max_string_length,
        ..CriminalRecordsConsoleState::default()
    };
    if let Some(id) = component.active_key {
        let key = StationRecordKey { id, station };
        state.station_record = station_records::record(world, key);
        state.criminal_record = station_records::record(world, key);
        state.selected_key = Some(id);
    }
    world.set_ui_state(console, CRIMINAL_RECORDS_UI_KEY, &state);
}

/// Доступ и выбранная запись (`CheckSelected`).
fn check_selected(world: &mut World, console: Entity, user: Entity) -> Option<StationRecordKey> {
    if !crate::access::is_allowed(world, user, console) {
        let text = loc(world, "criminal-records-permission-denied", &[]);
        world.popup_entity_for(&text, console, user, PopupType::Small);
        return None;
    }
    let id = world.get::<CriminalRecordsConsole>(console)?.active_key?;
    // Станция консоли: пользователь может стоять и вне её грида.
    let station = crate::stations::owning_station(world, console)?;
    Some(StationRecordKey { id, station })
}

fn officer_name(world: &World, user: Entity) -> String {
    crate::access::identity_short_info(world, user)
        .unwrap_or_else(|| loc(world, "criminal-records-console-unknown-officer", &[]))
}

/// Какое сообщение по радио (`statusString`).
pub fn status_transition(old: SecurityStatus, new: SecurityStatus) -> &'static str {
    use SecurityStatus as S;
    match (old, new) {
        (_, S::Hostile) => "hostile",
        (_, S::Eliminated) => "eliminated",
        (_, S::Detained) => "detained",
        (_, S::Suspected) => "suspected",
        (_, S::Paroled) => "paroled",
        (_, S::Discharged) => "released",
        (_, S::Wanted) => "wanted",
        (S::Hostile, S::None) => "not-hostile",
        (S::Eliminated, S::None) => "not-eliminated",
        (S::Suspected, S::None) => "not-suspected",
        (S::Wanted, S::None) => "not-wanted",
        (S::Detained, S::None) => "released",
        (S::Paroled, S::None) => "not-parole",
        _ => "not-wanted",
    }
}

fn change_status(
    world: &mut World,
    console: Entity,
    user: Entity,
    status: SecurityStatus,
    raw_reason: Option<String>,
) {
    // Как в SS14: отказ, только если причина не совпала с нуждой ни для одного из трёх статусов.
    let has = raw_reason.is_some();
    if ((status == SecurityStatus::Wanted) != has)
        && ((status == SecurityStatus::Suspected) != has)
        && ((status == SecurityStatus::Hostile) != has)
    {
        return;
    }
    let Some(key) = check_selected(world, console, user) else {
        return;
    };
    let Some(record) = station_records::record::<CriminalRecord>(world, key) else {
        return;
    };
    if record.status == status {
        return;
    }
    let Some(component) = world.get::<CriminalRecordsConsole>(console).cloned() else {
        return;
    };
    let mut reason = None;
    if let Some(raw) = &raw_reason {
        let trimmed = raw.trim().to_owned();
        let length = trimmed.chars().count();
        if length < 1 || length > component.max_string_length {
            return;
        }
        reason = Some(trimmed);
    }
    let old_status = record.status;
    let officer = officer_name(world, user);
    // Задержание — строка в историю: с причиной розыска или «без причины».
    if status == SecurityStatus::Detained {
        let old_reason = record
            .reason
            .clone()
            .unwrap_or_else(|| loc(world, "criminal-records-console-unspecified-reason", &[]));
        let line = loc(
            world,
            "criminal-records-console-auto-history",
            &[("reason", old_reason.into())],
        );
        try_add_history_line(world, key, &line, Some(officer.clone()));
    }
    let name = station_records::record_name(world, key);
    let job = station_records::record::<GeneralStationRecord>(world, key)
        .map_or_else(|| "Unknown".to_owned(), |r| r.job_title);
    // Как в SS14: в запись идёт причина как пришла, без обрезки пробелов.
    try_change_status(world, key, status, raw_reason, Some(officer.clone()));
    let mut args: Vec<(&str, LocArg)> = vec![
        ("name", name.clone().into()),
        ("officer", officer.into()),
        ("job", job.into()),
    ];
    if let Some(reason) = reason {
        args.push(("reason", reason.into()));
    }
    let transition = status_transition(old_status, status);
    let text = loc(
        world,
        &format!("criminal-records-console-{transition}"),
        &args,
    );
    crate::radio::send_radio_message(
        world,
        console,
        &text,
        &component.security_channel,
        console,
        true,
    );
    let user_name = world.entity_name(user);
    add_admin_log(
        world,
        LogType::Identity,
        LogImpact::Low,
        &format!("{user_name} changed criminal status for {name} to \"{transition}\""),
        &[],
        &[],
    );
    update_console(world, console);
}

fn add_history(world: &mut World, console: Entity, user: Entity, line: &str) {
    let Some(key) = check_selected(world, console, user) else {
        return;
    };
    let max = world
        .get::<CriminalRecordsConsole>(console)
        .map_or(256, |c| c.max_string_length);
    let line = line.trim();
    let length = line.chars().count();
    if length < 1 || length > max {
        return;
    }
    let officer = officer_name(world, user);
    if !try_add_history_line(world, key, line, Some(officer)) {
        return;
    }
    update_console(world, console);
}

fn on_message(
    world: &mut World,
    console: Entity,
    user: Entity,
    message: CriminalRecordsConsoleMessage,
) {
    match message {
        CriminalRecordsConsoleMessage::Select(key) => {
            if let Some(mut c) = world.get_mut::<CriminalRecordsConsole>(console) {
                c.active_key = key;
            }
            update_console(world, console);
        }
        CriminalRecordsConsoleMessage::SetStatusFilter(status) => {
            if let Some(mut c) = world.get_mut::<CriminalRecordsConsole>(console) {
                c.filter_status = status;
            }
            update_console(world, console);
        }
        CriminalRecordsConsoleMessage::SetFilter(filter) => {
            let changed = world
                .get::<CriminalRecordsConsole>(console)
                .is_some_and(|c| c.filter.as_ref() != Some(&filter));
            if changed {
                if let Some(mut c) = world.get_mut::<CriminalRecordsConsole>(console) {
                    c.filter = Some(filter);
                }
                update_console(world, console);
            }
        }
        CriminalRecordsConsoleMessage::ChangeStatus(status, reason) => {
            change_status(world, console, user, status, reason);
        }
        CriminalRecordsConsoleMessage::AddHistory(line) => add_history(world, console, user, &line),
        CriminalRecordsConsoleMessage::DeleteHistory(index) => {
            let Some(key) = check_selected(world, console, user) else {
                return;
            };
            if try_delete_history(world, key, index) {
                update_console(world, console);
            }
        }
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<CriminalRecordsConsole>();
    world.register_data_component::<Identity>();
    world.register_data_component::<CriminalRecordIcon>();
    world.register_net_serde::<CriminalRecordIcon>();
    if !side.is_server() {
        return;
    }
    world.register_ui_message::<CriminalRecordsConsoleMessage>();
    // К новой общей записи — пустая криминальная (`OnGeneralRecordCreated`).
    world.subscribe_broadcast::<GeneralRecordCreated>(|world, event| {
        station_records::add_record_entry_at(world, event.key, CriminalRecord::default());
        station_records::synchronize(world, event.key);
    });
    // Как в SS14: обработчики консоли на события записей (`RecordModifiedEvent`,
    // `GeneralRecordCreatedEvent`) не срабатывают — события широковещательные; окно
    // обновляется при открытии и после действий в нём.
    world.subscribe::<CriminalRecordsConsole, BoundUiOpened>(|world, console, _| {
        update_console(world, console)
    });
    world.subscribe::<CriminalRecordsConsole, BoundUiMessage<CriminalRecordsConsoleMessage>>(
        |world, console, event| {
            let user = event.actor;
            let message = event.message.clone();
            on_message(world, console, user, message);
        },
    );
}

#[cfg(test)]
mod tests;
