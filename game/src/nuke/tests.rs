use astrocore_ecs::{GameTime, MetaData};
use astrocore_light::PointLight;
use astrocore_map::{ContainerWorldExt, Transform, TransformWorldExt};
use astrocore_net::{AppearanceValue, AppearanceWorldExt};
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;

use super::system::{on_message, update};
use super::*;
use crate::item_slots;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r##"
- type: explosion
  id: Default
  damagePerIntensity:
    types:
      Heat: 5
- type: entity
  id: TestNuke
  name: nuclear fission explosive
  components:
  - type: Transform
    anchored: true
  - type: Appearance
  - type: PointLight
    enabled: false
  - type: NavMapBeacon
    color: "#ff0000"
    text: nuclear fission explosive
    enabled: false
  - type: NukeLabel
  - type: Nuke
    explosionType: Default
    maxIntensity: 100
    intensitySlope: 5
    totalIntensity: 5000000
    diskSlot:
      name: nuke-slot-component-slot-name-disk
      whitelist:
        components:
        - NukeDisk
    alertLevelOnActivate: DeltaNuke
    alertLevelOnDeactivate: Green
  - type: ItemSlots
- type: entity
  id: TestDisk
  components:
  - type: Item
  - type: NukeDisk
- type: entity
  id: TestOperative
- type: entity
  id: TestCodePaper
  components:
  - type: Paper
  - type: NukeCodePaper
- type: entity
  id: TestFax
  components:
  - type: Appearance
  - type: FaxMachine
    receiveNukeCodes: true
    paperSlot: {}
"##;

#[derive(Resource, Default)]
struct Heard {
    exploded: Vec<Option<Entity>>,
    disarmed: usize,
}

/// Станция с гридом 16×16; бомба в середине.
fn setup() -> (World, Entity, Entity) {
    let mut world = world_with(PROTOTYPES);
    world.init_resource::<Heard>();
    world.subscribe_broadcast::<NukeExploded>(|world, event| {
        let station = event.owning_station;
        world.resource_mut::<Heard>().exploded.push(station);
    });
    world.subscribe_broadcast::<NukeDisarmSuccess>(|world, _| {
        world.resource_mut::<Heard>().disarmed += 1;
    });
    let grid = station(&mut world);
    let station_entity = world.spawn_entity();
    world
        .entity_mut(station_entity)
        .insert(crate::stations::StationData::default());
    crate::stations::add_grid_to_station(&mut world, station_entity, grid, None);
    (world, grid, station_entity)
}

fn nuke(world: &World, bomb: Entity) -> &Nuke {
    world.get::<Nuke>(bomb).unwrap()
}

fn advance(world: &mut World, seconds: f64) {
    let rate = f64::from(world.resource::<GameTime>().tick_rate);
    world.resource_mut::<GameTime>().tick.0 += (rate * seconds).round() as u32;
}

/// Тики обновления бомб на `seconds` секунд.
fn run(world: &mut World, seconds: f32) {
    let rate = f32::from(world.resource::<GameTime>().tick_rate);
    for _ in 0..(seconds * rate).round() as u32 {
        update(world);
    }
}

fn press(world: &mut World, bomb: Entity, user: Entity, message: NukeMessage) {
    on_message(world, bomb, user, &message);
}

fn type_code(world: &mut World, bomb: Entity, user: Entity, code: &str) {
    for digit in code.chars() {
        let value = digit.to_digit(10).unwrap() as i32;
        press(world, bomb, user, NukeMessage::Keypad(value));
    }
    press(world, bomb, user, NukeMessage::KeypadEnter);
}

/// Бомба с вставленным диском и введённым кодом.
fn ready_bomb(world: &mut World, grid: Entity) -> (Entity, Entity, Entity) {
    let bomb = spawn_at(world, "TestNuke", grid, 8, 8);
    let user = spawn_at(world, "TestOperative", grid, 8, 7);
    let disk = spawn_at(world, "TestDisk", grid, 8, 6);
    assert!(item_slots::insert(world, bomb, NUKE_DISK_SLOT, disk));
    advance(world, 5.0);
    let code = nuke(world, bomb).code.clone();
    type_code(world, bomb, user, &code);
    assert_eq!(nuke(world, bomb).status, NukeStatus::AwaitArm);
    (bomb, user, disk)
}

#[test]
fn map_init_rolls_the_code_and_the_serial() {
    let (mut world, grid, station_entity) = setup();
    let bomb = spawn_at(&mut world, "TestNuke", grid, 8, 8);
    let component = nuke(&world, bomb);
    assert_eq!(component.code.len(), 6);
    assert!(component.code.chars().all(|c| c.is_ascii_digit()));
    assert_eq!(component.remaining_time, 300.0);
    assert_eq!(component.total_intensity, 5_000_000.0);
    assert_eq!(component.origin_station, Some(station_entity));
    assert_eq!(component.status, NukeStatus::AwaitDisk);
    // Имя с номером: «… (nuke-label-nanotrasen)» — без перевода ключ остаётся как есть.
    let name = world.get::<MetaData>(bomb).unwrap().name.clone().unwrap();
    assert_eq!(name, "nuclear fission explosive (nuke-label-nanotrasen)");
}

#[test]
fn the_code_needs_the_disk_and_one_second_between_tries() {
    let (mut world, grid, _) = setup();
    let bomb = spawn_at(&mut world, "TestNuke", grid, 8, 8);
    let user = spawn_at(&mut world, "TestOperative", grid, 8, 7);
    // Без диска клавиатура молчит.
    press(&mut world, bomb, user, NukeMessage::Keypad(1));
    assert_eq!(nuke(&world, bomb).entered_code, "");
    let disk = spawn_at(&mut world, "TestDisk", grid, 8, 6);
    assert!(item_slots::insert(&mut world, bomb, NUKE_DISK_SLOT, disk));
    assert_eq!(nuke(&world, bomb).status, NukeStatus::AwaitCode);
    let code = nuke(&world, bomb).code.clone();
    let wrong: String = code
        .chars()
        .map(|c| if c == '9' { '0' } else { '9' })
        .collect();
    advance(&mut world, 5.0);
    type_code(&mut world, bomb, user, &format!("{wrong}1"));
    // Лишняя цифра не набирается, неверный код стирается.
    assert_eq!(nuke(&world, bomb).entered_code, "");
    assert_eq!(nuke(&world, bomb).status, NukeStatus::AwaitCode);
    // Сразу же снова проверить нельзя: код остаётся набранным.
    type_code(&mut world, bomb, user, &code);
    assert_eq!(nuke(&world, bomb).entered_code, code);
    advance(&mut world, 1.0);
    press(&mut world, bomb, user, NukeMessage::KeypadEnter);
    assert_eq!(nuke(&world, bomb).status, NukeStatus::AwaitArm);
    assert_eq!(nuke(&world, bomb).remaining_time, 300.0);
    // Диск вынули — снова ждём диск.
    world.remove_from_container(disk, None).unwrap();
    assert_eq!(nuke(&world, bomb).status, NukeStatus::AwaitArm);
}

#[test]
fn a_microwaved_disk_shifts_the_timer_but_not_below_the_minimum() {
    let (mut world, grid, _) = setup();
    let bomb = spawn_at(&mut world, "TestNuke", grid, 8, 8);
    let user = spawn_at(&mut world, "TestOperative", grid, 8, 7);
    let disk = spawn_at(&mut world, "TestDisk", grid, 8, 6);
    system::on_microwaved(&mut world, disk);
    let shift = world.get::<NukeDisk>(disk).unwrap().time_modifier.unwrap();
    // Второй раз не меняет.
    system::on_microwaved(&mut world, disk);
    assert_eq!(
        world.get::<NukeDisk>(disk).unwrap().time_modifier,
        Some(shift)
    );
    world.get_mut::<NukeDisk>(disk).unwrap().time_modifier = Some(-200.0);
    assert!(item_slots::insert(&mut world, bomb, NUKE_DISK_SLOT, disk));
    advance(&mut world, 5.0);
    let code = nuke(&world, bomb).code.clone();
    type_code(&mut world, bomb, user, &code);
    assert_eq!(nuke(&world, bomb).remaining_time, 180.0);
}

#[test]
fn anchoring_needs_the_disk_and_floor_all_around() {
    let (mut world, grid, _) = setup();
    let bomb = spawn_at(&mut world, "TestNuke", grid, 2, 2);
    let user = spawn_at(&mut world, "TestOperative", grid, 2, 3);
    let anchored = |world: &World| world.get::<Transform>(bomb).unwrap().anchored();
    assert!(anchored(&world));
    // Без диска не открепить.
    press(&mut world, bomb, user, NukeMessage::Anchor);
    assert!(anchored(&world));
    let disk = spawn_at(&mut world, "TestDisk", grid, 3, 3);
    assert!(item_slots::insert(&mut world, bomb, NUKE_DISK_SLOT, disk));
    // Открепление запирает диск.
    press(&mut world, bomb, user, NukeMessage::Anchor);
    assert!(!anchored(&world));
    assert!(!item_slots::can_eject(
        &mut world,
        bomb,
        NUKE_DISK_SLOT,
        Some(user)
    ));
    // У края грида в пяти клетках космос — не закрепить.
    press(&mut world, bomb, user, NukeMessage::Anchor);
    assert!(!anchored(&world));
    world
        .set_coordinates(
            bomb,
            astrocore_map::EntityCoordinates::new(grid, astrocore_math::Vec2::new(8.3, 8.6)),
            None,
        )
        .unwrap();
    press(&mut world, bomb, user, NukeMessage::Anchor);
    assert!(anchored(&world));
    assert_eq!(
        world.get::<Transform>(bomb).unwrap().local_position(),
        astrocore_math::Vec2::new(8.5, 8.5)
    );
    assert!(item_slots::can_eject(
        &mut world,
        bomb,
        NUKE_DISK_SLOT,
        Some(user)
    ));
    assert_eq!(
        world.appearance(bomb, VISUALS_DEPLOYED).cloned(),
        Some(AppearanceValue::Bool(true))
    );
}

#[test]
fn an_armed_bomb_sings_wails_and_explodes() {
    let (mut world, grid, _) = setup();
    let (bomb, user, _) = ready_bomb(&mut world, grid);
    press(&mut world, bomb, user, NukeMessage::Arm);
    assert_eq!(nuke(&world, bomb).status, NukeStatus::Armed);
    assert!(world.get::<PointLight>(bomb).unwrap().enabled);
    assert!(
        world
            .get::<crate::nav_map::NavMapBeacon>(bomb)
            .unwrap()
            .enabled
    );
    assert!(!item_slots::can_eject(
        &mut world,
        bomb,
        NUKE_DISK_SLOT,
        Some(user)
    ));
    assert_eq!(
        world.appearance(bomb, VISUALS_STATE).cloned(),
        Some(AppearanceValue::Text("Armed".into()))
    );
    // Песни нет (коллекции нет), сирена — за десять секунд.
    run(&mut world, 289.0);
    assert!(!nuke(&world, bomb).played_alert_sound);
    run(&mut world, 1.5);
    assert!(nuke(&world, bomb).played_alert_sound);
    assert_eq!(
        world.appearance(bomb, VISUALS_STATE).cloned(),
        Some(AppearanceValue::Text("YoureFucked".into()))
    );
    run(&mut world, 10.0);
    assert!(world.get_entity(bomb).is_err());
    assert_eq!(world.resource::<Heard>().exploded, vec![Some(grid)]);
    let queued = &world.resource::<crate::explosion::Explosions>().queue;
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].total_intensity, 5_000_000.0);
}

#[test]
fn disarming_starts_a_cooldown_and_keeps_the_minimum_time() {
    let (mut world, grid, _) = setup();
    let (bomb, user, _) = ready_bomb(&mut world, grid);
    press(&mut world, bomb, user, NukeMessage::Arm);
    run(&mut world, 200.0);
    let mut done = crate::do_after::DoAfterDone {
        event: NukeDisarmDoAfter,
        user,
        target: Some(bomb),
        used: None,
        cancelled: false,
        handled: false,
        repeat: false,
        delay: 30.0,
    };
    system::on_do_after(&mut world, bomb, &mut done);
    assert!(done.handled);
    assert_eq!(world.resource::<Heard>().disarmed, 1);
    let component = nuke(&world, bomb);
    assert_eq!(component.status, NukeStatus::Cooldown);
    assert_eq!(component.remaining_time, 180.0);
    assert_eq!(component.cooldown_time, 30.0);
    assert!(!world.get::<PointLight>(bomb).unwrap().enabled);
    // После паузы бомба снова ждёт взвода.
    run(&mut world, 30.5);
    assert_eq!(nuke(&world, bomb).status, NukeStatus::AwaitArm);
}

#[test]
fn unanchoring_an_armed_bomb_disarms_it_only_with_time_to_spare() {
    let (mut world, grid, _) = setup();
    let (bomb, user, _) = ready_bomb(&mut world, grid);
    press(&mut world, bomb, user, NukeMessage::Arm);
    // Кнопка закрепления у взведённой бомбы не работает.
    press(&mut world, bomb, user, NukeMessage::Anchor);
    assert_eq!(nuke(&world, bomb).status, NukeStatus::Armed);
    world.unanchor(bomb);
    assert_eq!(nuke(&world, bomb).status, NukeStatus::Cooldown);

    let (late, _, _) = ready_bomb(&mut world, grid);
    toggle_bomb(&mut world, late);
    set_remaining_time(&mut world, late, 20.0);
    world.unanchor(late);
    assert_eq!(nuke(&world, late).status, NukeStatus::Armed);
}

#[test]
fn keypad_zero_raises_the_last_key_by_an_octave_at_most() {
    let (mut world, grid, _) = setup();
    let bomb = spawn_at(&mut world, "TestNuke", grid, 8, 8);
    let user = spawn_at(&mut world, "TestOperative", grid, 8, 7);
    press(&mut world, bomb, user, NukeMessage::Keypad(8));
    assert_eq!(nuke(&world, bomb).last_played_keypad_semitones, 9);
    // Ноль не запоминается.
    press(&mut world, bomb, user, NukeMessage::Keypad(0));
    assert_eq!(nuke(&world, bomb).last_played_keypad_semitones, 9);
}

#[test]
fn code_paper_and_faxes_get_the_station_code() {
    let (mut world, grid, station_entity) = setup();
    let bomb = spawn_at(&mut world, "TestNuke", grid, 8, 8);
    let code = nuke(&world, bomb).code.clone();
    let paper = spawn_at(&mut world, "TestCodePaper", grid, 3, 3);
    let content = world
        .get::<crate::paper::Paper>(paper)
        .unwrap()
        .content
        .clone();
    assert_eq!(content, "nuke-codes-message\nnuke-codes-list");
    let fax = spawn_at(&mut world, "TestFax", grid, 4, 4);
    assert!(send_nuke_codes(&mut world, station_entity));
    let queue = &world
        .get::<crate::fax::FaxMachine>(fax)
        .unwrap()
        .printing_queue;
    assert_eq!(queue.len(), 1);
    assert_eq!(queue[0].stamp_state.as_deref(), Some("paper_stamp-centcom"));
    // Без станции кодов нет.
    assert!(!send_nuke_codes(&mut world, grid));
    assert_eq!(code.len(), 6);
}
