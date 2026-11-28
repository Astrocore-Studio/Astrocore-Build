use astrocore_ecs::LifecycleWorldExt;

use super::*;

const SPRITE: &str = r#"
sprite: Structures/Wallmounts/signalscreen.rsi
layers:
- state: signalscreen
- state: finished
  map: [ "enum.TimerVisualLayers.Light" ]
"#;

const SCREEN: &str = r#"
color: FloralWhite
scrollEnabled: true
rowData: [{}]
horizontalScrollOffset: 1
leftInvisiblePixels: 2
rightInvisiblePixels: 1
maxScrollingCharacters: 16
frameState:
  state: outer_frame
"#;

fn parse<T: serde::de::DeserializeOwned>(text: &str) -> T {
    astrocore_data::from_node(&astrocore_data::parse_yaml(text).unwrap()).unwrap()
}

fn spawn(world: &mut World) -> Entity {
    let entity = world.spawn_uninitialized();
    let timer: TextScreenTimerVisuals = parse("runningState: running\nfinishedState: finished\n");
    world.entity_mut(entity).insert((
        parse::<Sprite>(SPRITE),
        parse::<TextScreenVisuals>(SCREEN),
        timer,
        astrocore_net::Appearance::default(),
    ));
    entity
}

fn states(world: &World, entity: Entity) -> Vec<Option<String>> {
    let sprite = world.get::<Sprite>(entity).unwrap();
    (0..6)
        .map(|i| {
            let index = sprite.layer_index(&format!("textMapKey0{i}")).unwrap();
            sprite.layers[index].state.clone()
        })
        .collect()
}

fn advance(world: &mut World, seconds: f64) {
    let rate = f64::from(world.resource::<GameTime>().tick_rate);
    world.resource_mut::<GameTime>().tick.0 += (rate * seconds).round() as u32;
}

#[test]
fn characters_map_to_text_states() {
    assert_eq!(state_from_char('A').as_deref(), Some("a"));
    assert_eq!(state_from_char('7').as_deref(), Some("7"));
    assert_eq!(state_from_char(':').as_deref(), Some("colon"));
    assert_eq!(state_from_char('$').as_deref(), Some("speso"));
    assert_eq!(state_from_char(' '), None);
    assert_eq!(state_from_char('Ж'), None);
}

#[test]
fn time_is_shown_with_centiseconds_below_hundred_seconds() {
    assert_eq!(
        convert_time_to_display_value(-1.0, true),
        TimerDisplay(0, 0)
    );
    assert_eq!(
        convert_time_to_display_value(9.87, true).to_string(),
        "09:87"
    );
    assert_eq!(
        convert_time_to_display_value(99.0, true).to_string(),
        "99:00"
    );
    assert_eq!(
        convert_time_to_display_value(125.0, true).to_string(),
        "02:05"
    );
    assert_eq!(
        convert_time_to_display_value(9.87, false).to_string(),
        "00:09"
    );
    assert_eq!(
        convert_time_to_display_value(7300.0, true).to_string(),
        "02:01"
    );
}

#[test]
fn timer_text_goes_to_its_row() {
    let mut timer: TextScreenTimerVisuals = parse("timerRow: 1\n");
    timer.running_text = "CELL".into();
    assert_eq!(timer_string(&timer, TimerDisplay(1, 2)), "CELL\n01:02");
    timer.timer_row = 0;
    assert_eq!(timer_string(&timer, TimerDisplay(1, 2)), "01:02");
    timer.timer_row = -1;
    assert_eq!(timer_string(&timer, TimerDisplay(1, 2)), "CELL");
}

#[test]
fn label_is_drawn_then_timer_counts_down_and_finishes() {
    let mut world = crate::testing::world_with("");
    install(&mut world);
    let screen = spawn(&mut world);
    world.set_appearance(screen, SCREEN_DEFAULT_TEXT, "CELL");
    world.set_appearance(screen, SCREEN_TEXT, "CELL");
    update(&mut world);
    // Буквы — слои по порядку, лишние пусты; рамка — поверх.
    let sprite = world.get::<Sprite>(screen).unwrap().clone();
    assert_eq!(sprite.layers.len(), 2 + 6 + 1);
    assert_eq!(
        sprite.layers.last().unwrap().state.as_deref(),
        Some("outer_frame")
    );
    assert_eq!(
        states(&world, screen),
        [Some("c"), Some("e"), Some("l"), Some("l"), None, None].map(|s| s.map(str::to_owned))
    );
    let first = sprite.layer_index("textMapKey00").unwrap();
    assert_eq!(
        sprite.layers[first].sprite.as_deref(),
        Some("Effects/text.rsi")
    );
    assert_eq!(
        sprite.layers[first].color,
        Color::parse("FloralWhite").unwrap()
    );
    // (0 − 4/2 + 0,5) × 4 пикселя.
    assert!((sprite.layers[first].offset.x - (-6.0 / 32.0)).abs() < 1e-6);
    // Запуск: надпись убрана, на экране отсчёт, свет «идёт».
    let now = world.resource::<GameTime>().cur_time().as_secs_f64();
    world.set_appearance(screen, SCREEN_TEXT, "");
    world.set_appearance(
        screen,
        SCREEN_TARGET_TIME,
        crate::signal_timer::millis(now + 10.0),
    );
    update(&mut world);
    update(&mut world);
    assert_eq!(
        states(&world, screen),
        // Как в SS14: миллисекунды отбрасываются, 9,999… с — «09:99».
        [
            Some("0"),
            Some("9"),
            Some("colon"),
            Some("9"),
            Some("9"),
            None
        ]
        .map(|s| s.map(str::to_owned))
    );
    let light = |world: &World| {
        let sprite = world.get::<Sprite>(screen).unwrap();
        sprite.layers[sprite.layer_index(TIMER_LIGHT_LAYER).unwrap()]
            .state
            .clone()
    };
    assert_eq!(light(&world).as_deref(), Some("running"));
    advance(&mut world, 11.0);
    update(&mut world);
    update(&mut world);
    assert_eq!(light(&world).as_deref(), Some("finished"));
    assert_eq!(
        states(&world, screen)[..4],
        [Some("c"), Some("e"), Some("l"), Some("l")].map(|s| s.map(str::to_owned))
    );
}

#[test]
fn long_text_scrolls_by_pixels() {
    let mut world = crate::testing::world_with("");
    install(&mut world);
    let screen = spawn(&mut world);
    world.set_appearance(screen, SCREEN_TEXT, "SECURITY");
    world.set_appearance(screen, SCREEN_TEXT_TIME, crate::signal_timer::millis(0.0));
    update(&mut world);
    let row = |world: &World| world.get::<TextScreenVisuals>(screen).unwrap().row_data[0].clone();
    // 8 букв + 4 пробела; шаг — 5 с / 8 / 4 пикселя, не дольше 0,1 с.
    assert_eq!(row(&world).text, "SECURITY    ");
    assert!((row(&world).scroll_delay - 0.1).abs() < 1e-9);
    let start = row(&world).scroll_position;
    advance(&mut world, 1.0);
    update(&mut world);
    assert!(row(&world).scroll_position > start);
}
