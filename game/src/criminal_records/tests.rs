use super::*;
use crate::station_records::tests::{Scene, add_person, scene_with};
use crate::testing::spawn_at;

const PROTOTYPES: &str = r#"
- type: entity
  id: TestSecurityConsole
  components:
  - type: CriminalRecordsConsole
    maxStringLength: 10
  - type: AccessReader
    access: [ [ Security ] ]
- type: entity
  id: TestOfficer
  components:
  - type: IdCard
    fullName: Bob
    jobTitle: security officer
  - type: Access
    tags: [ Security ]
- type: entity
  id: TestAda
  name: Ada
  components:
  - type: Identity
- type: entity
  id: TestClown
  components:
  - type: Access
    tags: [ Theatre ]
"#;

struct Setup {
    world: World,
    console: Entity,
    officer: Entity,
    clown: Entity,
    key: StationRecordKey,
}

fn setup() -> Setup {
    let Scene {
        mut world,
        grid,
        station,
    } = scene_with(PROTOTYPES);
    add_person(&mut world, station, None, "Ada", "Captain");
    let console = spawn_at(&mut world, "TestSecurityConsole", grid, 1, 1);
    let officer = spawn_at(&mut world, "TestOfficer", grid, 2, 1);
    let clown = spawn_at(&mut world, "TestClown", grid, 3, 1);
    Setup {
        world,
        console,
        officer,
        clown,
        key: StationRecordKey { id: 0, station },
    }
}

fn criminal(world: &mut World, key: StationRecordKey) -> CriminalRecord {
    station_records::record::<CriminalRecord>(world, key).unwrap()
}

fn select(world: &mut World, console: Entity, user: Entity, id: Option<u32>) {
    on_message(
        world,
        console,
        user,
        CriminalRecordsConsoleMessage::Select(id),
    );
}

#[test]
fn general_record_gets_an_empty_criminal_record() {
    let Setup { mut world, key, .. } = setup();
    assert_eq!(criminal(&mut world, key), CriminalRecord::default());
}

#[test]
fn status_change_needs_access_selection_and_reason() {
    let Setup {
        mut world,
        console,
        officer,
        clown,
        key,
    } = setup();
    let wanted = |reason: Option<&str>| {
        CriminalRecordsConsoleMessage::ChangeStatus(
            SecurityStatus::Wanted,
            reason.map(str::to_owned),
        )
    };
    // Без выбранной записи — ничего.
    on_message(&mut world, console, officer, wanted(Some("theft")));
    assert_eq!(criminal(&mut world, key).status, SecurityStatus::None);
    select(&mut world, console, officer, Some(0));
    // Без доступа, со слишком длинной или пустой причиной — нет.
    on_message(&mut world, console, clown, wanted(Some("theft")));
    on_message(
        &mut world,
        console,
        officer,
        wanted(Some("far too long reason")),
    );
    on_message(&mut world, console, officer, wanted(Some("   ")));
    assert_eq!(criminal(&mut world, key).status, SecurityStatus::None);
    // Как в SS14: проверка причины отказывает, только если та не подходит ни одному из трёх
    // статусов, — розыск без причины проходит.
    on_message(&mut world, console, officer, wanted(None));
    assert_eq!(criminal(&mut world, key).status, SecurityStatus::Wanted);
    try_change_status(&mut world, key, SecurityStatus::None, None, None);
    // Статус без нужды в причине и с причиной — отказ.
    on_message(
        &mut world,
        console,
        officer,
        CriminalRecordsConsoleMessage::ChangeStatus(SecurityStatus::Paroled, Some("x".into())),
    );
    assert_eq!(criminal(&mut world, key).status, SecurityStatus::None);
    on_message(&mut world, console, officer, wanted(Some(" theft ")));
    let record = criminal(&mut world, key);
    assert_eq!(record.status, SecurityStatus::Wanted);
    // Как в SS14: в запись — причина как пришла.
    assert_eq!(record.reason.as_deref(), Some(" theft "));
    assert_eq!(
        record.initiator_name.as_deref(),
        Some("Bob (Security Officer)")
    );
    on_message(
        &mut world,
        console,
        officer,
        CriminalRecordsConsoleMessage::ChangeStatus(SecurityStatus::Detained, None),
    );
    let record = criminal(&mut world, key);
    assert_eq!(record.status, SecurityStatus::Detained);
    // Задержание пишет строку в историю с прежней причиной.
    assert_eq!(record.history.len(), 1);
    assert_eq!(
        record.history[0].crime,
        "criminal-records-console-auto-history"
    );
    assert_eq!(
        record.history[0].initiator_name.as_deref(),
        Some("Bob (Security Officer)")
    );
}

#[test]
fn history_lines_are_added_and_deleted() {
    let Setup {
        mut world,
        console,
        officer,
        clown,
        key,
    } = setup();
    select(&mut world, console, officer, Some(0));
    on_message(
        &mut world,
        console,
        officer,
        CriminalRecordsConsoleMessage::AddHistory("  ".into()),
    );
    on_message(
        &mut world,
        console,
        clown,
        CriminalRecordsConsoleMessage::AddHistory("arson".into()),
    );
    on_message(
        &mut world,
        console,
        officer,
        CriminalRecordsConsoleMessage::AddHistory(" arson ".into()),
    );
    on_message(
        &mut world,
        console,
        officer,
        CriminalRecordsConsoleMessage::AddHistory("theft".into()),
    );
    let crimes: Vec<String> = criminal(&mut world, key)
        .history
        .into_iter()
        .map(|h| h.crime)
        .collect();
    assert_eq!(crimes, ["arson", "theft"]);
    on_message(
        &mut world,
        console,
        officer,
        CriminalRecordsConsoleMessage::DeleteHistory(5),
    );
    on_message(
        &mut world,
        console,
        officer,
        CriminalRecordsConsoleMessage::DeleteHistory(0),
    );
    let crimes: Vec<String> = criminal(&mut world, key)
        .history
        .into_iter()
        .map(|h| h.crime)
        .collect();
    assert_eq!(crimes, ["theft"]);
}

#[test]
fn radio_message_depends_on_transition() {
    use SecurityStatus as S;
    assert_eq!(status_transition(S::None, S::Wanted), "wanted");
    assert_eq!(status_transition(S::Wanted, S::Detained), "detained");
    assert_eq!(status_transition(S::Detained, S::None), "released");
    assert_eq!(status_transition(S::Paroled, S::None), "not-parole");
    assert_eq!(status_transition(S::Suspected, S::None), "not-suspected");
    assert_eq!(status_transition(S::Discharged, S::None), "not-wanted");
    assert_eq!(status_transition(S::None, S::Discharged), "released");
}

#[test]
fn status_filter_narrows_the_listing() {
    let Setup {
        mut world,
        console,
        officer,
        key,
        ..
    } = setup();
    add_person(&mut world, key.station, None, "Bob", "Captain");
    try_change_status(
        &mut world,
        key,
        SecurityStatus::Suspected,
        Some("odd".into()),
        None,
    );
    on_message(
        &mut world,
        console,
        officer,
        CriminalRecordsConsoleMessage::SetStatusFilter(SecurityStatus::Suspected),
    );
    assert_eq!(
        world
            .get::<CriminalRecordsConsole>(console)
            .unwrap()
            .filter_status,
        SecurityStatus::Suspected
    );
    // Тот же статус — без изменений.
    assert!(!try_change_status(
        &mut world,
        key,
        SecurityStatus::Suspected,
        None,
        None
    ));
    assert!(try_change_status(
        &mut world,
        key,
        SecurityStatus::None,
        None,
        None
    ));
}

#[test]
fn status_icon_follows_the_record_by_name() {
    let Setup {
        mut world,
        key,
        console,
        ..
    } = setup();
    let grid = world
        .get::<astrocore_map::Transform>(console)
        .and_then(|t| t.grid())
        .unwrap();
    let ada = spawn_at(&mut world, "TestAda", grid, 4, 1);
    let icon = |world: &World| {
        world
            .get::<CriminalRecordIcon>(ada)
            .map(|c| c.status_icon.clone())
    };
    assert_eq!(icon(&world), None);
    let reason = Some("theft".to_owned());
    assert!(try_change_status(
        &mut world,
        key,
        SecurityStatus::Wanted,
        reason,
        None
    ));
    assert_eq!(icon(&world).as_deref(), Some("SecurityIconWanted"));
    try_change_status(&mut world, key, SecurityStatus::Detained, None, None);
    assert_eq!(icon(&world).as_deref(), Some("SecurityIconIncarcerated"));
    try_change_status(&mut world, key, SecurityStatus::None, None, None);
    assert_eq!(icon(&world), None);
}
