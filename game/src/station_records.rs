//! Записи станции: при появлении игрока с должностью — общая запись (имя, возраст, должность и
//! её значок, вид, род, порядок должности, отпечатки, ДНК), ключ записи — на его ID-карте (или
//! карте в КПК); повторное появление тем же персонажем берёт старую запись. Таблицы записей по
//! видам с общими ключами, «недавно тронутые» для синхронизации, события создания, изменения и
//! удаления. Консоль записей: список с фильтром (имя, должность, вид, отпечатки, ДНК),
//! карточка записи, удаление (если консоль позволяет). Образец — `StationRecordsSystem`
//! (`.API`, `.Helpers`), `StationRecordSet`, `StationRecordKey`, `GeneralStationRecord`,
//! `StationRecordKeyStorageSystem`, `SharedGeneralStationRecordConsoleSystem`,
//! `StationRecordsFilter` SS14 @ 2f4a2aad.
//!
//! В SS14 окно строит список из сетевого компонента записей станции; здесь записи станции идут
//! в состоянии окна, а выбор и фильтр живут на клиенте, как у SS14. Открытые окна обновляются
//! при каждом изменении записей (в SS14 — по новому состоянию компонента на клиенте:
//! обработчики событий записей на консоли не срабатывают, события широковещательные). Нет
//! пока: смены имени записи при переименовании (`EntityRenamedEvent`).

use std::collections::{BTreeMap, BTreeSet};

use astrocore_ecs::{EventWorldExt, RegistryWorldExt};
use astrocore_prototypes::Prototypes;
use astrocore_ui::{BoundUiMessage, BoundUiOpened, UiWorldExt, UserInterface};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::examine::loc;
use crate::game_ticker::PlayerSpawnComplete;
use crate::inventory::InventoryWorldExt;
use crate::profiles::{Gender, HumanoidCharacterProfile};

/// Окно консоли записей (`GeneralStationRecordConsoleKey.Key`).
pub const GENERAL_RECORDS_UI_KEY: &str = "enum.GeneralStationRecordConsoleKey.Key";

/// Ключ записи (`StationRecordKey`): номер и станция.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct StationRecordKey {
    pub id: u32,
    pub station: Entity,
}

/// Общая запись (`GeneralStationRecord`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GeneralStationRecord {
    pub name: String,
    pub age: i32,
    pub job_title: String,
    pub job_icon: String,
    pub job_prototype: String,
    pub species: String,
    pub gender: Gender,
    pub display_priority: i32,
    pub fingerprint: Option<String>,
    pub dna: Option<String>,
}

/// Вид записи: своя таблица в наборе.
pub trait StationRecord: Clone {
    fn table(set: &StationRecordSet) -> &BTreeMap<u32, Self>;
    fn table_mut(set: &mut StationRecordSet) -> &mut BTreeMap<u32, Self>;
}

impl StationRecord for GeneralStationRecord {
    fn table(set: &StationRecordSet) -> &BTreeMap<u32, Self> {
        &set.general
    }
    fn table_mut(set: &mut StationRecordSet) -> &mut BTreeMap<u32, Self> {
        &mut set.general
    }
}

impl StationRecord for crate::criminal_records::CriminalRecord {
    fn table(set: &StationRecordSet) -> &BTreeMap<u32, Self> {
        &set.criminal
    }
    fn table_mut(set: &mut StationRecordSet) -> &mut BTreeMap<u32, Self> {
        &mut set.criminal
    }
}

/// Набор записей станции (`StationRecordSet`): таблицы видов с общими ключами.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StationRecordSet {
    current_record_id: u32,
    pub keys: BTreeSet<u32>,
    recently_accessed: BTreeSet<u32>,
    general: BTreeMap<u32, GeneralStationRecord>,
    criminal: BTreeMap<u32, crate::criminal_records::CriminalRecord>,
}

impl StationRecordSet {
    /// Все записи вида; чтение помечает их тронутыми (`GetRecordsOfType`).
    pub fn records_of_type<T: StationRecord>(&mut self) -> Vec<(u32, T)> {
        let list: Vec<(u32, T)> = T::table(self)
            .iter()
            .map(|(k, v)| (*k, v.clone()))
            .collect();
        self.recently_accessed.extend(list.iter().map(|(k, _)| *k));
        list
    }

    /// Новая запись под новым ключом (`AddRecordEntry`).
    pub fn add_record_entry<T: StationRecord>(&mut self, entry: T) -> u32 {
        let key = self.current_record_id;
        self.current_record_id += 1;
        self.add_record_entry_at(key, entry);
        key
    }

    /// Запись под ключом.
    pub fn add_record_entry_at<T: StationRecord>(&mut self, key: u32, entry: T) {
        self.keys.insert(key);
        T::table_mut(self).insert(key, entry);
    }

    /// Запись вида по ключу; чтение помечает её тронутой (`TryGetRecordEntry`).
    pub fn record_entry<T: StationRecord>(&mut self, key: u32) -> Option<T> {
        if !self.keys.contains(&key) {
            return None;
        }
        let entry = T::table(self).get(&key).cloned()?;
        self.recently_accessed.insert(key);
        Some(entry)
    }

    /// Запись для правки на месте; помечается тронутой.
    pub fn record_entry_mut<T: StationRecord>(&mut self, key: u32) -> Option<&mut T> {
        if !self.keys.contains(&key) {
            return None;
        }
        self.recently_accessed.insert(key);
        T::table_mut(self).get_mut(&key)
    }

    pub fn has_record_entry<T: StationRecord>(&self, key: u32) -> bool {
        self.keys.contains(&key) && T::table(self).contains_key(&key)
    }

    pub fn recently_accessed(&self) -> Vec<u32> {
        self.recently_accessed.iter().copied().collect()
    }

    /// Убрать все записи ключа (`RemoveAllRecords`).
    pub fn remove_all_records(&mut self, key: u32) -> bool {
        if !self.keys.remove(&key) {
            return false;
        }
        self.general.remove(&key);
        self.criminal.remove(&key);
        true
    }
}

/// Записи станции (`StationRecordsComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StationRecords {
    #[serde(skip)]
    pub records: StationRecordSet,
}

/// Ключ записи на ID-карте (`StationRecordKeyStorageComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StationRecordKeyStorage {
    #[serde(skip)]
    pub key: Option<StationRecordKey>,
}

/// Консоль записей (`GeneralStationRecordConsoleComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneralStationRecordConsole {
    #[serde(default)]
    pub can_delete_entries: bool,
}

/// Общая запись создана (`GeneralRecordCreatedEvent`). Широковещательно.
#[derive(Debug, Clone)]
pub struct GeneralRecordCreated {
    pub key: StationRecordKey,
    pub record: GeneralStationRecord,
    pub profile: HumanoidCharacterProfile,
}

/// Запись изменена (`RecordModifiedEvent`). Широковещательно.
#[derive(Debug, Clone, Copy)]
pub struct RecordModified {
    pub key: StationRecordKey,
}

/// Запись удалена (`RecordRemovedEvent`). Широковещательно.
#[derive(Debug, Clone, Copy)]
pub struct RecordRemoved {
    pub key: StationRecordKey,
}

/// Чем фильтровать (`StationRecordFilterType`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum StationRecordFilterType {
    #[default]
    Name,
    Job,
    Species,
    Prints,
    Dna,
}

impl StationRecordFilterType {
    pub const ALL: [Self; 5] = [
        Self::Name,
        Self::Job,
        Self::Species,
        Self::Prints,
        Self::Dna,
    ];

    /// Ключ строки (`general-station-record-{type}-filter`).
    pub fn loc_key(self) -> &'static str {
        match self {
            Self::Name => "general-station-record-name-filter",
            Self::Job => "general-station-record-job-filter",
            Self::Species => "general-station-record-species-filter",
            Self::Prints => "general-station-record-prints-filter",
            Self::Dna => "general-station-record-dna-filter",
        }
    }
}

/// Фильтр (`StationRecordsFilter`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StationRecordsFilter {
    pub kind: StationRecordFilterType,
    pub value: String,
}

fn contains_ignore_case(text: &str, part: &str) -> bool {
    text.to_lowercase().contains(&part.to_lowercase())
}

/// Пропустить ли запись (`IsSkipped`). Как в SS14: запись без отпечатков или ДНК фильтр по ним
/// не убирает.
pub fn is_skipped(filter: Option<&StationRecordsFilter>, record: &GeneralStationRecord) -> bool {
    let Some(filter) = filter else {
        return false;
    };
    if filter.value.is_empty() {
        return false;
    }
    let value = filter.value.to_lowercase();
    let code = |code: &Option<String>| {
        code.as_ref()
            .is_some_and(|c| !c.to_lowercase().starts_with(&value))
    };
    match filter.kind {
        StationRecordFilterType::Name => !contains_ignore_case(&record.name, &value),
        StationRecordFilterType::Job => !contains_ignore_case(&record.job_title, &value),
        StationRecordFilterType::Species => !contains_ignore_case(&record.species, &value),
        StationRecordFilterType::Prints => code(&record.fingerprint),
        StationRecordFilterType::Dna => code(&record.dna),
    }
}

/// Список «ключ → имя» с фильтром (`BuildListing`).
pub fn build_listing(
    records: &[(u32, GeneralStationRecord)],
    filter: Option<&StationRecordsFilter>,
) -> BTreeMap<u32, String> {
    records
        .iter()
        .filter(|(_, r)| !is_skipped(filter, r))
        .map(|(k, r)| (*k, r.name.clone()))
        .collect()
}

/// Состояние окна консоли: записи станции консоли (`None` — у станции нет записей).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GeneralStationRecordConsoleState {
    pub records: Option<Vec<(u32, GeneralStationRecord)>>,
    pub can_delete_entries: bool,
}

/// Действия в окне (`DeleteStationRecord`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum GeneralStationRecordConsoleMessage {
    Delete(u32),
}

// API.

fn records_mut(
    world: &mut World,
    station: Entity,
) -> Option<bevy_ecs::world::Mut<'_, StationRecords>> {
    world.get_mut::<StationRecords>(station)
}

/// Положить ключ на ID-карту, в КПК — на вставленную карту (`SetIdKey`).
pub fn set_id_key(world: &mut World, id: Option<Entity>, key: StationRecordKey) {
    let Some(id) = id else {
        return;
    };
    let storage = if world.get::<crate::access::Pda>(id).is_some() {
        crate::access::get_id_card(world, id).unwrap_or(id)
    } else {
        id
    };
    if let Some(mut storage) = world.get_mut::<StationRecordKeyStorage>(storage) {
        storage.key = Some(key);
    }
}

/// Ключ на карте (`StationRecordKeyStorage.Key`).
pub fn id_key(world: &World, card: Entity) -> Option<StationRecordKey> {
    world.get::<StationRecordKeyStorage>(card)?.key
}

/// Убрать ключ с карты (`RemoveKey`).
pub fn remove_key(world: &mut World, card: Entity) -> Option<StationRecordKey> {
    world.get_mut::<StationRecordKeyStorage>(card)?.key.take()
}

/// Удалить все записи ключа (`RemoveRecord`).
pub fn remove_record(world: &mut World, key: StationRecordKey) -> bool {
    let removed =
        records_mut(world, key.station).is_some_and(|mut r| r.records.remove_all_records(key.id));
    if removed {
        world.raise_broadcast(&mut RecordRemoved { key });
    }
    removed
}

/// Новая запись станции (`AddRecordEntry(station, record)`).
pub fn add_record_entry<T: StationRecord>(
    world: &mut World,
    station: Entity,
    record: T,
) -> Option<StationRecordKey> {
    let id = records_mut(world, station)?
        .records
        .add_record_entry(record);
    Some(StationRecordKey { id, station })
}

/// Запись под готовым ключом (`AddRecordEntry(key, record)`).
pub fn add_record_entry_at<T: StationRecord>(world: &mut World, key: StationRecordKey, record: T) {
    if let Some(mut records) = records_mut(world, key.station) {
        records.records.add_record_entry_at(key.id, record);
    }
}

/// Запись вида (`TryGetRecord`).
pub fn record<T: StationRecord>(world: &mut World, key: StationRecordKey) -> Option<T> {
    records_mut(world, key.station)?
        .records
        .record_entry(key.id)
}

/// Поправить запись на месте.
pub fn modify_record<T: StationRecord>(
    world: &mut World,
    key: StationRecordKey,
    change: impl FnOnce(&mut T),
) -> bool {
    let Some(mut records) = records_mut(world, key.station) else {
        return false;
    };
    match records.records.record_entry_mut::<T>(key.id) {
        Some(record) => {
            change(record);
            true
        }
        None => false,
    }
}

/// Все записи вида станции (`GetRecordsOfType`).
pub fn records_of_type<T: StationRecord>(world: &mut World, station: Entity) -> Vec<(u32, T)> {
    records_mut(world, station).map_or_else(Vec::new, |mut r| r.records.records_of_type())
}

/// Имя записи (`RecordName`).
pub fn record_name(world: &mut World, key: StationRecordKey) -> String {
    record::<GeneralStationRecord>(world, key).map_or_else(String::new, |r| r.name)
}

/// Запись по имени (`GetRecordByName`).
pub fn record_by_name(world: &mut World, station: Entity, name: &str) -> Option<u32> {
    world.get::<StationRecords>(station)?;
    records_of_type::<GeneralStationRecord>(world, station)
        .into_iter()
        .find(|(_, r)| r.name == name)
        .map(|(id, _)| id)
}

/// Сообщить об изменении тронутых записей станции (`Synchronize(station)`).
pub fn synchronize_station(world: &mut World, station: Entity) {
    let Some(mut records) = records_mut(world, station) else {
        return;
    };
    let keys = records.records.recently_accessed();
    records.records.recently_accessed.clear();
    for id in keys {
        world.raise_broadcast(&mut RecordModified {
            key: StationRecordKey { id, station },
        });
    }
}

/// Сообщить об изменении записи (`Synchronize(key)`).
pub fn synchronize(world: &mut World, key: StationRecordKey) {
    if world.get::<StationRecords>(key.station).is_none() {
        return;
    }
    world.raise_broadcast(&mut RecordModified { key });
    if let Some(mut records) = records_mut(world, key.station) {
        records.records.recently_accessed.remove(&key.id);
    }
}

/// Веса должностей для показа (`JobUIComparer.TryCreate`): веса `Default`, поверх — веса
/// карты станции; без `Default` — нет.
pub fn job_ui_weights(world: &World, station: Entity) -> Option<BTreeMap<String, i32>> {
    let prototypes = world.get_resource::<Prototypes>()?;
    let weights = |id: &str| -> BTreeMap<String, i32> {
        prototypes
            .resolved_node("jobWeight", id)
            .and_then(|n| n.get("weights"))
            .and_then(astrocore_data::DataNode::as_map)
            .map(|m| {
                m.iter()
                    .filter_map(|(k, v)| Some((k.to_owned(), v.as_str()?.trim().parse().ok()?)))
                    .collect()
            })
            .unwrap_or_default()
    };
    prototypes.resolved_node("jobWeight", "Default")?;
    let mut all = weights("Default");
    if let Some(map) = world
        .get::<crate::stations::StationData>(station)
        .and_then(|d| d.job_weights.clone())
    {
        all.extend(weights(&map));
    }
    Some(all)
}

/// Порядок должности для показа (`JobUIComparer.GetWeight`); нет веса — ноль.
fn display_priority(world: &World, station: Entity, job: &str) -> i32 {
    job_ui_weights(world, station)
        .and_then(|w| w.get(job).copied())
        .unwrap_or(0)
}

/// Создать общую запись (`CreateGeneralRecord`).
#[allow(clippy::too_many_arguments)]
pub fn create_general_record(
    world: &mut World,
    station: Entity,
    id: Option<Entity>,
    name: &str,
    age: i32,
    species: &str,
    gender: Gender,
    job: &str,
    fingerprint: Option<String>,
    dna: Option<String>,
    profile: &HumanoidCharacterProfile,
) {
    let Some(job_node) = world
        .get_resource::<Prototypes>()
        .and_then(|p| p.resolved_node("job", job).cloned())
    else {
        return;
    };
    // Тот же персонаж снова — старая запись.
    if let Some(existing) = record_by_name(world, station, name) {
        set_id_key(
            world,
            id,
            StationRecordKey {
                id: existing,
                station,
            },
        );
        return;
    }
    let text = |key: &str| crate::entity_effects::text(&job_node, key).unwrap_or_default();
    let record = GeneralStationRecord {
        name: name.to_owned(),
        age,
        job_title: loc(world, &text("name"), &[]),
        job_icon: text("icon"),
        job_prototype: job.to_owned(),
        species: species.to_owned(),
        gender,
        display_priority: display_priority(world, station, job),
        fingerprint,
        dna,
    };
    let Some(key) = add_record_entry(world, station, record.clone()) else {
        return;
    };
    set_id_key(world, id, key);
    world.raise_broadcast(&mut GeneralRecordCreated {
        key,
        record,
        profile: profile.clone(),
    });
}

fn on_player_spawn(world: &mut World, event: &mut PlayerSpawnComplete) {
    let Some(station) = event.station else {
        return;
    };
    if world.get::<StationRecords>(station).is_none() {
        return;
    }
    let Some(job) = event.job.as_deref().filter(|j| !j.is_empty()) else {
        return;
    };
    let job_known = world
        .get_resource::<Prototypes>()
        .is_some_and(|p| p.resolved_node("job", job).is_some());
    if !job_known {
        return;
    }
    let Some(id) = world.slot_entity(event.mob, "id") else {
        return;
    };
    let fingerprint = crate::forensics::fingerprint(world, event.mob);
    let dna = crate::forensics::dna(world, event.mob);
    let profile = event.profile.clone();
    create_general_record(
        world,
        station,
        Some(id),
        &profile.name,
        profile.age,
        &profile.species,
        profile.gender,
        job,
        fingerprint,
        dna,
        &profile,
    );
}

// Консоль.

fn update_console(world: &mut World, console: Entity) {
    let open = world
        .get::<UserInterface>(console)
        .is_some_and(|ui| !ui.actors(GENERAL_RECORDS_UI_KEY).is_empty());
    if !open {
        return;
    }
    let can_delete_entries = world
        .get::<GeneralStationRecordConsole>(console)
        .is_some_and(|c| c.can_delete_entries);
    let records = crate::stations::owning_station(world, console)
        .filter(|s| world.get::<StationRecords>(*s).is_some())
        .map(|s| records_of_type::<GeneralStationRecord>(world, s));
    let state = GeneralStationRecordConsoleState {
        records,
        can_delete_entries,
    };
    world.set_ui_state(console, GENERAL_RECORDS_UI_KEY, &state);
}

fn update_all_consoles(world: &mut World) {
    let consoles: Vec<Entity> = world
        .query_filtered::<Entity, bevy_ecs::query::With<GeneralStationRecordConsole>>()
        .iter(world)
        .collect();
    for console in consoles {
        update_console(world, console);
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<StationRecords>();
    world.register_data_component::<StationRecordKeyStorage>();
    world.register_data_component::<GeneralStationRecordConsole>();
    if !side.is_server() {
        return;
    }
    world.register_ui_message::<GeneralStationRecordConsoleMessage>();
    world.subscribe_broadcast::<PlayerSpawnComplete>(on_player_spawn);
    world.subscribe_broadcast::<GeneralRecordCreated>(|world, _| update_all_consoles(world));
    world.subscribe_broadcast::<RecordModified>(|world, _| update_all_consoles(world));
    world.subscribe_broadcast::<RecordRemoved>(|world, _| update_all_consoles(world));
    world.subscribe::<GeneralStationRecordConsole, BoundUiOpened>(|world, console, _| {
        update_console(world, console)
    });
    world.subscribe::<GeneralStationRecordConsole, BoundUiMessage<GeneralStationRecordConsoleMessage>>(
        |world, console, event| {
            let GeneralStationRecordConsoleMessage::Delete(id) = event.message;
            let can_delete = world
                .get::<GeneralStationRecordConsole>(console)
                .is_some_and(|c| c.can_delete_entries);
            if !can_delete {
                return;
            }
            if let Some(station) = crate::stations::owning_station(world, console) {
                remove_record(world, StationRecordKey { id, station });
            }
            update_console(world, console);
        },
    );
}

#[cfg(test)]
pub(crate) mod tests;
