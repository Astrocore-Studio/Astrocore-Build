use astrocore_ecs::{EventWorldExt, GameWorldExt};
use astrocore_ui::BoundUiMessage;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{ActiveSurveillanceCameraMonitor, SurveillanceCameraVisuals};
use super::*;
use crate::device_network::DeviceNetwork;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: deviceFrequency
  id: SurveillanceCamera
  name: device-frequency-prototype-name-surveillance-camera
  frequency: 1926
- type: deviceFrequency
  id: SurveillanceCameraSecurity
  name: device-frequency-prototype-name-surveillance-camera-security
  frequency: 1932
- type: entity
  id: TestCameraRouter
  components:
  - type: DeviceNetwork
    deviceNetId: Wired
    receiveFrequencyId: SurveillanceCamera
    transmitFrequencyId: SurveillanceCamera
  - type: WiredNetwork
  - type: DeviceNetworkRouter
  - type: SurveillanceCameraRouter
    subnetFrequency: SurveillanceCameraSecurity
- type: entity
  id: TestCamera
  components:
  - type: DeviceNetwork
    deviceNetId: Wired
    receiveFrequencyId: SurveillanceCameraSecurity
    transmitFrequencyId: SurveillanceCamera
  - type: WiredNetwork
  - type: SurveillanceCamera
    id: Мостик
  - type: Appearance
  - type: SurveillanceCameraMicrophone
    blacklist:
      components:
      - SurveillanceCamera
      - SurveillanceCameraMonitor
- type: entity
  id: TestTalker
- type: entity
  id: TestCameraMonitor
  components:
  - type: DeviceNetwork
    deviceNetId: Wired
    receiveFrequencyId: SurveillanceCamera
    transmitFrequencyId: SurveillanceCamera
  - type: WiredNetwork
  - type: SurveillanceCameraMonitor
  - type: SurveillanceCameraSpeaker
"#;

struct Scene {
    world: World,
    grid: Entity,
    router: Entity,
    camera: Entity,
    monitor: Entity,
}

fn scene() -> Scene {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let router = spawn_at(&mut world, "TestCameraRouter", grid, 1, 1);
    let camera = spawn_at(&mut world, "TestCamera", grid, 8, 8);
    let monitor = spawn_at(&mut world, "TestCameraMonitor", grid, 2, 2);
    Scene {
        world,
        grid,
        router,
        camera,
        monitor,
    }
}

fn send(world: &mut World, monitor: Entity, message: SurveillanceCameraMonitorMessage) {
    let actor = world.spawn_empty().id();
    world.raise(
        monitor,
        &mut BoundUiMessage {
            entity: monitor,
            key: MONITOR_UI_KEY.to_owned(),
            actor,
            message,
        },
    );
}

fn address(world: &World, entity: Entity) -> i32 {
    world.get::<DeviceNetwork>(entity).unwrap().address
}

fn monitor(world: &World, entity: Entity) -> &SurveillanceCameraMonitor {
    world.get::<SurveillanceCameraMonitor>(entity).unwrap()
}

/// Монитор нашёл подсеть, подключился и показывает камеру.
fn connect(scene: &mut Scene) {
    let world = &mut scene.world;
    send(
        world,
        scene.monitor,
        SurveillanceCameraMonitorMessage::RefreshSubnets,
    );
    assert_eq!(
        monitor(world, scene.monitor)
            .known_subnets
            .get("SurveillanceCameraSecurity"),
        Some(&address(world, scene.router))
    );
    send(
        world,
        scene.monitor,
        SurveillanceCameraMonitorMessage::SubnetRequest("SurveillanceCameraSecurity".into()),
    );
    let camera_address = address(world, scene.camera);
    assert_eq!(
        monitor(world, scene.monitor)
            .known_cameras
            .get(&camera_address),
        Some(&"Мостик".to_owned())
    );
    send(
        world,
        scene.monitor,
        SurveillanceCameraMonitorMessage::Switch {
            address: camera_address,
            camera_subnet: None,
        },
    );
}

#[test]
fn a_monitor_finds_the_subnet_and_shows_a_camera() {
    let mut scene = scene();
    connect(&mut scene);
    let world = &scene.world;
    let comp = monitor(world, scene.monitor);
    assert_eq!(comp.active_camera, Some(scene.camera));
    assert_eq!(comp.active_camera_address, address(world, scene.camera));
    assert!(
        world
            .get::<ActiveSurveillanceCameraMonitor>(scene.monitor)
            .is_some()
    );
    let camera = world.get::<SurveillanceCamera>(scene.camera).unwrap();
    assert!(camera.active_monitors.contains(&scene.monitor));
    assert!(
        world
            .get::<SurveillanceCameraRouter>(scene.router)
            .unwrap()
            .monitor_routes
            .contains(&address(world, scene.monitor))
    );
}

#[test]
fn viewers_see_around_the_camera_until_they_leave() {
    let mut scene = scene();
    connect(&mut scene);
    let world = &mut scene.world;
    let session = world.spawn_empty().id();
    let player = world.spawn(astrocore_net::Actor { session }).id();
    world.raise(
        scene.monitor,
        &mut astrocore_ui::BoundUiOpened {
            entity: scene.monitor,
            key: MONITOR_UI_KEY.to_owned(),
            actor: player,
        },
    );
    let subscribed = |world: &World| {
        world
            .get_resource::<astrocore_net::PvsOverrides>()
            .and_then(|o| o.view_subscriptions.get(&session).cloned())
            .unwrap_or_default()
    };
    assert_eq!(subscribed(world), vec![scene.camera]);
    assert_eq!(
        world
            .get::<astrocore_net::Appearance>(scene.camera)
            .and_then(|a| a.get(super::components::VISUALS_KEY).cloned()),
        Some(format!("{:?}", SurveillanceCameraVisuals::InUse).into())
    );
    world.raise(
        scene.monitor,
        &mut astrocore_ui::BoundUiClosed {
            entity: scene.monitor,
            key: MONITOR_UI_KEY.to_owned(),
            actor: player,
        },
    );
    assert!(subscribed(world).is_empty());
}

#[test]
fn a_camera_without_power_disconnects_its_monitors() {
    let mut scene = scene();
    connect(&mut scene);
    let world = &mut scene.world;
    world.raise(
        scene.camera,
        &mut crate::power::PowerChanged {
            powered: false,
            receiving: 0.0,
        },
    );
    let comp = monitor(world, scene.monitor);
    assert_eq!(comp.active_camera, None);
    assert_eq!(comp.active_camera_address, 0);
    assert!(
        world
            .get::<ActiveSurveillanceCameraMonitor>(scene.monitor)
            .is_none()
    );
    assert!(
        !world
            .get::<SurveillanceCamera>(scene.camera)
            .unwrap()
            .active
    );
}

#[test]
fn heartbeats_keep_the_camera_and_silence_drops_it() {
    let mut scene = scene();
    connect(&mut scene);
    let world = &mut scene.world;
    world
        .get_mut::<SurveillanceCameraMonitor>(scene.monitor)
        .unwrap()
        .last_heartbeat = 200.0;
    world
        .get_mut::<SurveillanceCameraMonitor>(scene.monitor)
        .unwrap()
        .last_heartbeat_sent = monitor::HEARTBEAT_DELAY;
    world.run_tick();
    // Камера ответила на «ты жива?» — отсчёт тишины сброшен.
    assert!(monitor(world, scene.monitor).last_heartbeat < 1.0);
    // Камеру не слышно: роутер забыл подсеть камер.
    crate::device_network::disconnect_device(world, scene.camera, false);
    world
        .get_mut::<SurveillanceCameraMonitor>(scene.monitor)
        .unwrap()
        .last_heartbeat = monitor::MAX_HEARTBEAT_TIME;
    world
        .get_mut::<SurveillanceCameraMonitor>(scene.monitor)
        .unwrap()
        .last_heartbeat_sent = monitor::HEARTBEAT_DELAY;
    world.run_tick();
    assert_eq!(monitor(world, scene.monitor).active_camera, None);
    assert!(
        world
            .get::<ActiveSurveillanceCameraMonitor>(scene.monitor)
            .is_none()
    );
}

#[test]
fn camera_markers_follow_the_camera_and_the_map_wire() {
    let mut scene = scene();
    let world = &mut scene.world;
    let marker = |world: &World| {
        world
            .get::<SurveillanceCameraMap>(scene.grid)
            .and_then(|m| m.cameras.get(&scene.camera).cloned())
    };
    let first = marker(world).expect("метка камеры на гриде");
    assert_eq!(first.position, (8.5, 8.5));
    assert!(first.active && first.visible);
    assert_eq!(first.subnet, "SurveillanceCameraSecurity");
    map::set_camera_visibility(world, scene.camera, false);
    assert!(!map::is_camera_visible(world, scene.camera));
    camera::set_active(world, scene.camera, false);
    let off = marker(world).unwrap();
    assert!(!off.active && !off.visible);
    world.run_tick();
    // Камера без подсети пропадает с карты.
    world
        .get_mut::<DeviceNetwork>(scene.camera)
        .unwrap()
        .receive_frequency_id = None;
    crate::device_network::set_address(world, scene.camera, 77);
    assert!(marker(world).is_none());
}

#[test]
fn a_camera_is_named_and_networked_once() {
    let mut scene = scene();
    let world = &mut scene.world;
    let actor = world.spawn_empty().id();
    let mut name = BoundUiMessage {
        entity: scene.camera,
        key: SETUP_CAMERA_UI_KEY.to_owned(),
        actor,
        message: SurveillanceCameraSetupMessage::SetName("x".repeat(33)),
    };
    world.raise(scene.camera, &mut name);
    assert!(
        !world
            .get::<SurveillanceCamera>(scene.camera)
            .unwrap()
            .name_set
    );
    name.message = SurveillanceCameraSetupMessage::SetName("Склад".into());
    world.raise(scene.camera, &mut name);
    let camera = world.get::<SurveillanceCamera>(scene.camera).unwrap();
    assert!(camera.name_set);
    assert_eq!(camera::camera_name(world, scene.camera), "Склад");
}

#[test]
fn the_monitor_speaker_repeats_what_the_camera_microphone_hears() {
    let mut scene = scene();
    connect(&mut scene);
    let world = &mut scene.world;
    assert!(
        world
            .get::<crate::radio::ActiveListener>(scene.camera)
            .is_some()
    );
    let speaker = spawn_at(world, "TestCameraMonitor", scene.grid, 9, 9);
    world
        .get_mut::<SurveillanceCamera>(scene.camera)
        .unwrap()
        .active_monitors
        .insert(speaker);
    let heard = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = heard.clone();
    world.subscribe::<audio::SurveillanceCameraSpeaker, audio::SurveillanceCameraSpeechSend>(
        move |_, uid, event| log.lock().unwrap().push((uid, event.message.clone())),
    );
    let talker = spawn_at(world, "TestTalker", scene.grid, 8, 9);
    crate::radio::ping_listeners(world, talker, "привет", None);
    let heard = heard.lock().unwrap().clone();
    assert!(heard.contains(&(scene.monitor, "привет".to_owned())));
    assert!(heard.contains(&(speaker, "привет".to_owned())));
}
