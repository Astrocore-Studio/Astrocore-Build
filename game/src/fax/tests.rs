use astrocore_ecs::GameWorldExt;

use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: damageType
  id: Blunt
  name: damage-type-blunt
- type: entity
  id: Human
  components:
  - type: Hands
    startingHands:
      hand_right:
        location: Right
- type: entity
  id: Letter
  components:
  - type: Item
  - type: Paper
  - type: FaxableObject
- type: entity
  id: Paper
  components:
  - type: Item
  - type: Paper
- type: entity
  id: Mouse
  components:
  - type: Item
  - type: Damageable
  - type: Injurable
  - type: MobState
  - type: FaxableObject
    insertingState: inserting_mouse
- type: entity
  id: Fax
  components:
  - type: Appearance
  - type: ApcPowerReceiver
    needsPower: false
  - type: Faxecute
    damage:
      types:
        Blunt: 100
  - type: FaxMachine
    paperSlot:
      whitelist:
        components:
        - FaxableObject
  - type: DeviceNetwork
    deviceNetId: Wireless
    receiveFrequency: 2640
    transmitFrequency: 2640
  - type: WirelessNetwork
    range: 100
"#;

fn run(world: &mut World, seconds: f32) {
    let rate = f32::from(world.resource::<GameTime>().tick_rate);
    for _ in 0..(seconds * rate).ceil() as u32 {
        world.run_tick();
    }
}

fn papers_with(world: &mut World, text: &str) -> Vec<Entity> {
    world
        .query::<(Entity, &Paper)>()
        .iter(world)
        .filter(|(_, p)| p.content.starts_with(text))
        .map(|(e, _)| e)
        .collect()
}

#[test]
fn letter_is_sent_to_a_known_fax_and_printed_there() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "Human", grid, 1, 1);
    let receiver = spawn_at(&mut world, "Fax", grid, 1, 1);
    let sender = spawn_at(&mut world, "Fax", grid, 3, 3);
    world.get_mut::<FaxMachine>(receiver).unwrap().fax_name = "Bridge".into();
    refresh(&mut world, sender);
    let known = world.get::<FaxMachine>(sender).unwrap().known_faxes.clone();
    assert_eq!(known.len(), 1);
    assert_eq!(known[0].1, "Bridge");

    let letter = spawn_at(&mut world, "Letter", grid, 3, 3);
    crate::paper::set_content(&mut world, letter, "hello");
    assert!(crate::item_slots::insert(
        &mut world, sender, PAPER_SLOT, letter
    ));
    // Пока затягивается — не отправить и не вынуть.
    assert!(!crate::item_slots::can_eject(
        &mut world,
        sender,
        PAPER_SLOT,
        Some(user)
    ));
    set_destination(&mut world, sender, known[0].0);
    run(&mut world, 2.0);
    assert!(crate::item_slots::can_eject(
        &mut world,
        sender,
        PAPER_SLOT,
        Some(user)
    ));
    send(&mut world, sender, user);
    assert_eq!(
        world
            .get::<FaxMachine>(receiver)
            .unwrap()
            .printing_queue
            .len(),
        1
    );
    // Перерыв: второй раз сразу не уходит.
    send(&mut world, sender, user);
    assert_eq!(
        world
            .get::<FaxMachine>(receiver)
            .unwrap()
            .printing_queue
            .len(),
        1
    );
    run(&mut world, 2.5);
    let printed = papers_with(&mut world, "hello\n");
    assert_eq!(printed.len(), 1);
    let content = world.get::<Paper>(printed[0]).unwrap().content.clone();
    assert_eq!(content, "hello\nfax-machine-sender-info");
    assert!(
        world
            .get::<FaxMachine>(receiver)
            .unwrap()
            .printing_queue
            .is_empty()
    );
}

#[test]
fn copy_and_print_file_queue_on_the_same_fax() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "Human", grid, 1, 1);
    let fax = spawn_at(&mut world, "Fax", grid, 1, 1);
    let letter = spawn_at(&mut world, "Letter", grid, 1, 1);
    crate::paper::set_content(&mut world, letter, "orders");
    crate::labels::label(&mut world, letter, Some("top"));
    crate::item_slots::insert(&mut world, fax, PAPER_SLOT, letter);
    run(&mut world, 2.0);
    copy(&mut world, fax, user);
    let queue = world.get::<FaxMachine>(fax).unwrap().printing_queue.clone();
    assert_eq!(queue.len(), 1);
    assert_eq!(queue[0].content, "orders");
    assert_eq!(queue[0].label.as_deref(), Some("top"));
    assert_eq!(queue[0].prototype_id, "Letter");
    // Печать файла перерыв не проверяет.
    print_file(
        &mut world,
        fax,
        user,
        &FaxFileMessage {
            label: None,
            content: "file".into(),
            office_paper: false,
        },
    );
    assert_eq!(
        world.get::<FaxMachine>(fax).unwrap().printing_queue.len(),
        2
    );
    run(&mut world, 5.0);
    let copies = papers_with(&mut world, "orders");
    assert_eq!(copies.len(), 2);
    // Копия — тем же прототипом, что и оригинал.
    for copy in copies {
        let prototype = world
            .get::<MetaData>(copy)
            .and_then(|m| m.prototype.as_deref().map(str::to_owned));
        assert_eq!(prototype.as_deref(), Some("Letter"));
    }
    assert_eq!(papers_with(&mut world, "file").len(), 1);
}

#[test]
fn power_loss_while_inserting_drops_the_letter() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let fax = spawn_at(&mut world, "Fax", grid, 1, 1);
    let letter = spawn_at(&mut world, "Letter", grid, 1, 1);
    crate::item_slots::insert(&mut world, fax, PAPER_SLOT, letter);
    // Вид меняется на такте — как в SS14.
    world.run_tick();
    assert_eq!(
        world.appearance(fax, VISUAL_STATE),
        Some(&astrocore_net::AppearanceValue::Text("Inserting".into()))
    );
    let mut event = PowerChanged {
        powered: false,
        receiving: 0.0,
    };
    world.raise(fax, &mut event);
    assert!(paper_item(&world, fax).is_none());
    assert_eq!(
        world.appearance(fax, VISUAL_STATE),
        Some(&astrocore_net::AppearanceValue::Text("Normal".into()))
    );
}

#[test]
fn rename_rejects_long_and_known_names() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "Human", grid, 1, 1);
    let other = spawn_at(&mut world, "Fax", grid, 1, 1);
    world.get_mut::<FaxMachine>(other).unwrap().fax_name = "Bridge".into();
    let fax = spawn_at(&mut world, "Fax", grid, 2, 2);
    refresh(&mut world, fax);
    rename(&mut world, fax, user, "x".repeat(21));
    assert_eq!(world.get::<FaxMachine>(fax).unwrap().fax_name, "Unknown");
    rename(&mut world, fax, user, "Bridge".into());
    assert_eq!(world.get::<FaxMachine>(fax).unwrap().fax_name, "Unknown");
    rename(&mut world, fax, user, "Медотсек".into());
    assert_eq!(world.get::<FaxMachine>(fax).unwrap().fax_name, "Медотсек");
}

#[test]
fn living_thing_in_the_tray_gets_hurt_instead_of_sent() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let fax = spawn_at(&mut world, "Fax", grid, 1, 1);
    let mouse = spawn_at(&mut world, "Mouse", grid, 1, 1);
    crate::item_slots::insert(&mut world, fax, PAPER_SLOT, mouse);
    world.run_tick();
    assert!(has_mob_in_tray(&world, fax));
    assert_eq!(
        world.appearance(fax, INSERTING_STATE),
        Some(&astrocore_net::AppearanceValue::Text(
            "inserting_mouse".into()
        ))
    );
    faxecute(&mut world, fax);
    assert!(world.total_damage(mouse) > crate::fixed_point::FixedPoint2::ZERO);
}

#[test]
fn round_time_reads_like_a_time_span() {
    assert_eq!(format_round_time(0), "00:00:00");
    assert_eq!(format_round_time(3725), "01:02:05");
    assert_eq!(format_round_time(90_061), "1.01:01:01");
}
