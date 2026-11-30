use astrocore_ecs::{GameWorldExt, LifecycleWorldExt, MetaData};
use astrocore_map::{MapGrid, TileCoord, TileDefinitions};

use super::*;
use crate::anomaly::do_anomaly_pulse;
use crate::puddle::tests::PROTOTYPES as PUDDLES;
use crate::testing::{spawn_at, station, world_with};

const EXTRA: &str = r#"
- type: weightedRandom
  id: AnomalyBehaviorList
  weights:
    Balanced: 1
- type: anomalyBehavior
  id: Balanced
  description: anomaly-behavior-balanced
- type: tile
  id: Plating
- type: tile
  id: FloorFlesh
  baseTurf: Plating
- type: entity
  id: Blob
  components:
  - type: Item
- type: entity
  id: AnomalySolution
  components:
  - type: Solution
    id: anomaly
    solution:
      maxVol: 500
      reagents:
      - ReagentId: Water
        Quantity: 200
- type: entity
  id: Anomaly
  components:
  - type: Appearance
  - type: Anomaly
  - type: SolutionManager
    solutions: [ AnomalySolution ]
  - type: EntitySpawnAnomaly
    entries:
    - settings:
        spawnOnPulse: true
        minAmount: 2
        maxAmount: 2
        maxRange: 4
      spawns: [ Blob ]
  - type: TileSpawnAnomaly
    entries:
    - settings:
        spawnOnPulse: true
        minAmount: 3
        maxAmount: 3
        maxRange: 4
      floor: FloorFlesh
  - type: PuddleCreateAnomaly
    solution: anomaly
  - type: InjectionAnomaly
    solution: anomaly
  - type: PyroclasticAnomaly
  - type: TempAffectingAnomaly
    tempChangePerSecond: 100
  - type: GasProducerAnomaly
    releasedGas: 3
    releaseOnMaxSeverity: true
    spawnRadius: 2
    tileCount: 3
- type: entity
  id: Target
  components:
  - type: InjectableSolution
    solution: blood
  - type: SolutionManager
    solutions: [ TargetSolution ]
  - type: Flammable
    damage:
      types:
        Heat: 1
- type: entity
  id: GravityAnomaly
  components:
  - type: Appearance
  - type: Anomaly
  - type: GravityAnomaly
    spaceRange: 1
- type: entity
  id: BluespaceAnomaly
  components:
  - type: Appearance
  - type: Anomaly
  - type: BluespaceAnomaly
    superCriticalTeleportRadius: 5
- type: entity
  id: Rock
  components:
  - type: Item
  - type: Physics
    bodyType: Dynamic
  - type: Fixtures
    fixtures:
      fix1:
        shape: !type:PhysShapeCircle
          radius: 0.2
        density: 10
        mask: [ ItemMask ]
- type: entity
  id: Mob
  components:
  - type: MobState
- type: entity
  id: ReagentAnomaly
  components:
  - type: Appearance
  - type: Anomaly
  - type: SolutionManager
    solutions: [ EmptyAnomalySolution ]
  - type: ReagentProducerAnomaly
    solution: anomaly
    dangerousChemicals: [ Blood ]
- type: entity
  id: EmptyAnomalySolution
  components:
  - type: Solution
    id: anomaly
    solution:
      maxVol: 500
- type: entity
  id: TechAnomaly
  components:
  - type: Appearance
  - type: Anomaly
  - type: DeviceLinkSource
    ports: [ Pulse, Timer ]
  - type: TechAnomaly
- type: entity
  id: Lamp
  components:
  - type: DeviceLinkSink
    ports: [ On, Off ]
- type: entity
  id: TargetSolution
  components:
  - type: Solution
    id: blood
    solution:
      maxVol: 100
"#;

fn count(world: &mut World, prototype: &str) -> usize {
    world.flush_deletions();
    world
        .query::<&MetaData>()
        .iter(world)
        .filter(|m| m.prototype.as_deref() == Some(prototype))
        .count()
}

fn setup() -> (World, Entity, Entity) {
    let mut world = world_with(&format!("{PUDDLES}{EXTRA}"));
    for tile in ["Plating", "FloorFlesh"] {
        world
            .resource_mut::<TileDefinitions>()
            .register(tile, None, 1);
    }
    let grid = station(&mut world);
    crate::atmos::ensure_grid_atmosphere(&mut world, grid);
    for _ in 0..6 {
        world.run_tick();
    }
    for x in 0..16 {
        for y in 0..16 {
            crate::atmos::with_tile_mixture(&mut world, grid, TileCoord::new(x, y, 0), |air| {
                air.copy_from(&crate::atmos::gas::GasMixture::standard_air(
                    crate::atmos::gas::CELL_VOLUME,
                ))
            });
        }
    }
    let anomaly = spawn_at(&mut world, "Anomaly", grid, 8, 8);
    (world, grid, anomaly)
}

fn set(world: &mut World, anomaly: Entity, stability: f32, severity: f32) {
    let mut a = world.get_mut::<Anomaly>(anomaly).unwrap();
    a.stability = stability;
    a.severity = severity;
}

#[test]
fn pulse_spawns_entities_tiles_puddles_and_fire() {
    let (mut world, grid, anomaly) = setup();
    let target = spawn_at(&mut world, "Target", grid, 9, 8);
    set(&mut world, anomaly, 0.45, 0.5);
    do_anomaly_pulse(&mut world, anomaly);
    assert_eq!(count(&mut world, "Blob"), 2);
    // Плитки плоти.
    let flesh = world
        .resource::<TileDefinitions>()
        .tile("FloorFlesh")
        .unwrap()
        .type_id;
    let map_grid = world.get::<MapGrid>(grid).unwrap();
    let fleshy = (0..16)
        .flat_map(|x| (0..16).map(move |y| TileCoord::new(x, y, 0)))
        .filter(|c| map_grid.tile(*c).type_id == flesh)
        .count();
    assert_eq!(fleshy, 3);
    // Лужа из своего раствора и впрыск соседу.
    assert!(count(&mut world, "Puddle") > 0);
    let blood = containers::try_get_solution(&mut world, target, "blood").unwrap();
    assert!(containers::solution(&world, blood).unwrap().volume > FixedPoint2::ZERO);
    assert!(count(&mut world, "PuddleSparkle") > 0);
    // Горючее рядом загорелось.
    assert!(
        world
            .get::<crate::flammable::Flammable>(target)
            .unwrap()
            .on_fire
    );
}

#[test]
fn air_heats_and_supercritical_releases_gas() {
    let (mut world, grid, anomaly) = setup();
    set(&mut world, anomaly, 0.45, 0.5);
    let cell = TileCoord::new(8, 8, 0);
    let before = crate::atmos::tile_mixture(&world, grid, cell)
        .unwrap()
        .temperature();
    world.run_tick();
    let after = crate::atmos::tile_mixture(&world, grid, cell)
        .unwrap()
        .temperature();
    assert!(after > before, "{before} → {after}");
    let plasma = |world: &World| crate::atmos::tile_mixture(world, grid, cell).unwrap().moles[3];
    let was = plasma(&world);
    let mut event = AnomalySupercriticalEvent {
        anomaly,
        power_modifier: 1.0,
    };
    world.raise(anomaly, &mut event);
    assert!(plasma(&world) >= was + 150.0);
}

#[test]
fn gravity_throws_and_tears_floor() {
    let (mut world, grid, _) = setup();
    let anomaly = spawn_at(&mut world, "GravityAnomaly", grid, 3, 3);
    let rock = spawn_at(&mut world, "Rock", grid, 4, 3);
    let mut pulse = AnomalyPulse {
        anomaly,
        stability: 0.5,
        severity: 1.0,
        power_modifier: 1.0,
    };
    world.raise(anomaly, &mut pulse);
    assert!(world.get::<crate::throwing::ThrownItem>(rock).is_some());
    let mut event = AnomalySupercriticalEvent {
        anomaly,
        power_modifier: 1.0,
    };
    world.raise(anomaly, &mut event);
    let map_grid = world.get::<MapGrid>(grid).unwrap();
    assert!(map_grid.tile(TileCoord::new(3, 3, 0)).is_empty());
    assert!(!map_grid.tile(TileCoord::new(8, 8, 0)).is_empty());
}

#[test]
fn bluespace_teleports_mobs() {
    let (mut world, grid, _) = setup();
    let anomaly = spawn_at(&mut world, "BluespaceAnomaly", grid, 8, 8);
    let mob = spawn_at(&mut world, "Mob", grid, 9, 8);
    let before = world.map_coordinates(mob).unwrap().position;
    let mut event = AnomalySupercriticalEvent {
        anomaly,
        power_modifier: 1.0,
    };
    world.raise(anomaly, &mut event);
    let after = world.map_coordinates(mob).unwrap().position;
    assert_ne!(before, after);
    let center = world.map_coordinates(anomaly).unwrap().position;
    assert!((after - center).x.abs() <= 5.0 && (after - center).y.abs() <= 5.0);
}

#[test]
fn reagent_producer_fills_solution_with_chosen_reagent() {
    let (mut world, grid, _) = setup();
    let anomaly = spawn_at(&mut world, "ReagentAnomaly", grid, 4, 4);
    // Список опасных не пуст — при малой силе выбирается он.
    let component = world
        .get::<ReagentProducerAnomaly>(anomaly)
        .unwrap()
        .clone();
    assert!(["Blood", FALLBACK_REAGENT].contains(&component.producing_reagent.as_str()));
    set(&mut world, anomaly, 1.0, 0.5);
    world.run_tick();
    let solution = containers::try_get_solution(&mut world, anomaly, "anomaly").unwrap();
    assert!(containers::solution(&world, solution).unwrap().volume > FixedPoint2::ZERO);
}

#[test]
fn tech_anomaly_links_nearby_devices() {
    let (mut world, grid, _) = setup();
    let anomaly = spawn_at(&mut world, "TechAnomaly", grid, 4, 4);
    let lamp = spawn_at(&mut world, "Lamp", grid, 5, 4);
    set(&mut world, anomaly, 0.5, 1.0);
    let mut event = AnomalyStabilityChanged {
        anomaly,
        stability: 0.5,
        severity: 1.0,
    };
    world.raise(anomaly, &mut event);
    let source = world
        .get::<crate::device_linking::DeviceLinkSource>(anomaly)
        .unwrap();
    assert!(source.outputs.values().any(|sinks| sinks.contains(&lamp)));
}
