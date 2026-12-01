use astrocore_console::ConfigWorldExt;
use astrocore_ecs::EventWorldExt;
use astrocore_map::ContainerWorldExt;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::*;
use crate::cartridge_loader::{CartridgeMessage, install_program, program_with};
use crate::station_records::tests::{Scene, add_person, scene_with};
use crate::testing::spawn_at;

const PROTOTYPES: &str = r#"
- type: entity
  id: TestPda
  components:
  - type: CartridgeLoader
    uiKey: enum.PdaUiKey.Key
- type: entity
  id: NotekeeperCartridge
  components:
  - type: Cartridge
    programName: notekeeper-program-name
  - type: NotekeeperCartridge
- type: entity
  id: CrewManifestCartridge
  components:
  - type: Cartridge
    programName: crew-manifest-program-name
  - type: CrewManifestCartridge
- type: entity
  id: MedTekCartridge
  components:
  - type: Cartridge
    programName: med-tek-program-name
  - type: MedTekCartridge
- type: entity
  id: NanoTaskCartridge
  components:
  - type: Cartridge
    programName: nano-task-program-name
  - type: NanoTaskCartridge
- type: entity
  id: NetProbeCartridge
  components:
  - type: Cartridge
    programName: net-probe-program-name
  - type: NetProbeCartridge
- type: entity
  id: LogProbeCartridge
  components:
  - type: Cartridge
    programName: log-probe-program-name
  - type: LogProbeCartridge
- type: entity
  id: AstroNavCartridge
  components:
  - type: Cartridge
    programName: astro-nav-program-name
  - type: AstroNavCartridge
- type: entity
  id: PaperAccessLogs
  components:
  - type: Paper
- type: entity
  id: TestDevice
  name: device
  components:
  - type: DeviceNetwork
    deviceNetId: Wired
    receiveFrequency: 1280
  - type: AccessReader
- type: entity
  id: PaperNanoTaskItem
  components:
  - type: Paper
  - type: NanoTaskPrinted
"#;

fn setup() -> (Scene, Entity) {
    let mut scene = scene_with(PROTOTYPES);
    let pda = spawn_at(&mut scene.world, "TestPda", scene.grid, 1, 1);
    (scene, pda)
}

fn note(world: &mut World, pda: Entity, program: Entity, action: NotekeeperUiAction, text: &str) {
    let mut event = CartridgeMessage {
        loader: pda,
        actor: pda,
        message: NotekeeperUiMessage {
            action,
            note: text.into(),
        },
    };
    world.raise(program, &mut event);
}

#[test]
fn notes_are_added_and_the_first_copy_removed() {
    let (Scene { mut world, .. }, pda) = setup();
    assert!(install_program(
        &mut world,
        pda,
        "NotekeeperCartridge",
        true
    ));
    let program = program_with::<NotekeeperCartridge>(&world, pda).unwrap();
    note(&mut world, pda, program, NotekeeperUiAction::Add, "a");
    note(&mut world, pda, program, NotekeeperUiAction::Add, "b");
    note(&mut world, pda, program, NotekeeperUiAction::Add, "a");
    note(&mut world, pda, program, NotekeeperUiAction::Remove, "a");
    assert_eq!(
        world.get::<NotekeeperCartridge>(program).unwrap().notes,
        vec!["b".to_owned(), "a".to_owned()]
    );
}

#[test]
fn the_manifest_sorts_by_job_weight_then_name() {
    let (
        Scene {
            mut world, station, ..
        },
        _,
    ) = setup();
    world
        .get_mut::<crate::stations::StationData>(station)
        .unwrap()
        .job_weights = Some("TestMapWeights".into());
    add_person(&mut world, station, None, "Al", "SecurityOfficer");
    add_person(&mut world, station, None, "Zed", "Captain");
    add_person(&mut world, station, None, "bob", "SecurityOfficer");
    let (_, entries) = crate::crew_manifest::crew_manifest(&world, station);
    let names: Vec<String> = entries
        .unwrap()
        .entries
        .into_iter()
        .map(|e| e.name)
        .collect();
    assert_eq!(names, ["Zed", "Al", "bob"]);
}

#[test]
fn the_manifest_program_obeys_the_unsecure_setting() {
    let (Scene { mut world, .. }, pda) = setup();
    world
        .set_cvar(&crew_manifest::CREW_MANIFEST_UNSECURE, false)
        .unwrap();
    assert!(!install_program(
        &mut world,
        pda,
        "CrewManifestCartridge",
        false
    ));
    world
        .set_cvar(&crew_manifest::CREW_MANIFEST_UNSECURE, true)
        .unwrap();
    // Включение ставит программу в загрузчик.
    assert!(program_with::<CrewManifestCartridge>(&world, pda).is_some());
}

#[test]
fn med_tek_makes_the_pda_a_health_analyzer_while_installed() {
    let (Scene { mut world, .. }, pda) = setup();
    assert!(install_program(&mut world, pda, "MedTekCartridge", true));
    assert!(
        world
            .get::<crate::health_analyzer::HealthAnalyzer>(pda)
            .is_some()
    );
    let program = program_with::<MedTekCartridge>(&world, pda).unwrap();
    world.remove_from_container(program, None).unwrap();
    assert!(
        world
            .get::<crate::health_analyzer::HealthAnalyzer>(pda)
            .is_none()
    );
}

#[test]
fn the_wanted_list_has_people_with_a_status_or_history() {
    let (
        Scene {
            mut world, station, ..
        },
        _,
    ) = setup();
    add_person(&mut world, station, None, "Al", "Captain");
    add_person(&mut world, station, None, "Bob", "SecurityOfficer");
    assert!(wanted_list::wanted_records(&mut world, station).is_empty());
    let records = crate::station_records::records_of_type::<
        crate::station_records::GeneralStationRecord,
    >(&mut world, station);
    let bob = records.iter().find(|(_, r)| r.name == "Bob").unwrap().0;
    let key = crate::station_records::StationRecordKey { id: bob, station };
    crate::criminal_records::try_change_status(
        &mut world,
        key,
        crate::criminal_records::SecurityStatus::Wanted,
        Some("theft".into()),
        None,
    );
    let wanted = wanted_list::wanted_records(&mut world, station);
    assert_eq!(wanted.len(), 1);
    assert_eq!(wanted[0].target_info.name, "Bob");
    assert_eq!(wanted[0].reason.as_deref(), Some("theft"));
}

fn task(world: &mut World, pda: Entity, program: Entity, message: NanoTaskUiMessage) {
    let mut event = CartridgeMessage {
        loader: pda,
        actor: pda,
        message,
    };
    world.raise(program, &mut event);
}

fn item(description: &str, priority: NanoTaskPriority) -> NanoTaskItem {
    NanoTaskItem {
        description: description.into(),
        task_is_for: "Cargo".into(),
        is_task_done: false,
        priority,
    }
}

#[test]
fn nano_tasks_are_added_updated_and_deleted_by_id() {
    let (Scene { mut world, .. }, pda) = setup();
    assert!(install_program(&mut world, pda, "NanoTaskCartridge", true));
    let program = program_with::<NanoTaskCartridge>(&world, pda).unwrap();
    task(
        &mut world,
        pda,
        program,
        NanoTaskUiMessage::AddTask(item("cake", NanoTaskPriority::High)),
    );
    task(
        &mut world,
        pda,
        program,
        NanoTaskUiMessage::AddTask(item(&"x".repeat(31), NanoTaskPriority::Low)),
    );
    task(
        &mut world,
        pda,
        program,
        NanoTaskUiMessage::AddTask(item("pie", NanoTaskPriority::Low)),
    );
    let mut done = item("cake", NanoTaskPriority::High);
    done.is_task_done = true;
    task(
        &mut world,
        pda,
        program,
        NanoTaskUiMessage::UpdateTask(NanoTaskItemAndId { id: 1, data: done }),
    );
    task(&mut world, pda, program, NanoTaskUiMessage::DeleteTask(2));
    let comp = world.get::<NanoTaskCartridge>(program).unwrap();
    assert_eq!(comp.counter, 3);
    assert_eq!(comp.tasks.len(), 1);
    assert_eq!(comp.tasks[0].id, 1);
    assert!(comp.tasks[0].data.is_task_done);
}

#[test]
fn a_printed_nano_task_goes_back_into_the_pda() {
    let (Scene { mut world, .. }, pda) = setup();
    assert!(install_program(&mut world, pda, "NanoTaskCartridge", true));
    let program = program_with::<NanoTaskCartridge>(&world, pda).unwrap();
    task(
        &mut world,
        pda,
        program,
        NanoTaskUiMessage::PrintTask(item("cake", NanoTaskPriority::High)),
    );
    // Второй раз в те же 5 с не печатается.
    task(
        &mut world,
        pda,
        program,
        NanoTaskUiMessage::PrintTask(item("pie", NanoTaskPriority::Low)),
    );
    let printed: Vec<Entity> = world
        .query_filtered::<Entity, bevy_ecs::query::With<NanoTaskPrinted>>()
        .iter(&world)
        .collect();
    assert_eq!(printed.len(), 1);
    let paper = printed[0];
    let content = world
        .get::<crate::paper::Paper>(paper)
        .unwrap()
        .content
        .clone();
    assert_eq!(
        content,
        "nano-task-printed-description\nnano-task-printed-requester\nnano-task-printed-high-priority"
    );
    let mut event = crate::interaction::InteractUsing {
        user: pda,
        used: paper,
        target: pda,
        click: astrocore_map::MapCoordinates::new(astrocore_map::MapId(0), Default::default()),
        handled: false,
    };
    world.raise(pda, &mut event);
    assert!(event.handled);
    let comp = world.get::<NanoTaskCartridge>(program).unwrap();
    assert_eq!(comp.tasks[0].data.description, "cake");
}

fn click(world: &mut World, pda: Entity, target: Entity) {
    let mut event = crate::interaction::AfterInteract {
        user: pda,
        used: pda,
        target: Some(target),
        click: astrocore_map::MapCoordinates::new(astrocore_map::MapId(0), Default::default()),
        can_reach: true,
        handled: false,
    };
    world.raise(pda, &mut event);
}

#[test]
fn the_net_probe_saves_each_device_once() {
    let (
        Scene {
            mut world, grid, ..
        },
        pda,
    ) = setup();
    assert!(install_program(&mut world, pda, "NetProbeCartridge", true));
    let program = program_with::<NetProbeCartridge>(&world, pda).unwrap();
    let device = spawn_at(&mut world, "TestDevice", grid, 2, 2);
    click(&mut world, pda, device);
    click(&mut world, pda, device);
    let probed = world
        .get::<NetProbeCartridge>(program)
        .unwrap()
        .probed_devices
        .clone();
    assert_eq!(probed.len(), 1);
    assert_eq!(probed[0].name, "device");
    assert_eq!(probed[0].frequency, "128.0");
    assert_eq!(probed[0].net_id, "Wired");
    assert_eq!(
        probed[0].address,
        crate::device_network::address_of(&world, device)
    );
}

#[test]
fn the_log_probe_pulls_newest_first_and_prints() {
    let (
        Scene {
            mut world, grid, ..
        },
        pda,
    ) = setup();
    assert!(install_program(&mut world, pda, "LogProbeCartridge", true));
    let program = program_with::<LogProbeCartridge>(&world, pda).unwrap();
    let device = spawn_at(&mut world, "TestDevice", grid, 2, 2);
    // Без снятого журнала печатать нечего.
    let mut print = CartridgeMessage {
        loader: pda,
        actor: pda,
        message: LogProbePrintMessage,
    };
    world.raise(program, &mut print);
    for name in ["Al", "Bo"] {
        crate::access::log_access_named(
            &mut world,
            device,
            name,
            Some(std::time::Duration::from_secs(61)),
            false,
        );
    }
    click(&mut world, pda, device);
    let comp = world.get::<LogProbeCartridge>(program).unwrap().clone();
    assert_eq!(comp.entity_name, "device");
    let names: Vec<&str> = comp
        .pulled_access_logs
        .iter()
        .map(|l| l.accessor.as_str())
        .collect();
    assert_eq!(names, ["Bo", "Al"]);
    world.raise(program, &mut print);
    let papers: Vec<Entity> = world
        .query_filtered::<Entity, bevy_ecs::query::With<crate::paper::Paper>>()
        .iter(&world)
        .collect();
    assert_eq!(papers.len(), 1);
    assert_eq!(
        crate::labels::label_text(&world, papers[0]).as_deref(),
        Some("device")
    );
}

#[test]
fn astro_nav_makes_the_pda_a_gps_while_installed() {
    let (Scene { mut world, .. }, pda) = setup();
    assert!(install_program(&mut world, pda, "AstroNavCartridge", true));
    assert!(world.get::<crate::gps::HandheldGps>(pda).is_some());
    let text = crate::gps::coordinates_text(&world, pda);
    assert_eq!(text, "handheld-gps-coordinates-title");
    let program = program_with::<AstroNavCartridge>(&world, pda).unwrap();
    assert!(crate::cartridge_loader::uninstall_program(
        &mut world, pda, program
    ));
    astrocore_ecs::LifecycleWorldExt::flush_deletions(&mut world);
    assert!(world.get::<crate::gps::HandheldGps>(pda).is_none());
}
