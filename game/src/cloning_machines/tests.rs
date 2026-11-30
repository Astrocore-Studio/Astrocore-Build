use astrocore_ecs::{EventWorldExt, GameWorldExt};
use astrocore_net::{AppearanceValue, AppearanceWorldExt, NetEvent};

use super::*;
use crate::mind::tests::scene;
use crate::testing::spawn_at;

const PROTOTYPES: &str = r#"
- type: damageType
  id: Asphyxiation
  name: damage-type-asphyxiation
- type: damageType
  id: Cellular
  name: damage-type-cellular
- type: species
  id: Human
  name: species-name-human
  prototype: Person
- type: material
  id: Biomass
  stackEntity: MaterialBiomass1
- type: stack
  id: Biomass
  spawn: MaterialBiomass1
  maxCount: 100
- type: entity
  id: MaterialBiomass1
  components:
  - type: Item
  - type: Material
  - type: PhysicalComposition
    materialComposition:
      Biomass: 1
  - type: Stack
    stackType: Biomass
    count: 1
- type: entity
  id: MobObserver
  name: observer
  components:
  - type: MindContainer
  - type: Ghost
  - type: Eye
- type: entity
  id: Person
  name: Urist
  components:
  - type: Body
  - type: HumanoidProfile
  - type: MindContainer
  - type: Damageable
  - type: Injurable
  - type: MobState
  - type: MobThresholds
    thresholds:
      0: Alive
      200: Dead
  - type: Physics
    bodyType: KinematicController
  - type: Fixtures
    fixtures:
      fix1:
        shape: !type:PhysShapeCircle
          radius: 0.35
        density: 185
        mask: [ MobMask ]
- type: cloningSettings
  id: CloningPod
  forceCloning: false
  copyEquipment: null
  copyInternalStorage: false
  copyImplants: false
- type: entity
  id: Pod
  components:
  - type: Transform
    anchored: true
  - type: Appearance
  - type: MaterialStorage
  - type: CloningPod
- type: entity
  id: Scanner
  components:
  - type: Transform
    anchored: true
  - type: Appearance
  - type: MedicalScanner
- type: entity
  id: Console
  components:
  - type: UserInterface
    interfaces:
      enum.CloningConsoleUiKey.Key:
        type: CloningConsoleBoundUserInterface
  - type: CloningConsole
"#;

fn link(world: &mut World, console: Entity, sink: Entity, port: &str) {
    world.raise(
        console,
        &mut NewLink {
            user: None,
            source: console,
            source_port: port.into(),
            sink,
            sink_port: String::new(),
        },
    );
}

fn seconds(world: &mut World, seconds: f64) {
    for _ in 0..(seconds * 30.0).round() as usize {
        world.run_tick();
    }
}

struct Lab {
    world: World,
    session: Entity,
    body: Entity,
    mind: Entity,
    console: Entity,
    pod: Entity,
    scanner: Entity,
}

fn lab() -> Lab {
    let mut scene = scene(PROTOTYPES);
    let (session, _, body, mind) = scene.player(1);
    let grid = scene.grid;
    let world = &mut scene.world;
    world.change_mob_state(body, MobState::Dead, None);
    assert!(crate::ghost::on_ghost_attempt(
        world, mind, true, false, false
    ));
    let console = spawn_at(world, "Console", grid, 4, 4);
    let pod = spawn_at(world, "Pod", grid, 5, 4);
    let scanner = spawn_at(world, "Scanner", grid, 3, 4);
    crate::materials::try_set_material_amount(world, pod, "Biomass", 200);
    link(world, console, scanner, CONSOLE_SCANNER_PORT);
    link(world, console, pod, CONSOLE_POD_PORT);
    let Scene { world, .. } = scene;
    Lab {
        world,
        session,
        body,
        mind,
        console,
        pod,
        scanner,
    }
}

use crate::mind::tests::Scene;

fn answer(world: &mut World, session: Entity, accept: bool) {
    world.raise_broadcast(&mut NetEvent {
        session: Some(session),
        event: AcceptCloningChoice { accept },
    });
}

#[test]
fn console_clones_dead_body_and_player_moves_in() {
    let Lab {
        mut world,
        session,
        body,
        mind,
        console,
        pod,
        scanner,
    } = lab();
    assert_eq!(
        console_state(&mut world, console).unwrap().cloning_status,
        ClonerStatus::ScannerEmpty
    );
    insert_body(&mut world, scanner, body);
    let state = console_state(&mut world, console).unwrap();
    assert_eq!(state.cloning_status, ClonerStatus::Ready);
    assert_eq!(state.scanner_body_info.as_deref(), Some("Urist"));
    assert_eq!(
        world.appearance(scanner, SCANNER_VISUALS),
        Some(&AppearanceValue::Text("Death".into()))
    );
    try_clone(&mut world, console);
    assert!(world.get::<ActiveCloningPod>(pod).is_some());
    // Масса ≈ 71, лёгкий режим — 70 %: 50 единиц.
    assert_eq!(
        crate::materials::material_amount(&mut world, pod, "Biomass", false),
        150
    );
    let clone = contained(&world, pod, POD_CONTAINER).unwrap();
    assert_eq!(
        console_state(&mut world, console).unwrap().cloning_status,
        ClonerStatus::ClonerOccupied
    );
    // Второй раз — нельзя: капсула занята.
    assert!(!try_cloning(&mut world, pod, body, mind, 1.0));
    answer(&mut world, session, true);
    assert_eq!(crate::mind::mind_of(&world, clone), Some(mind));
    assert_eq!(
        world.get::<CloningPod>(pod).unwrap().status,
        CloningPodStatus::Cloning
    );
    seconds(&mut world, 31.0);
    assert!(contained(&world, pod, POD_CONTAINER).is_none());
    assert!(world.get::<ActiveCloningPod>(pod).is_none());
    assert_eq!(
        world.appearance(pod, POD_VISUALS),
        Some(&AppearanceValue::Text("Idle".into()))
    );
}

#[test]
fn cellular_damage_ruins_the_clone() {
    let Lab {
        mut world,
        body,
        console,
        pod,
        scanner,
        ..
    } = lab();
    world
        .get_mut::<crate::damage::Damageable>(body)
        .unwrap()
        .damage = crate::damage::DamageSpecifier::new([(
        "Cellular",
        crate::fixed_point::FixedPoint2::new(100),
    )]);
    insert_body(&mut world, scanner, body);
    try_clone(&mut world, console);
    assert_eq!(
        world.get::<CloningPod>(pod).unwrap().status,
        CloningPodStatus::Gore
    );
    assert!(contained(&world, pod, POD_CONTAINER).is_none());
    seconds(&mut world, 31.0);
    assert!(world.get::<ActiveCloningPod>(pod).is_none());
    assert!(!world.get::<CloningPod>(pod).unwrap().failed_clone);
}

#[test]
fn not_enough_biomass_and_living_occupant_block_cloning() {
    let Lab {
        mut world,
        body,
        mind,
        pod,
        scanner,
        console,
        ..
    } = lab();
    crate::materials::try_set_material_amount(&mut world, pod, "Biomass", 10);
    assert!(!try_cloning(&mut world, pod, body, mind, 1.0));
    // Живой в сканере.
    world.change_mob_state(body, MobState::Alive, None);
    insert_body(&mut world, scanner, body);
    assert_eq!(
        console_state(&mut world, console).unwrap().cloning_status,
        ClonerStatus::ScannerOccupantAlive
    );
    eject_body(&mut world, scanner);
    assert!(contained(&world, scanner, SCANNER_CONTAINER).is_none());
}
