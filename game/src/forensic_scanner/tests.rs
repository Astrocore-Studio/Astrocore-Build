use astrocore_ecs::GameWorldExt;

use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: entity
  id: Detective
  components:
  - type: Hands
    startingHands:
      hand_right:
        location: Right
  - type: Fingerprint
  - type: Dna
  - type: DoAfter
- type: entity
  id: Scanner
  components:
  - type: Item
  - type: ForensicScanner
    printCooldown: 5
- type: entity
  id: Pad
  components:
  - type: Item
  - type: ForensicPad
- type: entity
  id: Mug
  components:
  - type: Item
- type: entity
  id: ForensicReportPaper
  components:
  - type: Item
  - type: Paper
- type: entity
  id: InsulatedGloves
  components:
  - type: Item
  - type: Fiber
    fiberMaterial: fibers-insulative
"#;

fn run(world: &mut World, seconds: f32) {
    for _ in 0..(seconds * 30.0).ceil() as u32 {
        world.run_tick();
    }
}

fn scanner_of(world: &World, scanner: Entity) -> ForensicScanner {
    world.get::<ForensicScanner>(scanner).unwrap().clone()
}

#[test]
fn scanning_copies_traces_and_clear_keeps_residues() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let detective = spawn_at(&mut world, "Detective", grid, 1, 1);
    let scanner = spawn_at(&mut world, "Scanner", grid, 1, 1);
    let mug = spawn_at(&mut world, "Mug", grid, 1, 1);
    world.try_pickup_any_hand(detective, scanner, false);
    let mut traces = Forensics::default();
    traces.fingerprints.insert("AB12".into());
    traces.residues.insert("soap".into());
    world.entity_mut(mug).insert(traces);
    start_scan(&mut world, scanner, detective, mug);
    // Снятие не касается вещи: отпечатков сыщика на ней нет.
    run(&mut world, 3.5);
    let state = scanner_of(&world, scanner);
    assert_eq!(state.fingerprints, ["AB12"]);
    assert_eq!(state.residues, ["soap"]);
    assert_eq!(state.last_scanned_name, "Mug");
    clear(&mut world, scanner);
    let state = scanner_of(&world, scanner);
    assert!(state.fingerprints.is_empty() && state.last_scanned_name.is_empty());
    // Как в SS14: следы средств «очистить» не убирает.
    assert_eq!(state.residues, ["soap"]);
}

#[test]
fn printing_waits_for_the_cooldown() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let detective = spawn_at(&mut world, "Detective", grid, 1, 1);
    let scanner = spawn_at(&mut world, "Scanner", grid, 1, 1);
    world
        .get_mut::<ForensicScanner>(scanner)
        .unwrap()
        .last_scanned_name = "Mug".into();
    print(&mut world, scanner, detective);
    let held = world.active_item(detective).unwrap();
    assert_eq!(
        astrocore_loc::EntityNameWorldExt::entity_name(&world, held),
        "forensic-scanner-report-title"
    );
    // Текст отчёта — на листе.
    let paper = world.get::<crate::paper::Paper>(held).unwrap();
    assert!(
        paper
            .content
            .contains("forensic-scanner-interface-fingerprints")
    );
    let ready = scanner_of(&world, scanner).print_ready_at;
    assert!(ready >= 5.0);
    // Второй раз сразу — не печатает.
    let hand = world.active_hand(detective).unwrap();
    world.try_drop(detective, &hand, None, false);
    print(&mut world, scanner, detective);
    assert!(world.active_item(detective).is_none());
}

#[test]
fn pad_takes_own_prints_at_once_and_matches_on_the_scanner() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let detective = spawn_at(&mut world, "Detective", grid, 1, 1);
    let pad = spawn_at(&mut world, "Pad", grid, 1, 1);
    let mut event = AfterInteract {
        user: detective,
        used: pad,
        target: Some(detective),
        click: world.map_coordinates(detective).unwrap(),
        can_reach: true,
        handled: false,
    };
    world.raise(pad, &mut event);
    assert!(event.handled);
    run(&mut world, 0.2);
    let component = world.get::<ForensicPad>(pad).unwrap().clone();
    assert!(component.used);
    assert_eq!(
        Some(component.sample.clone()),
        forensics::fingerprint(&world, detective)
    );
    assert_eq!(
        crate::labels::label_text(&world, pad).as_deref(),
        Some("Detective")
    );
    // Второй раз — «уже использован».
    let mut again = AfterInteract {
        handled: false,
        ..event
    };
    world.raise(pad, &mut again);
    assert!(again.handled);
    // Волокна с перчаток.
    let gloves = spawn_at(&mut world, "InsulatedGloves", grid, 1, 1);
    let pad2 = spawn_at(&mut world, "Pad", grid, 1, 1);
    let mut fibers = AfterInteract {
        used: pad2,
        target: Some(gloves),
        handled: false,
        ..event
    };
    world.raise(pad2, &mut fibers);
    run(&mut world, 0.2);
    assert_eq!(
        world.get::<ForensicPad>(pad2).unwrap().sample,
        "forensic-fibers"
    );
}
