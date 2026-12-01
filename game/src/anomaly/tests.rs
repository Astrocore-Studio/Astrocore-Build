use astrocore_ecs::{GameWorldExt, LifecycleWorldExt, MetaData};
use astrocore_map::TransformWorldExt;
use astrocore_net::{AppearanceValue, AppearanceWorldExt};

use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: weightedRandom
  id: AnomalyBehaviorList
  weights:
    Balanced: 1
- type: anomalyBehavior
  id: Balanced
  description: anomaly-behavior-balanced
- type: anomalyBehavior
  id: Rapid
  description: anomaly-behavior-rapid
  pulseFrequencyModifier: 0.5
  earnPointModifier: 2
  components:
  - type: Item
- type: entity
  id: Anomaly
  components:
  - type: Appearance
  - type: Anomaly
    corePrototype: Core
    coreInertPrototype: InertCore
    minPulseLength: 60
    maxPulseLength: 120
    supercriticalDuration: 1
    offset: 0, 0.15
- type: entity
  id: Core
  components:
  - type: Item
- type: entity
  id: InertCore
  components:
  - type: Item
- type: entity
  id: Particle
  components:
  - type: AnomalousParticle
    particleType: Delta
- type: entity
  id: Scanner
  components:
  - type: Item
  - type: Appearance
  - type: AnomalyScanner
    scanDoAfterDuration: 1
- type: entity
  id: Scientist
  components:
  - type: DoAfter
  - type: Hands
"#;

fn setup() -> (World, Entity, Entity) {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let anomaly = spawn_at(&mut world, "Anomaly", grid, 5, 5);
    (world, grid, anomaly)
}

fn get(world: &World, anomaly: Entity) -> Anomaly {
    world.get::<Anomaly>(anomaly).unwrap().clone()
}

fn set(world: &mut World, anomaly: Entity, stability: f32, severity: f32) {
    let mut a = world.get_mut::<Anomaly>(anomaly).unwrap();
    a.stability = stability;
    a.severity = severity;
}

fn seconds(world: &mut World, seconds: f64) {
    for _ in 0..(seconds * 30.0).round() as usize {
        world.run_tick();
    }
}

fn count(world: &mut World, prototype: &str) -> usize {
    world.flush_deletions();
    world
        .query::<&MetaData>()
        .iter(world)
        .filter(|m| m.prototype.as_deref() == Some(prototype))
        .count()
}

#[test]
fn map_init_randomizes_anomaly() {
    let (world, _, anomaly) = setup();
    let a = get(&world, anomaly);
    assert!((0.4..=0.6).contains(&a.stability), "{}", a.stability);
    assert!((0.1..=0.5).contains(&a.severity), "{}", a.severity);
    let mut particles = vec![
        a.severity_particle_type,
        a.destabilizing_particle_type,
        a.weakening_particle_type,
        a.transformation_particle_type,
    ];
    particles.sort_by_key(|p| *p as u8);
    particles.dedup();
    assert_eq!(particles.len(), 4);
    assert!((0.1..=1.0).contains(&a.continuity));
    assert_eq!(a.current_behavior.as_deref(), Some("Balanced"));
    assert_eq!(a.floating_offset, (0.0, 0.15));
    // Первый импульс — втрое дольше обычного.
    assert!(a.next_pulse_time >= 180.0 * 0.99, "{}", a.next_pulse_time);
}

#[test]
fn pulse_grows_severity_above_threshold() {
    let (mut world, _, anomaly) = setup();
    set(&mut world, anomaly, 0.7, 0.5);
    do_anomaly_pulse(&mut world, anomaly);
    let a = get(&world, anomaly);
    // Рост: (1 + 0,2 × 10) × 0,07 = 0,21.
    assert!((a.severity - 0.71).abs() < 1e-4, "{}", a.severity);
    assert!(world.get::<AnomalyPulsing>(anomaly).is_some());
    assert_eq!(
        world.appearance(anomaly, IS_PULSING_VISUALS),
        Some(&AppearanceValue::Bool(true))
    );
    seconds(&mut world, 5.5);
    assert!(world.get::<AnomalyPulsing>(anomaly).is_none());
    assert_eq!(
        world.appearance(anomaly, IS_PULSING_VISUALS),
        Some(&AppearanceValue::Bool(false))
    );
    // Длина цикла: при полной устойчивости — наибольшая, поведение ускоряет.
    let mut a = get(&world, anomaly);
    a.stability = 1.0;
    assert_eq!(pulse_length(&world, &a), 120.0);
    a.stability = 0.3;
    assert_eq!(pulse_length(&world, &a), 60.0);
    a.current_behavior = Some("Rapid".into());
    assert_eq!(pulse_length(&world, &a), 30.0);
}

#[test]
fn full_severity_goes_supercritical_and_leaves_core() {
    let (mut world, _, anomaly) = setup();
    change_anomaly_severity(&mut world, anomaly, 1.0);
    assert!(world.get::<AnomalySupercritical>(anomaly).is_some());
    assert_eq!(get(&world, anomaly).severity, 1.0);
    seconds(&mut world, 1.5);
    assert!(world.get_entity(anomaly).is_err());
    assert_eq!(count(&mut world, "Core"), 1);
    assert_eq!(count(&mut world, "InertCore"), 0);
}

#[test]
fn low_stability_decays_into_inert_core() {
    let (mut world, _, anomaly) = setup();
    set(&mut world, anomaly, 0.0, 0.3);
    world.get_mut::<Anomaly>(anomaly).unwrap().health = 0.001;
    seconds(&mut world, 0.5);
    assert!(world.get_entity(anomaly).is_err());
    assert_eq!(count(&mut world, "InertCore"), 1);
}

#[test]
fn particles_change_anomaly_by_type() {
    let (mut world, grid, anomaly) = setup();
    let particle = spawn_at(&mut world, "Particle", grid, 5, 5);
    {
        let mut a = world.get_mut::<Anomaly>(anomaly).unwrap();
        a.destabilizing_particle_type = AnomalousParticleType::Delta;
        a.severity_particle_type = AnomalousParticleType::Epsilon;
        a.weakening_particle_type = AnomalousParticleType::Zeta;
        a.transformation_particle_type = AnomalousParticleType::Sigma;
    }
    set(&mut world, anomaly, 0.5, 0.3);
    let hit = |world: &mut World, fixture: &str| {
        let mut event = StartCollide {
            our_entity: anomaly,
            other_entity: particle,
            our_fixture: "fix1".into(),
            other_fixture: fixture.into(),
            world_points: Vec::new(),
            world_normal: astrocore_math::Vec2::ZERO,
        };
        world.raise(anomaly, &mut event);
    };
    // Чужая фикстура — не считается.
    hit(&mut world, "fix1");
    assert_eq!(get(&world, anomaly).stability, 0.5);
    hit(&mut world, "projectile");
    let a = get(&world, anomaly);
    assert!((0.532..=0.548).contains(&a.stability), "{}", a.stability);
    assert_eq!(a.severity, 0.3);
}

#[test]
fn points_and_behaviors() {
    let (mut world, _, anomaly) = setup();
    set(&mut world, anomaly, 0.5, 0.5);
    let a = get(&world, anomaly);
    // (70 − 10) × 0,5 × 1 + 10.
    assert_eq!(anomaly_point_value(&world, &a), 40);
    set_behavior(&mut world, anomaly, "Rapid");
    assert!(world.get::<crate::item::Item>(anomaly).is_some());
    assert_eq!(anomaly_point_value(&world, &get(&world, anomaly)), 70);
    // Компоненты прежнего поведения снимаются.
    set_behavior(&mut world, anomaly, "Balanced");
    assert!(world.get::<crate::item::Item>(anomaly).is_none());
}

#[test]
fn scanner_scans_and_hides_secrets() {
    let (mut world, grid, anomaly) = setup();
    let user = spawn_at(&mut world, "Scientist", grid, 4, 5);
    let scanner = spawn_at(&mut world, "Scanner", grid, 4, 5);
    let component = world.get::<AnomalyScanner>(scanner).unwrap().clone();
    assert_eq!(scanner_message(&world, &component).len(), 1);
    let click = world.map_coordinates(anomaly).unwrap();
    let mut event = AfterInteract {
        user,
        used: scanner,
        target: Some(anomaly),
        click,
        can_reach: true,
        handled: false,
    };
    world.raise(scanner, &mut event);
    seconds(&mut world, 1.5);
    let component = world.get::<AnomalyScanner>(scanner).unwrap().clone();
    assert_eq!(component.scanned_anomaly, Some(anomaly));
    assert_eq!(
        world.appearance(scanner, SCANNER_HAS_ANOMALY),
        Some(&AppearanceValue::Bool(true))
    );
    let lines = scanner_message(&world, &component);
    assert_eq!(lines[0], "anomaly-scanner-severity-percentage");
    // Тайная сила — скрыта.
    world
        .entity_mut(anomaly)
        .insert(SecretDataAnomaly::default());
    randomize_secret(&mut world, anomaly, 9);
    assert_eq!(
        world
            .get::<SecretDataAnomaly>(anomaly)
            .unwrap()
            .secret
            .len(),
        9
    );
    let lines = scanner_message(&world, &component);
    assert_eq!(lines[0], "anomaly-scanner-severity-percentage-unknown");
    // Конец аномалии сбрасывает вид сканера.
    end_anomaly(&mut world, anomaly, false, false, false);
    assert_eq!(
        world.appearance(scanner, SCANNER_HAS_ANOMALY),
        Some(&AppearanceValue::Bool(false))
    );
}
