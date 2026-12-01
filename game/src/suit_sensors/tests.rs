use astrocore_ecs::EventWorldExt;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::*;
use crate::damage::{DamageSpecifier, DamageableWorldExt};
use crate::fixed_point::FixedPoint2;
use crate::testing::{spawn_at, station, world_with};

pub(crate) const PROTOTYPES: &str = r#"
- type: entity
  id: SensorMob
  components:
  - type: Damageable
  - type: Injurable
  - type: MobState
  - type: MobThresholds
    thresholds:
      0: Alive
      100: Critical
      200: Dead
- type: entity
  id: TestJumpsuit
  components:
  - type: SuitSensor
    randomMode: false
  - type: DeviceNetwork
    deviceNetId: Wireless
    transmitFrequency: 1262
  - type: WirelessNetwork
    range: 500
"#;

pub(crate) fn worn_sensor(world: &mut World, grid: Entity) -> (Entity, Entity) {
    let mob = spawn_at(world, "SensorMob", grid, 2, 2);
    let sensor = spawn_at(world, "TestJumpsuit", grid, 2, 2);
    world.get_mut::<SuitSensor>(sensor).unwrap().user = Some(mob);
    astrocore_ecs::GameWorldExt::run_tick(world);
    (mob, sensor)
}

#[test]
fn the_state_reports_what_the_mode_allows() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let (mob, sensor) = worn_sensor(&mut world, grid);
    // Выключен — ничего.
    assert!(sensor_state(&world, sensor).is_none());
    set_sensor(&mut world, sensor, SuitSensorMode::SensorBinary, None);
    let status = sensor_state(&world, sensor).unwrap();
    assert!(status.is_alive);
    assert_eq!(status.total_damage, None);
    assert_eq!(status.name, "suit-sensor-component-unknown-name");
    world.change_damage(
        mob,
        &DamageSpecifier::new([("Blunt", FixedPoint2::new(50))]),
        true,
        false,
        None,
    );
    set_sensor(&mut world, sensor, SuitSensorMode::SensorVitals, None);
    let status = sensor_state(&world, sensor).unwrap();
    assert_eq!(status.total_damage, Some(50));
    assert_eq!(status.total_damage_threshold, Some(100));
    assert_eq!(status.damage_percentage(), Some(0.5));
    assert!(status.coordinates.is_none());
    set_sensor(&mut world, sensor, SuitSensorMode::SensorCords, None);
    let status = sensor_state(&world, sensor).unwrap();
    assert_eq!(status.coordinates.unwrap().1, (2.5, 2.5));
}

#[test]
fn an_emp_turns_the_sensor_off_and_locks_it_until_it_ends() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let (_, sensor) = worn_sensor(&mut world, grid);
    set_sensor(&mut world, sensor, SuitSensorMode::SensorVitals, None);
    let mut pulse = crate::emp::EmpPulse {
        energy_consumption: 0.0,
        affected: false,
        disabled: false,
        duration: std::time::Duration::from_secs(5),
        user: None,
    };
    world.raise(sensor, &mut pulse);
    assert!(pulse.affected && pulse.disabled);
    let comp = world.get::<SuitSensor>(sensor).unwrap();
    assert_eq!(comp.mode, SuitSensorMode::SensorOff);
    assert!(comp.controls_locked);
    world.raise(sensor, &mut crate::emp::EmpDisabledRemoved);
    let comp = world.get::<SuitSensor>(sensor).unwrap();
    assert_eq!(comp.mode, SuitSensorMode::SensorVitals);
    assert!(!comp.controls_locked);
}

#[test]
fn changing_your_own_sensor_is_instant() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let (mob, sensor) = worn_sensor(&mut world, grid);
    assert!(try_set_sensor(
        &mut world,
        sensor,
        SuitSensorMode::SensorCords,
        mob
    ));
    assert_eq!(
        world.get::<SuitSensor>(sensor).unwrap().mode,
        SuitSensorMode::SensorCords
    );
}
