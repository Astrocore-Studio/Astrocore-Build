use std::time::Duration;

use astrocore_console::ConfigWorldExt;
use astrocore_ecs::GameTime;
use astrocore_map::{MapWorldExt, TransformWorldExt};
use astrocore_prototypes::PrototypeWorldExt;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::manager::{can_run, try_build_limited_events};
use super::scheduler::{chaos_modifier, update_basic};
use super::*;
use crate::game_ticker::{
    ActiveGameRule, GameRule, GameRunLevel, GameTicker, add_game_rule, start_game_rule,
};
use crate::testing::{station, world_with};

const PROTOTYPES: &str = r#"
- type: entity
  id: TestEvent
  components:
  - type: GameRule
  - type: StationEvent
    earliestStart: 0
    reoccurrenceDelay: 10
    weight: 5
- type: entity
  id: LateEvent
  components:
  - type: GameRule
  - type: StationEvent
    earliestStart: 20
- type: entity
  id: CrowdEvent
  components:
  - type: GameRule
  - type: StationEvent
    earliestStart: 0
    minimumPlayers: 5
- type: entity
  id: OnceEvent
  components:
  - type: GameRule
  - type: StationEvent
    earliestStart: 0
    maxOccurrences: 1
- type: entity
  id: SpaceEvent
  components:
  - type: GameRule
  - type: StationEvent
    earliestStart: 0
    duration: 30
  - type: SpaceSpawnRule
    spawnDistance: 10
- type: entity
  id: EndlessSpaceEvent
  components:
  - type: GameRule
  - type: StationEvent
    duration: null
  - type: SpaceSpawnRule
- type: entity
  id: TestScheduler
  components:
  - type: GameRule
  - type: BasicStationEventScheduler
    minimumTimeUntilFirstEvent: 1
    maximumSpanUntilFirstEvent: 0
    minMaxEventTiming:
      min: 5
      max: 5
    scheduledGameRules: !type:AllSelector
      children:
      - id: TestEvent
- type: entity
  id: TestStation
  components:
  - type: StationEventEligible
"#;

fn setup() -> World {
    let mut world = world_with(PROTOTYPES);
    let mut ticker = world.resource_mut::<GameTicker>();
    ticker.run_level = GameRunLevel::InRound;
    ticker.round_started_at = Duration::ZERO;
    world
}

fn set_time(world: &mut World, seconds: f32) {
    let rate = f32::from(world.resource::<GameTime>().tick_rate);
    world.resource_mut::<GameTime>().tick.0 = 1 + (rate * seconds).ceil() as u32;
}

fn ids(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

fn limited(world: &mut World, minutes: u64, players: i32) -> Vec<String> {
    let all = ids(&[
        "TestEvent",
        "LateEvent",
        "CrowdEvent",
        "OnceEvent",
        "Missing",
    ]);
    try_build_limited_events(
        world,
        &all,
        Some(Duration::from_secs(minutes * 60)),
        Some(players),
    )
    .map(|t| t.events.into_iter().map(|(id, _)| id).collect())
    .unwrap_or_default()
}

/// Станция с гридом 16×16, на которой бывают события.
fn eligible_station(world: &mut World) -> Entity {
    let grid = station(world);
    let entity = world.spawn_prototype("TestStation").unwrap();
    world
        .entity_mut(entity)
        .insert(crate::stations::StationData::default());
    crate::stations::add_grid_to_station(world, entity, grid, None);
    grid
}

#[test]
fn limited_events_respect_start_time_players_and_repeats() {
    let mut world = setup();
    assert_eq!(limited(&mut world, 0, 1), ids(&["TestEvent", "OnceEvent"]));
    assert_eq!(
        limited(&mut world, 21, 5),
        ids(&["TestEvent", "LateEvent", "CrowdEvent", "OnceEvent"])
    );
    // Идущие правила: повтор — не раньше задержки, предел повторов.
    add_game_rule(&mut world, "OnceEvent", false).unwrap();
    let rule = add_game_rule(&mut world, "TestEvent", false).unwrap();
    start_game_rule(&mut world, rule);
    assert_eq!(limited(&mut world, 5, 1), Vec::<String>::new());
    assert_eq!(limited(&mut world, 11, 1), ids(&["TestEvent"]));
    let event = manager::prototype_event(&world, "TestEvent").unwrap();
    assert_eq!(event.weight, 5.0);
    // Пропущенное настройкой правило не запускается.
    world
        .set_cvar(&crate::game_ticker::GAME_IGNORED_PRESETS, "TestEvent")
        .unwrap();
    assert!(!can_run(
        &mut world,
        "TestEvent",
        &event,
        1,
        Duration::from_secs(3600)
    ));
}

#[test]
fn event_starts_itself_and_ends_after_duration() {
    let mut world = setup();
    eligible_station(&mut world);
    let rule = add_game_rule(&mut world, "SpaceEvent", false).unwrap();
    event::update(&mut world);
    assert!(world.get::<ActiveGameRule>(rule).is_some());
    let end = world.get::<StationEvent>(rule).unwrap().end_time.unwrap();
    assert_eq!(
        end,
        world.resource::<GameTime>().cur_time() + Duration::from_secs(30)
    );
    set_time(&mut world, 31.0);
    event::update(&mut world);
    assert!(world.get::<GameRule>(rule).is_none());
    // Без длительности правило само не заканчивается.
    let endless = add_game_rule(&mut world, "EndlessSpaceEvent", false).unwrap();
    event::update(&mut world);
    set_time(&mut world, 10_000.0);
    event::update(&mut world);
    assert!(world.get::<ActiveGameRule>(endless).is_some());
}

#[test]
fn space_spawn_picks_free_point_beside_the_station() {
    let mut world = setup();
    let grid = eligible_station(&mut world);
    let rule = add_game_rule(&mut world, "SpaceEvent", false).unwrap();
    let coords = world.get::<SpaceSpawnRule>(rule).unwrap().coords.unwrap();
    let center = world
        .to_map_coordinates(astrocore_map::EntityCoordinates {
            parent: grid,
            position: astrocore_math::Vec2::new(8.0, 8.0),
            z: 0,
        })
        .unwrap();
    assert_eq!(coords.map, center.map);
    // Полудиагональ грида 16×16 и ещё 10.
    let expected = (16.0f32 * 16.0 * 2.0).sqrt() / 2.0 + 10.0;
    assert!(((coords.position - center.position).length() - expected).abs() < 1e-3);
    let map = world.map_entity(coords.map).unwrap();
    let area = astrocore_math::Box2::centered(coords.position, astrocore_math::Vec2::splat(10.0));
    assert!(space_spawn::grids_intersecting(&mut world, map, area).is_empty());
    // Место отдаётся выбору антагонистов.
    let mut event = crate::antag_selection::AntagSelectLocation {
        rule,
        antag: std::sync::Arc::default(),
        session: None,
        coordinates: Vec::new(),
    };
    astrocore_ecs::EventWorldExt::raise(&mut world, rule, &mut event);
    assert_eq!(event.coordinates, vec![coords]);
}

#[test]
fn space_spawn_without_eligible_station_ends_the_rule() {
    let mut world = setup();
    station(&mut world);
    let rule = add_game_rule(&mut world, "SpaceEvent", false).unwrap();
    assert!(world.get::<GameRule>(rule).is_none());
    assert!(world.get::<SpaceSpawnRule>(rule).unwrap().coords.is_none());
}

fn rules_of(world: &mut World, prototype: &str) -> usize {
    world
        .query::<(&GameRule, &astrocore_ecs::MetaData)>()
        .iter(world)
        .filter(|(_, m)| m.prototype.as_deref() == Some(prototype))
        .count()
}

#[test]
fn basic_scheduler_runs_events_from_its_table() {
    let mut world = setup();
    let scheduler = add_game_rule(&mut world, "TestScheduler", false).unwrap();
    start_game_rule(&mut world, scheduler);
    let comp = world.get::<BasicStationEventScheduler>(scheduler).unwrap();
    assert_eq!(comp.time_until_next_event, 1.0);
    world
        .get_mut::<BasicStationEventScheduler>(scheduler)
        .unwrap()
        .time_until_next_event = 0.0;
    // Выключенные события не идут.
    world.set_cvar(&EVENTS_ENABLED, false).unwrap();
    update_basic(&mut world);
    assert_eq!(rules_of(&mut world, "TestEvent"), 0);
    world.set_cvar(&EVENTS_ENABLED, true).unwrap();
    update_basic(&mut world);
    assert_eq!(rules_of(&mut world, "TestEvent"), 1);
    let comp = world.get::<BasicStationEventScheduler>(scheduler).unwrap();
    assert_eq!(comp.time_until_next_event, 5.0);
    // Шаг отсчёта — длительность тика.
    update_basic(&mut world);
    let step = world.resource::<GameTime>().frame_time();
    let comp = world.get::<BasicStationEventScheduler>(scheduler).unwrap();
    assert!((comp.time_until_next_event - (5.0 - step)).abs() < 1e-5);
}

#[test]
fn ramping_chaos_grows_until_end_time() {
    let mut world = setup();
    let scheduler = RampingStationEventScheduler {
        average_chaos: 12.0,
        average_end_time: 90.0,
        end_time: 600.0,
        max_chaos: 10.0,
        starting_chaos: 1.0,
        time_until_next_event: 0.0,
        scheduled_game_rules: astrocore_data::DataNode::null(),
    };
    set_time(&mut world, 0.0);
    assert!((chaos_modifier(&world, &scheduler) - 1.0).abs() < 0.1);
    set_time(&mut world, 300.0);
    assert!((chaos_modifier(&world, &scheduler) - 6.0).abs() < 0.1);
    set_time(&mut world, 700.0);
    assert_eq!(chaos_modifier(&world, &scheduler), 10.0);
}
