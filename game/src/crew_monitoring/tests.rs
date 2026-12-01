use super::*;
use crate::suit_sensors::{SuitSensorMode, set_sensor};
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: entity
  id: TestMonitoringServer
  components:
  - type: SingletonDeviceNetServer
  - type: CrewMonitoringServer
  - type: DeviceNetwork
    deviceNetId: Wireless
    receiveFrequency: 1262
    transmitFrequency: 1261
  - type: WirelessNetwork
    range: 500
- type: entity
  id: TestMonitoringConsole
  components:
  - type: CrewMonitoringConsole
  - type: DeviceNetwork
    deviceNetId: Wireless
    receiveFrequency: 1261
  - type: WirelessNetwork
    range: 500
"#;

fn advance(world: &mut bevy_ecs::world::World, seconds: u32) {
    for _ in 0..seconds * 30 {
        astrocore_ecs::GameWorldExt::run_tick(world);
    }
}

#[test]
fn sensors_reach_the_console_through_the_station_server() {
    let mut world = world_with(&format!(
        "{}{PROTOTYPES}",
        crate::suit_sensors::tests::PROTOTYPES
    ));
    let grid = station(&mut world);
    let station_entity = world.spawn(crate::stations::StationData::default()).id();
    crate::stations::add_grid_to_station(&mut world, station_entity, grid, None);
    let server = spawn_at(&mut world, "TestMonitoringServer", grid, 5, 5);
    let console = spawn_at(&mut world, "TestMonitoringConsole", grid, 6, 6);
    let (_, sensor) = crate::suit_sensors::tests::worn_sensor(&mut world, grid);
    set_sensor(&mut world, sensor, SuitSensorMode::SensorVitals, None);
    assert_eq!(
        singleton::active_server_address::<CrewMonitoringServer>(&mut world, station_entity),
        world
            .get::<crate::device_network::DeviceNetwork>(server)
            .map(|d| d.address)
    );
    advance(&mut world, 4);
    let server_status = &world
        .get::<CrewMonitoringServer>(server)
        .unwrap()
        .sensor_status;
    assert_eq!(server_status.len(), 1);
    let console_sensors = &world
        .get::<CrewMonitoringConsole>(console)
        .unwrap()
        .connected_sensors;
    assert_eq!(console_sensors.len(), 1);
}

#[test]
fn an_unpowered_server_is_disconnected_and_forgets() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let server = spawn_at(&mut world, "TestMonitoringServer", grid, 5, 5);
    astrocore_ecs::EventWorldExt::raise(
        &mut world,
        server,
        &mut crate::power::PowerChanged {
            powered: false,
            receiving: 0.0,
        },
    );
    let comp = world.get::<SingletonDeviceNetServer>(server).unwrap();
    assert!(!comp.available && !comp.active);
    assert!(!singleton::is_active_server(&world, server));
}
