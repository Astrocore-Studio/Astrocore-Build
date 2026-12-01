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
