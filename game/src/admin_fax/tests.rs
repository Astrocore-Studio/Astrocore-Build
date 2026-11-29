use astrocore_ecs::GameWorldExt;

use super::*;
use crate::paper::Paper;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: entity
  id: Paper
  components:
  - type: Item
  - type: Paper
- type: entity
  id: Fax
  components:
  - type: ApcPowerReceiver
    needsPower: false
  - type: FaxMachine
    name: Bridge
    paperSlot: {}
  - type: DeviceNetwork
    deviceNetId: Wireless
    receiveFrequency: 2640
    transmitFrequency: 2640
"#;

#[test]
fn admin_letter_is_printed_stamped_and_locked() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let fax = spawn_at(&mut world, "Fax", grid, 1, 1);
    world.entity_mut(fax).insert(NetEntity(7));
    let list = entries(&mut world);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].uid, NetEntity(7));
    assert_eq!(list[0].name, "Bridge");
    assert!(!list[0].address.is_empty());

    let red = Color::from_hex("#BB3232").unwrap();
    send(
        &mut world,
        fax,
        &AdminFaxLetter {
            title: "Приказ".into(),
            from: "ЦК".into(),
            content: "Работать".into(),
            stamp_state: "paper_stamp-centcom".into(),
            stamp_color: red,
            locked: true,
        },
    );
    let rate = f32::from(world.resource::<astrocore_ecs::GameTime>().tick_rate);
    for _ in 0..(2.5 * rate) as u32 {
        world.run_tick();
    }
    let printed: Vec<(Entity, Paper)> = world
        .query::<(Entity, &Paper)>()
        .iter(&world)
        .map(|(e, p)| (e, p.clone()))
        .collect();
    assert_eq!(printed.len(), 1);
    let (paper, component) = &printed[0];
    assert_eq!(component.content, "Работать");
    assert!(component.editing_disabled);
    assert_eq!(
        component.stamp_state.as_deref(),
        Some("paper_stamp-centcom")
    );
    assert_eq!(component.stamped_by[0].stamped_name, "ЦК");
    assert_eq!(component.stamped_by[0].stamped_color, red);
    assert_eq!(
        world
            .get::<astrocore_ecs::MetaData>(*paper)
            .unwrap()
            .name
            .as_deref(),
        Some("Приказ")
    );
}

#[test]
fn messages_need_an_open_window_and_a_complete_form() {
    let mut world = world_with(PROTOTYPES);
    let session = world.spawn_empty().id();
    // Без открытого окна сообщение не принимается.
    handle_message(&mut world, session, &AdminFaxMessage::Close);
    assert!(world.resource::<AdminFaxWindows>().0.is_empty());
    open(&mut world, session);
    assert!(world.resource::<AdminFaxWindows>().0.contains(&session));
    handle_message(&mut world, session, &AdminFaxMessage::Close);
    assert!(!world.resource::<AdminFaxWindows>().0.contains(&session));

    let mut window = AdminFaxWindow {
        entries: vec![AdminFaxEntry {
            uid: NetEntity(3),
            name: "Bridge".into(),
            address: "0000-0001".into(),
        }],
        selected_fax: Some(0),
        stamps: vec!["paper_stamp-ok".into()],
        selected_stamp: Some(0),
        ..AdminFaxWindow::default()
    };
    // Без названия и текста — не отправить.
    assert!(window.send_message().is_none());
    window.title = "Приказ".into();
    window.content = "Текст".into();
    let Some(AdminFaxMessage::Send { target, letter }) = window.send_message() else {
        panic!("нет сообщения");
    };
    assert_eq!(target, NetEntity(3));
    assert_eq!(letter.stamp_color, Color::from_hex("#BB3232").unwrap());
}
