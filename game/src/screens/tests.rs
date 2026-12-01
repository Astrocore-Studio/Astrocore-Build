use std::time::Duration;

use astrocore_ecs::{EventWorldExt, GameTime};
use astrocore_map::SpawnWorldExt;
use astrocore_net::{AppearanceValue, AppearanceWorldExt};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::*;
use crate::device_network::DeviceNetworkPacket;
use crate::signal_timer::{SCREEN_COLOR, SCREEN_TARGET_TIME, SCREEN_TEXT};
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: entity
  id: TestScreen
  components:
  - type: Screen
  - type: Appearance
"#;

fn packet<T>(sender: Entity, data: T) -> DeviceNetworkPacket<T> {
    DeviceNetworkPacket {
        net_id: 0,
        address: None,
        frequency: 0,
        sender_address: 1,
        sender,
        data,
    }
}

fn text(world: &World, screen: Entity) -> Option<String> {
    match world.appearance(screen, SCREEN_TEXT) {
        Some(AppearanceValue::Text(text)) => Some(text.clone()),
        _ => None,
    }
}

fn target(world: &World, screen: Entity) -> Option<i64> {
    match world.appearance(screen, SCREEN_TARGET_TIME) {
        Some(AppearanceValue::Int(value)) => Some(*value),
        _ => None,
    }
}

fn map_of(world: &World, entity: Entity) -> Option<Entity> {
    world
        .get::<astrocore_map::Transform>(entity)
        .and_then(astrocore_map::Transform::map)
}

#[test]
fn shuttle_timer_shows_on_shuttle_source_and_destination() {
    let mut world = world_with(PROTOTYPES);
    let station_grid = station(&mut world);
    let shuttle = crate::docking::tests::shuttle(&mut world);
    let (centcomm_map, _) = astrocore_map::MapWorldExt::create_map(&mut world, true);
    let (other_map, _) = astrocore_map::MapWorldExt::create_map(&mut world, true);
    let on_shuttle = spawn_at(&mut world, "TestScreen", shuttle, 1, 1);
    let on_station = spawn_at(&mut world, "TestScreen", station_grid, 1, 1);
    let at_centcomm = world
        .spawn_attached(
            "TestScreen",
            astrocore_map::EntityCoordinates::new(centcomm_map, astrocore_math::Vec2::ZERO),
        )
        .unwrap();
    let elsewhere = world
        .spawn_attached(
            "TestScreen",
            astrocore_map::EntityCoordinates::new(other_map, astrocore_math::Vec2::ZERO),
        )
        .unwrap();
    let payload = ScreenShuttlePayload {
        shuttle: Some(shuttle),
        source_map: map_of(&world, station_grid),
        destination_map: Some(centcomm_map),
        shuttle_time: Duration::from_secs(10),
        source_time: Duration::from_secs(20),
        destination_time: Duration::from_secs(30),
        docked: true,
        ..Default::default()
    };
    let now = world.resource::<GameTime>().cur_time().as_millis() as i64;
    for screen in [on_shuttle, on_station, at_centcomm, elsewhere] {
        world.raise(screen, &mut packet(shuttle, payload.clone()));
    }
    // У стыкованного шаттла на нём и на станции — «ETD», у цели — «ETA».
    assert_eq!(target(&world, on_shuttle), Some(now + 10_000));
    assert_eq!(
        text(&world, on_shuttle).as_deref(),
        Some(crate::examine::loc(&world, "shuttle-timer-etd", &[]).as_str())
    );
    assert_eq!(target(&world, on_station), Some(now + 20_000));
    assert_eq!(
        text(&world, on_station).as_deref(),
        Some(crate::examine::loc(&world, "shuttle-timer-etd", &[]).as_str())
    );
    assert_eq!(target(&world, at_centcomm), Some(now + 30_000));
    assert_eq!(
        text(&world, at_centcomm).as_deref(),
        Some(crate::examine::loc(&world, "shuttle-timer-eta", &[]).as_str())
    );
    assert_eq!(target(&world, elsewhere), None);
    // Свой текст и цвет.
    let custom = ScreenShuttlePayload {
        override_text: Some("BYE!".into()),
        override_color: Some("#ff0000".into()),
        ..payload
    };
    world.raise(on_shuttle, &mut packet(shuttle, custom));
    assert_eq!(text(&world, on_shuttle).as_deref(), Some("BYE!"));
    assert_eq!(
        world.appearance(on_shuttle, SCREEN_COLOR),
        Some(&AppearanceValue::Text("#ff0000".into()))
    );
}

#[test]
fn broadcast_text_waits_for_the_running_timer() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let screen = spawn_at(&mut world, "TestScreen", grid, 1, 1);
    let say = |world: &mut World, words: &str| {
        let data = ScreenTextPayload {
            text: Some(words.into()),
        };
        world.raise(screen, &mut packet(screen, data));
    };
    say(&mut world, "hello");
    assert_eq!(text(&world, screen).as_deref(), Some("hello"));
    // Идёт таймер — текст не меняется.
    let timer = ScreenShuttlePayload {
        shuttle: Some(grid),
        shuttle_time: Duration::from_secs(5),
        ..Default::default()
    };
    world.raise(screen, &mut packet(screen, timer));
    say(&mut world, "later");
    assert_eq!(
        text(&world, screen).as_deref(),
        Some(crate::examine::loc(&world, "shuttle-timer-eta", &[]).as_str())
    );
    let rate = f32::from(world.resource::<GameTime>().tick_rate);
    world.resource_mut::<GameTime>().tick.0 += (rate * 6.0) as u32;
    say(&mut world, "later");
    assert_eq!(text(&world, screen).as_deref(), Some("later"));
}
