use astrocore_ecs::{GameWorldExt, LifecycleWorldExt};
use astrocore_net::{AppearanceValue, AppearanceWorldExt};

use super::*;
use crate::anomaly::{AnomalyPulsing, end_anomaly};
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: weightedRandom
  id: AnomalyBehaviorList
  weights:
    Balanced: 1
- type: anomalyBehavior
  id: Balanced
  description: anomaly-behavior-balanced
- type: material
  id: Plasma
- type: entity
  id: Anomaly
  components:
  - type: Appearance
  - type: Anomaly
- type: entity
  id: Server
  components:
  - type: ResearchServer
- type: entity
  id: Vessel
  components:
  - type: Appearance
  - type: ResearchClient
  - type: AnomalyVessel
    pointMultiplier: 2
- type: entity
  id: Scanner
  components:
  - type: Item
  - type: AnomalyScanner
- type: entity
  id: Generator
  components:
  - type: Appearance
  - type: MaterialStorage
  - type: AnomalyGenerator
    generationLength: 1
    spawnerPrototype: Spawner
- type: entity
  id: Spawner
  components:
  - type: Item
- type: entity
  id: Core
  components:
  - type: Appearance
  - type: AnomalyCore
    timeToDecay: 1
- type: entity
  id: Synchronizer
  components:
  - type: AnomalySynchronizer
- type: entity
  id: Scientist
  components:
  - type: Hands
"#;

fn seconds(world: &mut World, seconds: f64) {
    for _ in 0..(seconds * 30.0).round() as usize {
        world.run_tick();
    }
}

#[test]
fn vessel_takes_scanned_anomaly_and_earns_points() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let server = spawn_at(&mut world, "Server", grid, 1, 1);
    let vessel = spawn_at(&mut world, "Vessel", grid, 2, 2);
    let anomaly = spawn_at(&mut world, "Anomaly", grid, 5, 5);
    let user = spawn_at(&mut world, "Scientist", grid, 2, 3);
    let scanner = spawn_at(&mut world, "Scanner", grid, 2, 3);
    world
        .get_mut::<AnomalyScanner>(scanner)
        .unwrap()
        .scanned_anomaly = Some(anomaly);
    let click = world.map_coordinates(vessel).unwrap();
    let mut event = InteractUsing {
        user,
        used: scanner,
        target: vessel,
        click,
        handled: false,
    };
    world.raise(vessel, &mut event);
    assert_eq!(
        world.get::<AnomalyVessel>(vessel).unwrap().anomaly,
        Some(anomaly)
    );
    assert_eq!(
        world.get::<Anomaly>(anomaly).unwrap().connected_vessel,
        Some(vessel)
    );
    assert_eq!(
        world.appearance(vessel, VESSEL_HAS_ANOMALY),
        Some(&AppearanceValue::Bool(true))
    );
    let value = anomaly_point_value(&world, world.get::<Anomaly>(anomaly).unwrap());
    assert_eq!(
        crate::research::points_per_second(&mut world, server),
        value * 2
    );
    // Аномалия завершилась — сосуд пуст.
    end_anomaly(&mut world, anomaly, true, false, false);
    assert_eq!(world.get::<AnomalyVessel>(vessel).unwrap().anomaly, None);
    assert_eq!(
        world.appearance(vessel, VESSEL_HAS_ANOMALY),
        Some(&AppearanceValue::Bool(false))
    );
}

#[test]
fn generator_spends_plasma_and_spawns_anomaly() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let generator = spawn_at(&mut world, "Generator", grid, 1, 1);
    crate::materials::try_set_material_amount(&mut world, generator, "Plasma", 3000);
    try_generator_create_anomaly(&mut world, generator);
    assert_eq!(
        crate::materials::material_amount(&mut world, generator, "Plasma", false),
        1500
    );
    assert!(world.get::<GeneratingAnomalyGenerator>(generator).is_some());
    assert_eq!(
        world.appearance(generator, GENERATING_VISUALS),
        Some(&AppearanceValue::Bool(true))
    );
    // Перезарядка — второй раз нельзя.
    try_generator_create_anomaly(&mut world, generator);
    assert_eq!(
        crate::materials::material_amount(&mut world, generator, "Plasma", false),
        1500
    );
    seconds(&mut world, 1.5);
    assert!(world.get::<GeneratingAnomalyGenerator>(generator).is_none());
    world.flush_deletions();
    let spawned = world
        .query::<&astrocore_ecs::MetaData>()
        .iter(&world)
        .filter(|m| m.prototype.as_deref() == Some("Spawner"))
        .count();
    assert_eq!(spawned, 1);
}

#[test]
fn cores_decay_and_lose_price() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let core = spawn_at(&mut world, "Core", grid, 1, 1);
    let component = world.get::<AnomalyCore>(core).unwrap().clone();
    let start = component.decay_moment - component.time_to_decay;
    assert_eq!(core_price(&component, start), 10_000.0);
    assert_eq!(core_price(&component, component.decay_moment), 200.0);
    seconds(&mut world, 1.5);
    assert!(world.get::<AnomalyCore>(core).unwrap().is_decayed);
    assert_eq!(
        world.appearance(core, CORE_DECAYING_VISUALS),
        Some(&AppearanceValue::Bool(false))
    );
}

#[test]
fn synchronizer_attaches_pulses_and_detaches_at_distance() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let sync = spawn_at(&mut world, "Synchronizer", grid, 5, 5);
    // Нет аномалии рядом.
    assert!(!try_attach_nearby_anomaly(&mut world, sync, None));
    let anomaly = spawn_at(&mut world, "Anomaly", grid, 5, 5);
    assert!(try_attach_nearby_anomaly(&mut world, sync, None));
    assert_eq!(
        world
            .get::<AnomalySynchronizer>(sync)
            .unwrap()
            .connected_anomaly,
        Some(anomaly)
    );
    assert!(world.get::<AnomalyPulsing>(anomaly).is_some());
    // Унесли — отцепился.
    let far = world.map_coordinates(sync).unwrap().position + Vec2::new(3.0, 0.0);
    world.set_world_position(anomaly, far).unwrap();
    seconds(&mut world, 1.5);
    assert_eq!(
        world
            .get::<AnomalySynchronizer>(sync)
            .unwrap()
            .connected_anomaly,
        None
    );
}
