use astrocore_console::ConfigWorldExt;
use astrocore_ecs::GameTime;
use astrocore_net::AppearanceValue;

use super::*;
use crate::game_ticker::{self, GameRunLevel};
use crate::stations;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: alertLevel
  id: Green
  name: alert-level-green
  announcement: alert-level-green-announcement
  color: Green
  shuttleTime: 600
- type: alertLevel
  id: Red
  name: alert-level-red
  sound: /Audio/Misc/redalert.ogg
  color: Red
  shuttleTime: "00:02:00"
- type: alertLevel
  abstract: true
  id: BaseDelta
  name: alert-level-delta
  selectable: false
  disableSelection: true
  color: DarkRed
- type: alertLevel
  parent: BaseDelta
  id: Delta
- type: entity
  id: TestFireAlarm
  components:
  - type: Appearance
  - type: AlertLevelDisplay
    alertVisuals:
      Green: fire_0
      Red: fire_2
- type: entity
  id: TestPerson
  components:
  - type: Appearance
"#;

struct Scene {
    world: World,
    grid: Entity,
    station: Entity,
}

fn scene() -> Scene {
    let mut world = world_with(PROTOTYPES);
    world.resource_mut::<game_ticker::GameTicker>().run_level = GameRunLevel::InRound;
    let grid = station(&mut world);
    let station = world.spawn(stations::StationData::default()).id();
    stations::add_grid_to_station(&mut world, station, grid, None);
    world.entity_mut(station).insert(AlertLevel {
        available_alert_levels: vec!["Green".into(), "Red".into(), "Delta".into()],
        default_alert_level: "Green".into(),
        current_alert_level: "Green".into(),
        is_level_locked: false,
        delayed_until: None,
    });
    Scene {
        world,
        grid,
        station,
    }
}

fn advance(world: &mut World, seconds: u32) {
    let rate = u32::from(world.resource::<GameTime>().tick_rate);
    world.resource_mut::<GameTime>().tick.0 += rate * seconds;
}

#[test]
fn prototypes_are_read_with_inheritance_and_defaults() {
    let Scene { world, .. } = scene();
    let green = alert_level_prototype(&world, "Green").unwrap();
    assert!(green.selectable && !green.disable_selection);
    assert_eq!(green.shuttle_time, Duration::from_secs(600));
    assert_eq!(green.color, Color::parse("Green").unwrap());
    // Без своего цвета аварийного света — `#FF4020`.
    assert_eq!(
        green.emergency_light_color,
        Color::from_hex("#FF4020").unwrap()
    );
    let red = alert_level_prototype(&world, "Red").unwrap();
    assert_eq!(red.shuttle_time, Duration::from_secs(120));
    assert!(red.sound.is_some());
    let delta = alert_level_prototype(&world, "Delta").unwrap();
    assert!(!delta.selectable && delta.disable_selection);
    assert_eq!(delta.name, "alert-level-delta");
    // Без времени шаттла — 5 минут.
    assert_eq!(delta.shuttle_time, Duration::from_secs(300));
    assert!(alert_level_prototype(&world, "Nope").is_none());
}

#[test]
fn level_change_waits_for_the_delay_and_skips_unselectable_levels() {
    let Scene {
        mut world, station, ..
    } = scene();
    assert_eq!(selectable_alert_levels(&world, station), ["Green", "Red"]);
    let changed = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = changed.clone();
    world.subscribe_broadcast::<AlertLevelChanged>(move |_, event| {
        seen.lock().unwrap().push(event.alert_level.clone());
    });
    // Невыбираемый уровень без `force` — нет.
    set_level(&mut world, station, "Delta", true, true, false, None);
    assert_eq!(current_level(&world, station).as_deref(), Some("Green"));
    set_level(&mut world, station, "Red", true, true, false, None);
    assert_eq!(current_level(&world, station).as_deref(), Some("Red"));
    assert!(!can_change_alert_level(&world, station));
    assert_eq!(alert_level_delay(&world, station), Duration::from_secs(30));
    // В паузу — нельзя.
    set_level(&mut world, station, "Green", true, true, false, None);
    assert_eq!(current_level(&world, station).as_deref(), Some("Red"));
    let finished = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
    let count = finished.clone();
    world.subscribe_broadcast::<AlertLevelDelayFinished>(move |_, _| {
        count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    });
    advance(&mut world, 29);
    update(&mut world);
    assert!(!can_change_alert_level(&world, station));
    advance(&mut world, 1);
    update(&mut world);
    assert!(can_change_alert_level(&world, station));
    assert_eq!(finished.load(std::sync::atomic::Ordering::SeqCst), 1);
    // Пауза — из настройки.
    world.set_cvar(&ALERT_LEVEL_CHANGE_DELAY, 5).unwrap();
    set_level(&mut world, station, "Green", true, true, false, None);
    assert_eq!(alert_level_delay(&world, station), Duration::from_secs(5));
    assert_eq!(*changed.lock().unwrap(), ["Red", "Green"]);
    // Тот же уровень — ничего.
    set_level(&mut world, station, "Green", true, true, true, None);
    assert_eq!(changed.lock().unwrap().len(), 2);
}

#[test]
fn forced_levels_ignore_the_delay_and_can_lock_selection() {
    let Scene {
        mut world, station, ..
    } = scene();
    set_level(&mut world, station, "Red", false, false, false, None);
    // Принудительно — и в паузу, и невыбираемый; блокировка — по `disableSelection`.
    set_level(&mut world, station, "Delta", false, false, true, None);
    assert_eq!(current_level(&world, station).as_deref(), Some("Delta"));
    assert!(world.get::<AlertLevel>(station).unwrap().is_level_locked);
    advance(&mut world, 31);
    update(&mut world);
    assert!(!can_change_alert_level(&world, station));
    // Явная блокировка поверх прототипа.
    set_level(&mut world, station, "Green", false, false, true, Some(true));
    assert!(world.get::<AlertLevel>(station).unwrap().is_level_locked);
    set_level(&mut world, station, "Red", false, false, true, Some(false));
    assert!(can_change_alert_level(&world, station));
}

#[test]
fn displays_show_the_level_and_power() {
    let Scene {
        mut world,
        grid,
        station,
    } = scene();
    let alarm = spawn_at(&mut world, "TestFireAlarm", grid, 1, 1);
    let level = |world: &World| world.appearance(alarm, DISPLAY_CURRENT_LEVEL).cloned();
    // При появлении — уровень своей станции.
    assert_eq!(level(&world), Some(AppearanceValue::Text("Green".into())));
    set_level(&mut world, station, "Red", false, false, false, None);
    assert_eq!(level(&world), Some(AppearanceValue::Text("Red".into())));
    world.raise(
        alarm,
        &mut PowerChanged {
            powered: false,
            receiving: 0.0,
        },
    );
    assert_eq!(
        world.appearance(alarm, DISPLAY_POWERED),
        Some(&AppearanceValue::Bool(false))
    );
}

#[test]
fn station_name_of_the_level_is_the_default_one() {
    let Scene {
        mut world, station, ..
    } = scene();
    set_level(&mut world, station, "Red", false, false, true, None);
    // Как в SS14: имя «уровня станции» — от уровня по умолчанию.
    assert_eq!(
        station_alert_level_name(&world, station),
        "alert-level-green"
    );
}

#[test]
fn shuttle_arrives_by_the_alert_level_of_the_caller() {
    let Scene {
        mut world,
        grid,
        station,
    } = scene();
    let person = spawn_at(&mut world, "TestPerson", grid, 2, 2);
    set_level(&mut world, station, "Red", false, false, true, None);
    assert_eq!(
        shuttle_time(&world, station),
        Some(Duration::from_secs(120))
    );
    let call = |world: &mut World, requester| {
        crate::round_end::request_round_end(
            world,
            None,
            requester,
            None,
            false,
            crate::round_end::SHUTTLE_CALLED_TEXT,
            crate::round_end::SHUTTLE_SENDER,
            false,
        );
        let length = crate::round_end::expected_shuttle_length(world);
        crate::round_end::cancel_round_end_countdown(world, None, None, true);
        length
    };
    assert_eq!(
        call(&mut world, Some(person)),
        Some(Duration::from_secs(120))
    );
    // Без вызвавшего — по умолчанию.
    assert_eq!(
        call(&mut world, None),
        Some(crate::round_end::DEFAULT_COUNTDOWN)
    );
}
