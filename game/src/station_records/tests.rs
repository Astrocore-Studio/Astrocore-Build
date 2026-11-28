use super::*;
use crate::testing::{spawn_at, station, world_with};

pub(crate) const PROTOTYPES: &str = r#"
- type: job
  id: Captain
  name: job-name-captain
  icon: JobIconCaptain
- type: job
  id: SecurityOfficer
  name: job-name-security
  icon: JobIconSecurityOfficer
- type: jobWeight
  id: Default
  weights:
    Captain: 100
- type: jobWeight
  id: TestMapWeights
  weights:
    SecurityOfficer: 7
- type: entity
  id: TestIdCard
  components:
  - type: IdCard
  - type: StationRecordKeyStorage
- type: entity
  id: TestRecordsConsole
  components:
  - type: GeneralStationRecordConsole
    canDeleteEntries: true
"#;

pub(crate) struct Scene {
    pub world: World,
    pub grid: Entity,
    pub station: Entity,
}

pub(crate) fn scene_with(extra: &str) -> Scene {
    let mut world = world_with(&format!("{PROTOTYPES}{extra}"));
    let grid = station(&mut world);
    let station = world
        .spawn((
            crate::stations::StationData::default(),
            StationRecords::default(),
        ))
        .id();
    crate::stations::add_grid_to_station(&mut world, station, grid, None);
    Scene {
        world,
        grid,
        station,
    }
}

pub(crate) fn add_person(
    world: &mut World,
    station: Entity,
    card: Option<Entity>,
    name: &str,
    job: &str,
) {
    let profile = HumanoidCharacterProfile::default();
    create_general_record(
        world,
        station,
        card,
        name,
        30,
        "Human",
        Gender::Female,
        job,
        Some("AB12CD".into()),
        Some("GATTACA".into()),
        &profile,
    );
}

#[test]
fn general_record_is_created_with_job_data_and_key_on_card() {
    let Scene {
        mut world,
        grid,
        station,
    } = scene_with("");
    world
        .get_mut::<crate::stations::StationData>(station)
        .unwrap()
        .job_weights = Some("TestMapWeights".into());
    let card = spawn_at(&mut world, "TestIdCard", grid, 1, 1);
    let created = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
    let count = created.clone();
    world.subscribe_broadcast::<GeneralRecordCreated>(move |_, _| {
        count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    });
    add_person(&mut world, station, Some(card), "Ada", "SecurityOfficer");
    let key = id_key(&world, card).unwrap();
    assert_eq!(key, StationRecordKey { id: 0, station });
    let record = record::<GeneralStationRecord>(&mut world, key).unwrap();
    assert_eq!(record.job_title, "job-name-security");
    assert_eq!(record.job_icon, "JobIconSecurityOfficer");
    // Вес карты станции поверх `Default`.
    assert_eq!(record.display_priority, 7);
    assert_eq!(record.fingerprint.as_deref(), Some("AB12CD"));
    // Тот же персонаж снова — старая запись, без нового события.
    let second = spawn_at(&mut world, "TestIdCard", grid, 2, 1);
    add_person(&mut world, station, Some(second), "Ada", "Captain");
    assert_eq!(id_key(&world, second), Some(key));
    assert_eq!(created.load(std::sync::atomic::Ordering::SeqCst), 1);
    // Неизвестная должность — записи нет.
    add_person(&mut world, station, None, "Bob", "Clown");
    assert_eq!(
        records_of_type::<GeneralStationRecord>(&mut world, station).len(),
        1
    );
}

#[test]
fn record_set_tracks_tables_keys_and_recent_access() {
    let mut set = StationRecordSet::default();
    let a = set.add_record_entry(GeneralStationRecord::default());
    let b = set.add_record_entry(GeneralStationRecord::default());
    assert_eq!((a, b), (0, 1));
    set.add_record_entry_at(a, crate::criminal_records::CriminalRecord::default());
    assert!(set.has_record_entry::<crate::criminal_records::CriminalRecord>(a));
    assert!(!set.has_record_entry::<crate::criminal_records::CriminalRecord>(b));
    assert!(set.recently_accessed().is_empty());
    set.record_entry::<GeneralStationRecord>(b);
    assert_eq!(set.recently_accessed(), [b]);
    assert!(set.remove_all_records(a));
    assert!(!set.remove_all_records(a));
    assert!(!set.has_record_entry::<crate::criminal_records::CriminalRecord>(a));
    // Ключи не переиспользуются.
    assert_eq!(set.add_record_entry(GeneralStationRecord::default()), 2);
}

#[test]
fn filters_match_like_ss14() {
    let record = GeneralStationRecord {
        name: "Ada Lovelace".into(),
        job_title: "Security Officer".into(),
        species: "Human".into(),
        fingerprint: Some("AB12CD".into()),
        ..GeneralStationRecord::default()
    };
    let filter = |kind, value: &str| StationRecordsFilter {
        kind,
        value: value.into(),
    };
    use StationRecordFilterType as T;
    assert!(!is_skipped(None, &record));
    assert!(!is_skipped(Some(&filter(T::Name, "")), &record));
    assert!(!is_skipped(Some(&filter(T::Name, "LOVE")), &record));
    assert!(is_skipped(Some(&filter(T::Name, "bob")), &record));
    assert!(!is_skipped(Some(&filter(T::Job, "officer")), &record));
    // Отпечатки — с начала.
    assert!(!is_skipped(Some(&filter(T::Prints, "ab1")), &record));
    assert!(is_skipped(Some(&filter(T::Prints, "12")), &record));
    // Как в SS14: без ДНК запись не убирается фильтром по ДНК.
    assert!(!is_skipped(Some(&filter(T::Dna, "zzz")), &record));
    let listing = build_listing(&[(3, record)], Some(&filter(T::Species, "hum")));
    assert_eq!(listing.get(&3).map(String::as_str), Some("Ada Lovelace"));
}

#[test]
fn records_are_removed_with_event_and_console_can_delete() {
    let Scene {
        mut world,
        grid,
        station,
    } = scene_with("");
    add_person(&mut world, station, None, "Ada", "Captain");
    let removed = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = removed.clone();
    world.subscribe_broadcast::<RecordRemoved>(move |_, event| {
        seen.lock().unwrap().push(event.key.id)
    });
    let console = spawn_at(&mut world, "TestRecordsConsole", grid, 3, 3);
    let actor = spawn_at(&mut world, "TestIdCard", grid, 4, 3);
    world.raise(
        console,
        &mut BoundUiMessage {
            entity: console,
            actor,
            key: GENERAL_RECORDS_UI_KEY.to_owned(),
            message: GeneralStationRecordConsoleMessage::Delete(0),
        },
    );
    assert_eq!(*removed.lock().unwrap(), [0]);
    assert_eq!(
        record_name(&mut world, StationRecordKey { id: 0, station }),
        ""
    );
    assert!(!remove_record(
        &mut world,
        StationRecordKey { id: 0, station }
    ));
}
