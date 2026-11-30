use astrocore_ecs::{EventWorldExt, GameWorldExt, LifecycleWorldExt, MetaData};
use astrocore_map::TransformWorldExt;
use astrocore_math::Vec2;
use astrocore_net::{AppearanceValue, AppearanceWorldExt};

use super::*;
use crate::testing::{spawn_at, station, world_with};
use crate::xeno_artifact::{
    XenoArtifactUnlocking, create_node, set_node_unlocked, trigger_xeno_artifact,
};

const PROTOTYPES: &str = r#"
- type: stack
  id: ArtifactFragment
  name: stack-artifact-fragment
  spawn: ArtifactFragment1
  maxCount: 30
- type: entity
  id: ArtifactFragment1
  components:
  - type: Item
  - type: Stack
    stackType: ArtifactFragment
    count: 1
- type: entity
  id: Effect
  components:
  - type: XenoArtifactNode
- type: entity
  id: NoTrigger
- type: entity
  id: Artifact
  components:
  - type: Appearance
  - type: XenoArtifact
    isGenerationRequired: false
  - type: RandomArtifactSprite
- type: entity
  id: Server
  components:
  - type: ResearchServer
- type: entity
  id: Console
  components:
  - type: AnalysisConsole
  - type: ResearchClient
- type: entity
  id: Analyzer
  components:
  - type: ArtifactAnalyzer
- type: entity
  id: Crusher
  components:
  - type: Appearance
  - type: EntityStorage
  - type: ArtifactCrusher
    crushingWhitelist:
      components:
      - XenoArtifact
- type: entity
  id: Scanner
  components:
  - type: Item
  - type: UseDelay
  - type: NodeScanner
- type: entity
  id: Person
  components:
  - type: Hands
- type: entity
  id: Box
  components:
  - type: SuppressArtifactContainer
"#;

fn seconds(world: &mut World, seconds: f64) {
    for _ in 0..(seconds * 30.0).round() as usize {
        world.run_tick();
    }
}

fn link(world: &mut World, console: Entity, analyzer: Entity) {
    let event = || NewLink {
        user: None,
        source: console,
        source_port: "ArtifactAnalyzerSender".into(),
        sink: analyzer,
        sink_port: "ArtifactAnalyzerReceiver".into(),
    };
    world.raise(console, &mut event());
    world.raise(analyzer, &mut event());
}

#[test]
fn console_extracts_research_from_artifact_on_analyzer() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let server = spawn_at(&mut world, "Server", grid, 1, 1);
    let console = spawn_at(&mut world, "Console", grid, 2, 2);
    crate::research::register_client(&mut world, console, server);
    let analyzer = spawn_at(&mut world, "Analyzer", grid, 3, 2);
    let artifact = spawn_at(&mut world, "Artifact", grid, 3, 2);
    // Цепочка а → б, обе открыты: «а» не активна и чего-то стоит (активный узел с полной
    // прочностью по SS14 стоит ноль).
    let a = create_node(&mut world, artifact, "Effect", "NoTrigger", 0).unwrap();
    let b = create_node(&mut world, artifact, "Effect", "NoTrigger", 1).unwrap();
    let (ia, ib) = (
        crate::xeno_artifact::index_of(&world, artifact, a).unwrap(),
        crate::xeno_artifact::index_of(&world, artifact, b).unwrap(),
    );
    crate::xeno_artifact::add_edge(&mut world, artifact, ia, ib, true);
    set_node_unlocked(&mut world, artifact, a);
    set_node_unlocked(&mut world, artifact, b);
    crate::xeno_artifact::rebuild_meta_data(&mut world, artifact);

    assert!(!console_state(&world, console).has_analyzer);
    link(&mut world, console, analyzer);
    // Связь только одна.
    let mut attempt = LinkAttempt {
        user: None,
        source: console,
        source_port: "ArtifactAnalyzerSender".into(),
        sink: analyzer,
        sink_port: "ArtifactAnalyzerReceiver".into(),
        cancelled: false,
    };
    world.raise(console, &mut attempt);
    assert!(attempt.cancelled);
    let state = console_state(&world, console);
    assert!(state.has_analyzer);
    assert!(state.nodes.is_empty());

    world.raise(
        analyzer,
        &mut ItemPlaced {
            other_entity: artifact,
        },
    );
    let state = console_state(&world, console);
    assert_eq!(state.nodes.len(), 2);
    let expected: i32 = state.nodes.iter().map(|n| n.research_value).sum();
    assert!(expected > 0);
    let first = state.nodes.iter().find(|n| n.index == ia as u32).unwrap();
    assert!(!first.active && first.successors == [ib as u32]);

    extract(&mut world, console);
    let points = world
        .get::<crate::research::ResearchServer>(server)
        .unwrap()
        .points;
    assert_eq!(points, expected);
    // Повтор ничего не даёт: ценность потрачена.
    extract(&mut world, console);
    assert_eq!(
        world
            .get::<crate::research::ResearchServer>(server)
            .unwrap()
            .points,
        points
    );

    world.raise(
        analyzer,
        &mut ItemRemoved {
            other_entity: artifact,
        },
    );
    assert!(artifact_of_console(&world, console).is_none());
}

#[test]
fn crusher_turns_artifact_into_fragments() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let crusher = spawn_at(&mut world, "Crusher", grid, 2, 2);
    let artifact = spawn_at(&mut world, "Artifact", grid, 2, 2);
    world
        .insert_into_container(artifact, crusher, ENTITY_STORAGE_CONTAINER)
        .unwrap();
    start_crushing(&mut world, crusher);
    assert_eq!(
        world.appearance(crusher, CRUSHER_VISUALS),
        Some(&AppearanceValue::Bool(true))
    );
    seconds(&mut world, 5.0);
    assert!(world.get::<ArtifactCrusher>(crusher).unwrap().crushing);
    seconds(&mut world, 6.0);
    assert!(!world.get::<ArtifactCrusher>(crusher).unwrap().crushing);
    world.flush_deletions();
    assert!(world.get_entity(artifact).is_err());
    let output = world.container(crusher, "output_container").unwrap();
    let fragments: i32 = output
        .entities()
        .iter()
        .filter(|e| {
            world
                .get::<MetaData>(**e)
                .and_then(|m| m.prototype.as_deref())
                == Some("ArtifactFragment1")
        })
        .map(|e| crate::stack::StackWorldExt::stack_count(&world, *e))
        .sum();
    assert!((2..5).contains(&fragments), "{fragments}");
}

#[test]
fn scanner_reports_state_and_detaches_far_away() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let artifact = spawn_at(&mut world, "Artifact", grid, 4, 4);
    let node = create_node(&mut world, artifact, "Effect", "NoTrigger", 0).unwrap();
    let user = spawn_at(&mut world, "Person", grid, 4, 5);
    let scanner = spawn_at(&mut world, "Scanner", grid, 4, 5);
    attach_scanner(&mut world, scanner, artifact, user);
    let state = scanner_state(&world, scanner);
    assert!(state.connected);
    assert_eq!(state.state, ArtifactState::Ready);
    trigger_xeno_artifact(&mut world, artifact, Some(node), false);
    assert!(world.get::<XenoArtifactUnlocking>(artifact).is_some());
    let state = scanner_state(&world, scanner);
    assert_eq!(state.state, ArtifactState::Unlocking);
    assert_eq!(
        state.triggered,
        [crate::xeno_artifact::node_id(&world, node)]
    );
    // Унесли — отцепился.
    let far = world.map_coordinates(artifact).unwrap().position + Vec2::new(8.0, 0.0);
    world.set_world_position(scanner, far).unwrap();
    seconds(&mut world, 1.5);
    assert!(world.get::<NodeScannerConnected>(scanner).is_none());
    assert!(!scanner_state(&world, scanner).connected);
}

#[test]
fn suppressing_container_and_random_sprite() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let artifact = spawn_at(&mut world, "Artifact", grid, 4, 4);
    let index = match world.appearance(artifact, SPRITE_INDEX) {
        Some(AppearanceValue::Int(i)) => *i,
        other => panic!("{other:?}"),
    };
    assert!((1..=14).contains(&index));
    let held = world
        .get::<crate::item::Item>(artifact)
        .map(|i| i.held_prefix.clone());
    assert!(held.is_none() || held == Some(Some(format!("ano{index:02}"))));

    let boxed = spawn_at(&mut world, "Box", grid, 4, 4);
    world.ensure_container(boxed, "box", astrocore_map::ContainerKind::List);
    world.insert_into_container(artifact, boxed, "box").unwrap();
    assert!(world.get::<XenoArtifact>(artifact).unwrap().suppressed);
    world.remove_from_container(artifact, None).unwrap();
    assert!(!world.get::<XenoArtifact>(artifact).unwrap().suppressed);

    let at = world.coordinates(artifact).unwrap();
    world.raise(
        artifact,
        &mut XenoArtifactActivated {
            artifact,
            user: None,
            target: None,
            coordinates: at,
        },
    );
    assert_eq!(
        world.appearance(artifact, IS_ACTIVATED),
        Some(&AppearanceValue::Bool(true))
    );
    // Гаснет по целым секундам, как в SS14.
    seconds(&mut world, 0.6);
    assert_eq!(
        world.appearance(artifact, IS_ACTIVATED),
        Some(&AppearanceValue::Bool(true))
    );
    seconds(&mut world, 0.6);
    assert_eq!(
        world.appearance(artifact, IS_ACTIVATED),
        Some(&AppearanceValue::Bool(false))
    );
}
