use astrocore_ecs::{EventWorldExt, GameWorldExt};
use astrocore_net::{AppearanceValue, AppearanceWorldExt, NetEntity};
use astrocore_ui::BoundUiMessage;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::SCREEN_VISUALS;
use super::*;
use crate::atmos_alarms::{AtmosAlarmType, AtmosMonitorData, force_alert};
use crate::device_network::update_device_list;
use crate::nav_map::NavMap;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: entity
  id: TestAlertsAirAlarm
  parent: TestAirAlarm
  components:
  - type: AtmosAlertsDevice
    group: AirAlarm
- type: entity
  id: TestAlertsFireAlarm
  parent: TestFireAlarm
  components:
  - type: AtmosAlertsDevice
    group: FireAlarm
- type: entity
  id: TestAlertsConsole
  components:
  - type: AtmosAlertsComputer
  - type: Appearance
"#;

struct Scene {
    world: World,
    grid: Entity,
    air: Entity,
    fire: Entity,
    console: Entity,
}

fn scene() -> Scene {
    let mut world = world_with(&format!(
        "{}{PROTOTYPES}",
        crate::atmos_alarms::tests::PROTOTYPES
    ));
    let grid = station(&mut world);
    let station_entity = world.spawn(crate::stations::StationData::default()).id();
    crate::stations::add_grid_to_station(&mut world, station_entity, grid, None);
    let air = spawn_at(&mut world, "TestAlertsAirAlarm", grid, 5, 5);
    let sensor = spawn_at(&mut world, "TestSensor", grid, 6, 6);
    update_device_list(&mut world, air, &[sensor], false);
    let fire = spawn_at(&mut world, "TestAlertsFireAlarm", grid, 8, 8);
    let console = spawn_at(&mut world, "TestAlertsConsole", grid, 2, 2);
    world.run_tick();
    Scene {
        world,
        grid,
        air,
        fire,
        console,
    }
}

fn advance(world: &mut World, seconds: u32) {
    let rate = u32::from(world.resource::<astrocore_ecs::GameTime>().tick_rate);
    for _ in 0..rate * seconds {
        world.run_tick();
    }
}

fn screen(world: &World, console: Entity) -> Option<AppearanceValue> {
    world.appearance(console, SCREEN_VISUALS).cloned()
}

fn silence(world: &mut World, console: Entity, device: NetEntity) {
    let actor = world.spawn_empty().id();
    world.raise(
        console,
        &mut BoundUiMessage {
            entity: console,
            key: ATMOS_ALERTS_UI_KEY.to_owned(),
            actor,
            message: AtmosAlertsComputerMessage::DeviceSilenced {
                device,
                silence: true,
            },
        },
    );
}

#[test]
fn the_console_knows_its_grid_alarms_and_shows_the_worst_unsilenced() {
    let mut scene = scene();
    let world = &mut scene.world;
    let devices = &world
        .get::<AtmosAlertsComputer>(scene.console)
        .unwrap()
        .atmos_devices;
    assert_eq!(devices.len(), 2);
    assert_eq!(
        devices[&scene.air.to_bits()].group,
        AtmosAlertsComputerGroup::AirAlarm
    );
    force_alert(world, scene.fire, AtmosAlarmType::Danger);
    advance(world, 2);
    assert_eq!(
        screen(world, scene.console),
        Some(AppearanceValue::Int(AtmosAlarmType::Danger as i64))
    );
    for alarm in [scene.air, scene.fire] {
        let net = *world.get::<NetEntity>(alarm).unwrap();
        silence(world, scene.console, net);
    }
    advance(world, 2);
    assert_eq!(
        screen(world, scene.console),
        Some(AppearanceValue::Int(AtmosAlarmType::Invalid as i64))
    );
    // Пожарная тревога в списке «опасна», взломанная — «норма».
    let fire = system::alarm_state_data(world, scene.grid, AtmosAlertsComputerGroup::FireAlarm);
    assert_eq!(fire.len(), 1);
    assert_eq!(fire[0].alarm_state, AtmosAlarmType::Danger);
    assert_eq!(fire[0].position, (8.5, 8.5));
    force_alert(world, scene.fire, AtmosAlarmType::Emagged);
    let fire = system::alarm_state_data(world, scene.grid, AtmosAlertsComputerGroup::FireAlarm);
    assert_eq!(fire[0].alarm_state, AtmosAlarmType::Normal);
}

#[test]
fn sensors_of_air_alarms_seed_map_regions() {
    let mut scene = scene();
    let world = &mut scene.world;
    advance(world, 2);
    let nav = world.get::<NavMap>(scene.grid).unwrap();
    let region = &nav.regions.properties[&scene.air.to_bits()];
    assert_eq!(region.ui_key, ATMOS_ALERTS_UI_KEY);
    assert_eq!(region.seeds, [(6, 6)].into_iter().collect());
    assert!(!nav.regions.properties.contains_key(&scene.fire.to_bits()));
    // Удалённая тревога пропадает с консоли и с карты.
    astrocore_ecs::LifecycleWorldExt::delete_entity(world, scene.air);
    assert!(
        !world
            .get::<AtmosAlertsComputer>(scene.console)
            .unwrap()
            .atmos_devices
            .contains_key(&scene.air.to_bits())
    );
    assert!(
        world
            .get::<NavMap>(scene.grid)
            .unwrap()
            .regions
            .properties
            .is_empty()
    );
}

#[test]
fn averages_of_air_alarm_sensors() {
    let sensor = |pressure: f32, temperature: f32, oxygen: f32, total: f32| AtmosMonitorData {
        pressure,
        temperature,
        total_moles: total,
        alarm_state: AtmosAlarmType::Normal,
        gases: [("Oxygen".to_owned(), oxygen)].into_iter().collect(),
        pressure_threshold: Default::default(),
        temperature_threshold: Default::default(),
        gas_thresholds: Default::default(),
    };
    let mut alarm = crate::atmos_alarms::AirAlarm::default();
    assert_eq!(system::pressure_average(&alarm), 0.0);
    alarm
        .sensor_data
        .insert(1, sensor(100.0, 290.0, 20.0, 100.0));
    alarm.sensor_data.insert(2, sensor(80.0, 300.0, 10.0, 50.0));
    assert_eq!(system::pressure_average(&alarm), 90.0);
    assert_eq!(system::temperature_average(&alarm), 295.0);
    assert_eq!(
        system::gas_molar_concentration_average(&alarm, "Oxygen"),
        (15.0, 0.2)
    );
}
