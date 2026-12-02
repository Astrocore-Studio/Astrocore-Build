use astrocore_ecs::GameWorldExt;
use astrocore_net::NetEntity;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{PIPE_CHUNK_SIZE, apply_net_state, net_state};
use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r##"
- type: entity
  id: TestPipe
  components:
  - type: Transform
    anchored: true
  - type: Appearance
  - type: AtmosPipeColor
    color: "#FF0000FF"
  - type: NodeContainer
    nodes:
      pipe: !type:PipeNode
        nodeGroupID: Pipe
        pipeDirection: Lateral
        volume: 200
- type: entity
  id: TestPipeSensor
  components:
  - type: Transform
    anchored: true
  - type: Appearance
  - type: AtmosPipeColor
  - type: GasPipeSensor
  - type: AtmosMonitoringConsoleDevice
    navMapBlip: GasPipeSensor
  - type: Label
    currentLabel: Распределение
  - type: NodeContainer
    nodes:
      monitored: !type:PipeNode
        nodeGroupID: Pipe
        pipeDirection: Lateral
        volume: 200
- type: entity
  id: TestMonitoringConsole
  components:
  - type: AtmosMonitoringConsole
    navMapTileColor: "#1a1a1a"
    navMapWallColor: "#404040"
"##;

struct Scene {
    world: World,
    grid: Entity,
    pipe: Entity,
    sensor: Entity,
    console: Entity,
}

fn scene() -> Scene {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let pipe = spawn_at(&mut world, "TestPipe", grid, 1, 1);
    let sensor = spawn_at(&mut world, "TestPipeSensor", grid, 2, 1);
    world.run_tick();
    let console = spawn_at(&mut world, "TestMonitoringConsole", grid, 6, 6);
    world.run_tick();
    Scene {
        world,
        grid,
        pipe,
        sensor,
        console,
    }
}

fn console(world: &World, console: Entity) -> &AtmosMonitoringConsole {
    world.get::<AtmosMonitoringConsole>(console).unwrap()
}

#[test]
fn the_console_maps_pipes_by_net_layer_and_color() {
    let scene = scene();
    let world = &scene.world;
    let comp = console(world, scene.console);
    // Обе трубы — в чанке (0, 0): клетки (1, 1) и (2, 1), восток и запад (4 | 8).
    let chunk = &comp.atmos_pipe_chunks[&(0, 0)];
    let net = crate::pipes::net_of(world, scene.pipe, "pipe").unwrap() as i32;
    let red = AtmosMonitoringConsoleSubnet {
        net_id: net,
        pipe_layer: 0,
        color: [255, 0, 0, 255],
    };
    let white = AtmosMonitoringConsoleSubnet {
        color: [255, 255, 255, 255],
        ..red
    };
    let index = |x: i32, y: i32| (x * PIPE_CHUNK_SIZE + y) * 4;
    assert_eq!(chunk.atmos_pipe_data[&red], 12u64 << index(1, 1));
    assert_eq!(chunk.atmos_pipe_data[&white], 12u64 << index(2, 1));
    let device = &comp.atmos_devices[&scene.sensor.to_bits()];
    assert_eq!(device.nav_map_blip, "GasPipeSensor");
    assert_eq!(device.net_id, net);
    assert_eq!(device.position, (2.5, 1.5));
    let _ = scene.grid;
}

#[test]
fn recoloring_and_removing_rebuild_the_tile() {
    let mut scene = scene();
    let world = &mut scene.world;
    crate::pipe_color::set_color(
        world,
        scene.sensor,
        astrocore_math::Color::from_bytes([0, 0, 255, 255]),
    );
    let comp = console(world, scene.console);
    assert!(
        comp.atmos_pipe_chunks[&(0, 0)]
            .atmos_pipe_data
            .keys()
            .any(|k| k.color == [0, 0, 255, 255])
    );
    astrocore_ecs::LifecycleWorldExt::delete_entity(world, scene.sensor);
    let comp = console(world, scene.console);
    assert!(!comp.atmos_devices.contains_key(&scene.sensor.to_bits()));
    let data_blue: u64 = comp.atmos_pipe_chunks[&(0, 0)]
        .atmos_pipe_data
        .iter()
        .filter(|(k, _)| k.color == [0, 0, 255, 255])
        .map(|(_, v)| *v)
        .sum();
    assert_eq!(data_blue, 0);
}

#[test]
fn the_window_shows_pipe_sensor_readings_by_label() {
    let mut scene = scene();
    let world = &mut scene.world;
    crate::atmos::ensure_grid_atmosphere(world, scene.grid);
    crate::pipes::with_pipe_air(world, scene.sensor, "monitored", |air| {
        air.moles[crate::atmos::gas::OXYGEN] = 30.0;
        air.moles[crate::atmos::gas::NITROGEN] = 10.0;
        air.set_temperature(293.15);
    });
    let entry = system::create_entry_for_test(world, scene.sensor, scene.grid).unwrap();
    assert_eq!(entry.entity_name, "Распределение");
    assert!(entry.address.is_empty());
    assert!(entry.is_powered);
    assert_eq!(entry.total_mol, 40.0);
    assert_eq!(entry.gas_data["Oxygen"], 0.75);
    assert_eq!(entry.temperature, 293.15);
}

#[test]
fn clients_get_the_full_console_then_changed_chunks() {
    let scene = scene();
    let world = &scene.world;
    let comp = console(world, scene.console);
    let full = net_state(world, comp, astrocore_ecs::GameTick::ZERO);
    let mut client = AtmosMonitoringConsole::default();
    apply_net_state(&mut client, full);
    assert_eq!(client.atmos_pipe_chunks.len(), comp.atmos_pipe_chunks.len());
    assert_eq!(
        client.atmos_devices.keys().copied().collect::<Vec<_>>(),
        vec![u64::from(world.get::<NetEntity>(scene.sensor).unwrap().0)]
    );
    assert_eq!(
        client.nav_map_wall_color.to_bytes(),
        [0x40, 0x40, 0x40, 0xFF]
    );
    let later = net_state(world, comp, astrocore_ecs::GameTick(u32::MAX));
    assert!(later.chunks.is_empty());
    assert_eq!(later.all_chunks.map(|c| c.len()), Some(1));
}
