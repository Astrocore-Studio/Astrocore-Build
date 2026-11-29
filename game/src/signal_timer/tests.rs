use astrocore_ecs::GameTime;
use astrocore_net::AppearanceValue;

use super::*;
use crate::device_linking::{DeviceLinkSink, toggle_link};
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: sourcePort
  id: Start
  name: signal-port-name-timer-start
- type: sourcePort
  id: Timer
  name: signal-port-name-timer-trigger
- type: sinkPort
  id: Trigger
  name: signal-port-name-trigger
- type: sinkPort
  id: Open
  name: signal-port-name-open
- type: sinkPort
  id: Close
  name: signal-port-name-close
- type: entity
  id: TestBrigTimer
  components:
  - type: Appearance
  - type: SignalTimer
    delay: 10
    doneSound: /Audio/Machines/doneSound.ogg
  - type: DeviceLinkSource
    ports: [ Start, Timer ]
  - type: AccessReader
    access: [ [ Security ] ]
- type: entity
  id: Probe
  components:
  - type: DeviceLinkSink
    ports: [ Open, Close ]
- type: entity
  id: TestOfficer
  components:
  - type: Access
    tags: [ Security ]
- type: entity
  id: TestClown
  components:
  - type: Access
    tags: [ Theatre ]
"#;

#[derive(bevy_ecs::resource::Resource, Default)]
struct Heard(Vec<(Entity, String)>);

fn setup() -> (World, Entity) {
    let mut world = world_with(PROTOTYPES);
    world.init_resource::<Heard>();
    world.subscribe::<DeviceLinkSink, SignalReceived>(|world, entity, event| {
        let port = event.port.clone();
        world.resource_mut::<Heard>().0.push((entity, port));
    });
    let grid = station(&mut world);
    (world, grid)
}

fn heard(world: &World, entity: Entity) -> Vec<String> {
    world
        .resource::<Heard>()
        .0
        .iter()
        .filter(|(e, _)| *e == entity)
        .map(|(_, p)| p.clone())
        .collect()
}

fn advance(world: &mut World, seconds: f64) {
    let rate = f64::from(world.resource::<GameTime>().tick_rate);
    world.resource_mut::<GameTime>().tick.0 += (rate * seconds).round() as u32;
}

fn look(world: &World, timer: Entity, key: &str) -> Option<AppearanceValue> {
    world.appearance(timer, key).cloned()
}

#[test]
fn delay_and_time_spans_are_read_from_data() {
    assert_eq!(
        crate::alert_level::parse_time_span("00:01:30"),
        Some(Duration::from_secs(90))
    );
    let (mut world, grid) = setup();
    let timer = spawn_at(&mut world, "TestBrigTimer", grid, 1, 1);
    let component = world.get::<SignalTimer>(timer).unwrap();
    assert_eq!(component.delay, 10.0);
    assert_eq!(component.max_duration, 3599.0);
    assert!(component.can_edit_label);
    // Вход `Trigger` добавлен при появлении, внешний вид — пустая надпись.
    assert!(
        world
            .get::<DeviceLinkSink>(timer)
            .unwrap()
            .ports
            .contains("Trigger")
    );
    assert_eq!(
        look(&world, timer, SCREEN_TEXT),
        Some(AppearanceValue::Text(String::new()))
    );
}

#[test]
fn timer_starts_signals_and_finishes() {
    let (mut world, grid) = setup();
    let timer = spawn_at(&mut world, "TestBrigTimer", grid, 1, 1);
    let probe = spawn_at(&mut world, "Probe", grid, 2, 1);
    let officer = spawn_at(&mut world, "TestOfficer", grid, 3, 1);
    toggle_link(&mut world, None, timer, probe, "Start", "Open");
    toggle_link(&mut world, None, timer, probe, "Timer", "Close");
    on_message(&mut world, timer, officer, &SignalTimerMessage::Start);
    assert_eq!(heard(&world, probe), ["Open"]);
    assert_eq!(time_left(&world, timer), Some(Duration::from_secs(10)));
    // Цель — момент по часам, надпись на время отсчёта убирается.
    let target = millis(world.resource::<GameTime>().cur_time().as_secs_f64() + 10.0);
    assert_eq!(
        look(&world, timer, SCREEN_TARGET_TIME),
        Some(AppearanceValue::Int(target))
    );
    advance(&mut world, 9.9);
    update(&mut world);
    assert_eq!(heard(&world, probe), ["Open"]);
    advance(&mut world, 0.2);
    update(&mut world);
    assert_eq!(heard(&world, probe), ["Open", "Close"]);
    assert!(world.get::<ActiveSignalTimer>(timer).is_none());
}

#[test]
fn pressing_start_again_finishes_early() {
    let (mut world, grid) = setup();
    let timer = spawn_at(&mut world, "TestBrigTimer", grid, 1, 1);
    let probe = spawn_at(&mut world, "Probe", grid, 2, 1);
    let officer = spawn_at(&mut world, "TestOfficer", grid, 3, 1);
    toggle_link(&mut world, None, timer, probe, "Timer", "Close");
    on_message(&mut world, timer, officer, &SignalTimerMessage::Start);
    advance(&mut world, 3.0);
    on_message(&mut world, timer, officer, &SignalTimerMessage::Start);
    assert_eq!(heard(&world, probe), ["Close"]);
    assert!(world.get::<ActiveSignalTimer>(timer).is_none());
    let now = millis(world.resource::<GameTime>().cur_time().as_secs_f64());
    assert_eq!(
        look(&world, timer, SCREEN_TARGET_TIME),
        Some(AppearanceValue::Int(now))
    );
}

#[test]
fn signal_on_trigger_port_starts_the_timer() {
    let (mut world, grid) = setup();
    let timer = spawn_at(&mut world, "TestBrigTimer", grid, 1, 1);
    world.raise(
        timer,
        &mut SignalReceived {
            port: "Open".into(),
            trigger: None,
        },
    );
    assert!(world.get::<ActiveSignalTimer>(timer).is_none());
    world.raise(
        timer,
        &mut SignalReceived {
            port: "Trigger".into(),
            trigger: None,
        },
    );
    assert!(world.get::<ActiveSignalTimer>(timer).is_some());
}

#[test]
fn label_and_delay_need_access_and_are_limited() {
    let (mut world, grid) = setup();
    let timer = spawn_at(&mut world, "TestBrigTimer", grid, 1, 1);
    let officer = spawn_at(&mut world, "TestOfficer", grid, 3, 1);
    let clown = spawn_at(&mut world, "TestClown", grid, 4, 1);
    on_message(
        &mut world,
        timer,
        clown,
        &SignalTimerMessage::TextChanged("HONK".into()),
    );
    on_message(&mut world, timer, clown, &SignalTimerMessage::Start);
    assert_eq!(world.get::<SignalTimer>(timer).unwrap().label, "");
    assert!(world.get::<ActiveSignalTimer>(timer).is_none());
    // Надпись — не длиннее 16 символов, сразу на экран.
    on_message(
        &mut world,
        timer,
        officer,
        &SignalTimerMessage::TextChanged("КАМЕРА 1 — ДОЛГИЙ СРОК".into()),
    );
    let label = world.get::<SignalTimer>(timer).unwrap().label.clone();
    assert_eq!(label.chars().count(), 16);
    assert_eq!(
        look(&world, timer, SCREEN_TEXT),
        Some(AppearanceValue::Text(label.clone()))
    );
    assert_eq!(
        look(&world, timer, SCREEN_DEFAULT_TEXT),
        Some(AppearanceValue::Text(label))
    );
    // Пауза — не больше 59:59; во внешний вид — сама пауза.
    on_message(
        &mut world,
        timer,
        officer,
        &SignalTimerMessage::DelayChanged(5000.0),
    );
    assert_eq!(world.get::<SignalTimer>(timer).unwrap().delay, 3599.0);
    assert_eq!(
        look(&world, timer, SCREEN_TARGET_TIME),
        Some(AppearanceValue::Int(3_599_000))
    );
}

#[test]
fn time_spans_with_units_are_read_like_robust() {
    use std::time::Duration;
    let parse = crate::alert_level::parse_time_span;
    assert_eq!(parse("8m"), Some(Duration::from_secs(480)));
    assert_eq!(parse("1.5h"), Some(Duration::from_secs(5400)));
    assert_eq!(parse("30s"), Some(Duration::from_secs(30)));
    assert_eq!(parse("2"), Some(Duration::from_secs(2)));
    assert_eq!(parse("1h30m"), None);
}
