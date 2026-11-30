use astrocore_ecs::{EventWorldExt, GameWorldExt, LifecycleWorldExt};
use astrocore_map::TileDefinitions;

use super::*;
use crate::testing::{spawn_at, station, world_with};
use crate::xeno_artifact::{XenoArtifactUnlocking, create_node, index_of};

const PROTOTYPES: &str = r#"
- type: entity
  id: Effect
  components:
  - type: XenoArtifactNode
- type: entity
  id: Artifact
  components:
  - type: XenoArtifact
    isGenerationRequired: false
- type: entity
  id: TriggerHeat
  components:
  - type: XATDamageThresholdReached
    typesNeeded:
      Heat: 20
- type: entity
  id: TriggerExamine
  components:
  - type: XATExamine
  - type: XATExaminableText
    examineText: some-hint
- type: entity
  id: TriggerLaser
  components:
  - type: XATInteractAttack
    interactionCount:
      min: 2
      max: 2
    whitelist:
      components:
      - Item
- type: entity
  id: TriggerInteraction
  components:
  - type: XATInteraction
- type: entity
  id: TriggerWater
  components:
  - type: XATReactive
    reagents:
    - Water
- type: entity
  id: TriggerTimer
  components:
  - type: XATTimer
    possibleDelayInSeconds:
      min: 2
      max: 2
- type: entity
  id: TriggerConsume
  components:
  - type: XATInteractWith
    destroyAfter: true
    interactionCount:
      min: 2
      max: 2
- type: entity
  id: TriggerWrenching
  components:
  - type: XATToolUse
    requiredTool: Anchoring
- type: entity
  id: TriggerDeath
  components:
  - type: XATDeath
- type: entity
  id: TriggerHot
  components:
  - type: XATTemperature
    targetTemperature: 373
- type: entity
  id: TriggerPressureLow
  components:
  - type: XATPressure
    minPressureThreshold: 50
- type: entity
  id: TriggerNoOxygen
  components:
  - type: XATGas
    targetGas: Oxygen
    moles: 10
    shouldBePresent: false
- type: entity
  id: Stone
  components:
  - type: Item
- type: entity
  id: Viewer
  components:
  - type: Examiner
    skipChecks: true
"#;

/// Артефакт с одним узлом-триггером.
fn artifact_with(trigger: &str) -> (World, Entity, Entity, Entity) {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let artifact = spawn_at(&mut world, "Artifact", grid, 2, 2);
    let node = create_node(&mut world, artifact, "Effect", trigger, 0).unwrap();
    (world, grid, artifact, node)
}

fn triggered(world: &World, artifact: Entity, node: Entity) -> bool {
    let index = index_of(world, artifact, node).unwrap();
    world
        .get::<XenoArtifactUnlocking>(artifact)
        .is_some_and(|u| u.triggered_node_indexes.contains(&index))
}

fn seconds(world: &mut World, seconds: f64) {
    for _ in 0..(seconds * 30.0).round() as usize {
        world.run_tick();
    }
}

fn heat(amount: i32, origin: Option<Entity>) -> DamageDealt {
    DamageDealt {
        damage: DamageSpecifier::new([("Heat", FixedPoint2::new(amount))]),
        origin,
        interrupts_do_afters: false,
    }
}

#[test]
fn damage_accumulates_to_threshold_ignoring_own_damage() {
    let (mut world, _, artifact, node) = artifact_with("TriggerHeat");
    world.raise(artifact, &mut heat(15, Some(artifact)));
    world.raise(artifact, &mut heat(10, None));
    assert!(!triggered(&world, artifact, node));
    world.raise(artifact, &mut heat(10, None));
    assert!(triggered(&world, artifact, node));
    assert!(
        world
            .get::<XatDamageThresholdReached>(node)
            .unwrap()
            .accumulated_damage
            .is_empty()
    );
}

#[test]
fn examine_triggers_and_adds_hints() {
    let (mut world, grid, artifact, node) = artifact_with("TriggerExamine");
    let viewer = spawn_at(&mut world, "Viewer", grid, 2, 3);
    let lines = crate::examine::examine_text(&mut world, viewer, artifact);
    assert!(triggered(&world, artifact, node));
    assert!(lines.iter().any(|l| l.contains("some-hint")), "{lines:?}");
    assert!(
        lines
            .iter()
            .any(|l| l.contains("artifact-examine-trigger-desc")),
        "{lines:?}"
    );
}

#[test]
fn attacks_count_down_and_respect_whitelist() {
    let (mut world, grid, artifact, node) = artifact_with("TriggerLaser");
    let user = spawn_at(&mut world, "Viewer", grid, 2, 3);
    let stone = spawn_at(&mut world, "Stone", grid, 2, 3);
    let attack = |used| Attacked {
        used,
        user,
        bonus_damage: DamageSpecifier::default(),
    };
    // Пустая рука не в белом списке — не считается.
    world.raise(artifact, &mut attack(user));
    assert_eq!(world.get::<XatInteractAttack>(node).unwrap().count, Some(2));
    world.raise(artifact, &mut attack(stone));
    assert!(!triggered(&world, artifact, node));
    world.raise(artifact, &mut attack(stone));
    assert!(triggered(&world, artifact, node));
    // Счёт восстановлен.
    assert_eq!(world.get::<XatInteractAttack>(node).unwrap().count, Some(2));
}

#[test]
fn hand_interaction_is_handled_through_relay() {
    let (mut world, grid, artifact, node) = artifact_with("TriggerInteraction");
    let user = spawn_at(&mut world, "Viewer", grid, 2, 3);
    let mut event = InteractHand {
        user,
        target: artifact,
        handled: false,
    };
    world.raise(artifact, &mut event);
    assert!(event.handled);
    assert!(triggered(&world, artifact, node));
}

#[test]
fn reagent_must_be_listed_and_enough() {
    let (mut world, _, artifact, node) = artifact_with("TriggerWater");
    let reaction = |world: &mut World, reagent: &str, amount: i32, method| {
        world.raise(
            artifact,
            &mut ReactionEntity {
                method,
                reagent: reagent.into(),
                quantity: FixedPoint2::new(amount),
            },
        );
    };
    reaction(&mut world, "Water", 2, ReactionMethod::Touch);
    reaction(&mut world, "Ethanol", 10, ReactionMethod::Touch);
    reaction(&mut world, "Water", 10, ReactionMethod::Ingestion);
    assert!(!triggered(&world, artifact, node));
    reaction(&mut world, "Water", 10, ReactionMethod::Touch);
    assert!(triggered(&world, artifact, node));
}

#[test]
fn timer_fires_on_schedule() {
    let (mut world, _, artifact, node) = artifact_with("TriggerTimer");
    let first = world.get::<XatTimer>(node).unwrap().next_activation;
    assert!((first - now(&world) - 2.0).abs() < 1e-6);
    seconds(&mut world, 1.0);
    assert!(!triggered(&world, artifact, node));
    seconds(&mut world, 1.5);
    assert!(triggered(&world, artifact, node));
    assert!(world.get::<XatTimer>(node).unwrap().next_activation > first);
}

#[test]
fn offerings_are_consumed_until_count_reached() {
    let (mut world, grid, artifact, node) = artifact_with("TriggerConsume");
    let user = spawn_at(&mut world, "Viewer", grid, 2, 3);
    let offer = |world: &mut World| {
        let stone = spawn_at(world, "Stone", grid, 2, 3);
        let mut done = DoAfterDone {
            event: XatInteractWithDoAfter { node },
            user,
            target: Some(artifact),
            used: Some(stone),
            cancelled: false,
            handled: false,
            repeat: false,
            delay: 1.0,
        };
        world.raise(artifact, &mut done);
        world.flush_deletions();
        (stone, done.handled)
    };
    let (stone, handled) = offer(&mut world);
    assert!(!handled);
    assert!(world.get_entity(stone).is_err());
    assert_eq!(world.get::<XatInteractWith>(node).unwrap().count, Some(1));
    assert!(!triggered(&world, artifact, node));
    let (_, handled) = offer(&mut world);
    assert!(handled);
    assert!(triggered(&world, artifact, node));
    assert_eq!(world.get::<XatInteractWith>(node).unwrap().count, Some(2));
}

#[test]
fn tool_use_completion_triggers_its_node() {
    let (mut world, grid, artifact, node) = artifact_with("TriggerWrenching");
    let user = spawn_at(&mut world, "Viewer", grid, 2, 3);
    let done = |node| DoAfterDone {
        event: XatToolUseDoAfter { node },
        user,
        target: Some(artifact),
        used: None,
        cancelled: false,
        handled: false,
        repeat: false,
        delay: 3.0,
    };
    // Итог для другого узла не считается.
    let mut other = done(user);
    world.raise(artifact, &mut other);
    assert!(!other.handled);
    let mut mine = done(node);
    world.raise(artifact, &mut mine);
    assert!(mine.handled);
    assert!(triggered(&world, artifact, node));
}

#[test]
fn death_nearby_triggers() {
    let (mut world, grid, artifact, node) = artifact_with("TriggerDeath");
    let victim = spawn_at(&mut world, "Viewer", grid, 5, 5);
    let mut event = MobStateChanged {
        target: victim,
        old_state: MobState::Critical,
        new_state: MobState::Dead,
        origin: None,
    };
    world.raise_broadcast(&mut event);
    assert!(triggered(&world, artifact, node));
}

/// Станция с воздухом и артефакт с узлом (узел — после воздуха: пустота его включила бы).
fn aired(trigger: &str) -> (World, Entity, Entity, Entity) {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let artifact = spawn_at(&mut world, "Artifact", grid, 2, 2);
    world
        .resource_mut::<TileDefinitions>()
        .register("Plating", None, 1);
    crate::atmos::ensure_grid_atmosphere(&mut world, grid);
    for _ in 0..6 {
        world.run_tick();
    }
    for x in 0..6 {
        for y in 0..6 {
            crate::atmos::with_tile_mixture(&mut world, grid, TileCoord::new(x, y, 0), |air| {
                air.copy_from(&GasMixture::standard_air(crate::atmos::gas::CELL_VOLUME))
            });
        }
    }
    let node = create_node(&mut world, artifact, "Effect", trigger, 0).unwrap();
    (world, grid, artifact, node)
}

fn set_air(world: &mut World, grid: Entity, f: impl Fn(&mut GasMixture)) {
    for x in 0..6 {
        for y in 0..6 {
            crate::atmos::with_tile_mixture(world, grid, TileCoord::new(x, y, 0), |air| f(air));
        }
    }
}

#[test]
fn hot_air_triggers_temperature_node() {
    let (mut world, grid, artifact, node) = aired("TriggerHot");
    world.run_tick();
    assert!(!triggered(&world, artifact, node));
    set_air(&mut world, grid, |air| air.set_temperature(500.0));
    world.run_tick();
    assert!(triggered(&world, artifact, node));
}

#[test]
fn vacuum_triggers_pressure_and_gas_nodes() {
    let (mut world, grid, artifact, low) = aired("TriggerPressureLow");
    let no_oxygen = create_node(&mut world, artifact, "Effect", "TriggerNoOxygen", 0).unwrap();
    world.run_tick();
    assert!(!triggered(&world, artifact, low));
    assert!(!triggered(&world, artifact, no_oxygen));
    set_air(&mut world, grid, |air| air.clear());
    world.run_tick();
    assert!(triggered(&world, artifact, low));
    assert!(triggered(&world, artifact, no_oxygen));
}
