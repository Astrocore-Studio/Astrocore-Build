use astrocore_ecs::{EventWorldExt, GameWorldExt};
use astrocore_net::NetEntity;
use astrocore_ui::BoundUiMessage;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{CABLE_CHUNK_SIZE, ROGUE_POWER_CONSUMER, cable_flag};
use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: entity
  id: TestCableHV
  components:
  - type: Transform
    anchored: true
  - type: Cable
    cableType: HighVoltage
  - type: NodeContainer
    nodes:
      power: !type:CableNode
        nodeGroupID: HVPower
- type: entity
  id: TestGenerator
  components:
  - type: Transform
    anchored: true
  - type: NodeContainer
    nodes:
      output: !type:CableDeviceNode
        nodeGroupID: HVPower
  - type: PowerSupplier
    supplyRate: 3000
  - type: PowerMonitoringDevice
    group: Generator
    loadNode: output
    collectionName: generators
- type: entity
  id: TestLoad
  components:
  - type: Transform
    anchored: true
  - type: NodeContainer
    nodes:
      input: !type:CableDeviceNode
        nodeGroupID: HVPower
  - type: PowerConsumer
    drawRate: 2000
    voltage: High
- type: entity
  id: TestPowerConsole
  components:
  - type: PowerMonitoringConsole
  - type: PowerMonitoringCableNetworks
"#;

struct Scene {
    world: World,
    generators: [Entity; 2],
    load: Entity,
    console: Entity,
}

fn scene() -> Scene {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    for x in 1..6 {
        spawn_at(&mut world, "TestCableHV", grid, x, 1);
    }
    let generators = [
        spawn_at(&mut world, "TestGenerator", grid, 1, 1),
        spawn_at(&mut world, "TestGenerator", grid, 2, 1),
    ];
    let load = spawn_at(&mut world, "TestLoad", grid, 5, 1);
    for _ in 0..5 {
        world.run_tick();
    }
    let console = spawn_at(&mut world, "TestPowerConsole", grid, 8, 8);
    world.run_tick();
    Scene {
        world,
        generators,
        load,
        console,
    }
}

#[test]
fn identical_generators_on_one_net_form_a_collection() {
    let scene = scene();
    let world = &scene.world;
    let [a, b] = scene.generators;
    let master = world
        .get::<PowerMonitoringDevice>(a)
        .unwrap()
        .collection_master;
    assert!(master == Some(a) || master == Some(b));
    let master = master.unwrap();
    let child = if master == a { b } else { a };
    assert!(
        world
            .get::<PowerMonitoringDevice>(master)
            .unwrap()
            .child_devices
            .contains(&child)
    );
    let meta = &world
        .get::<PowerMonitoringConsole>(scene.console)
        .unwrap()
        .device_meta_data;
    assert_eq!(
        meta[&child.to_bits()].collection_master,
        Some(master.to_bits())
    );
    assert_eq!(meta.len(), 2);
}

#[test]
fn cables_fill_chunks_by_type_and_anchoring() {
    let mut scene = scene();
    let world = &mut scene.world;
    let networks = world
        .get::<PowerMonitoringCableNetworks>(scene.console)
        .unwrap();
    let chunk = networks.all_chunks[&(0, 0)];
    let expected: i32 = (1..CABLE_CHUNK_SIZE).map(|x| cable_flag((x, 1))).sum();
    assert_eq!(chunk.power_cable_data[0], expected);
    assert_eq!(
        networks.all_chunks[&(1, 0)].power_cable_data[0],
        cable_flag((0, 1))
    );
    assert_eq!(chunk.power_cable_data[1], 0);
}

#[test]
fn the_window_totals_sources_and_loads_and_focuses_a_generator() {
    let mut scene = scene();
    let world = &mut scene.world;
    let master = world
        .get::<PowerMonitoringDevice>(scene.generators[0])
        .unwrap()
        .collection_master
        .unwrap();
    let actor = world.spawn_empty().id();
    let net = *world.get::<NetEntity>(master).unwrap();
    world.raise(
        scene.console,
        &mut BoundUiMessage {
            entity: scene.console,
            key: POWER_MONITORING_UI_KEY.to_owned(),
            actor,
            message: PowerMonitoringConsoleMessage {
                focus_device: Some(net),
                focus_group: PowerMonitoringConsoleGroup::Generator,
            },
        },
    );
    assert_eq!(
        world
            .get::<PowerMonitoringConsole>(scene.console)
            .unwrap()
            .focus,
        Some(master)
    );
    system::ui_state_for_test(world, scene.console);
    let networks = world
        .get::<PowerMonitoringCableNetworks>(scene.console)
        .unwrap();
    assert!(!networks.focus_chunks.is_empty());
    // Потребитель больше 100 кВт — флаг нарушителя.
    world
        .get_mut::<crate::power::PowerConsumer>(scene.load)
        .unwrap()
        .received_power = 200_000.0;
    system::ui_state_for_test(world, scene.console);
    assert_eq!(
        world
            .get::<PowerMonitoringConsole>(scene.console)
            .unwrap()
            .flags
            & ROGUE_POWER_CONSUMER,
        ROGUE_POWER_CONSUMER
    );
}
