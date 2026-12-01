use astrocore_ecs::{EventWorldExt, GameTime};
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;

use super::*;
use crate::cartridge_loader::{CartridgeLoaderNotificationSent, install_program, program_with};
use crate::cartridges::{NewsReaderCartridge, NewsReaderUiAction, NewsReaderUiMessage};
use crate::station_records::tests::{Scene, scene_with};
use crate::testing::spawn_at;

const PROTOTYPES: &str = r#"
- type: entity
  id: TestPda
  components:
  - type: CartridgeLoader
    uiKey: enum.PdaUiKey.Key
- type: entity
  id: NewsReaderCartridge
  components:
  - type: Cartridge
    programName: news-read-program-name
  - type: NewsReaderCartridge
- type: entity
  id: TestNewsWriter
  components:
  - type: NewsWriter
- type: entity
  id: TestLockedNewsWriter
  components:
  - type: NewsWriter
  - type: AccessReader
    access: [["Service"]]
"#;

#[derive(Resource, Default)]
struct Notifications(Vec<String>);

struct Setup {
    world: World,
    station: Entity,
    writer: Entity,
    pda: Entity,
    reader: Entity,
}

fn setup(writer: &str) -> Setup {
    let Scene {
        mut world,
        grid,
        station,
    } = scene_with(PROTOTYPES);
    let writer = spawn_at(&mut world, writer, grid, 0, 0);
    let pda = spawn_at(&mut world, "TestPda", grid, 1, 1);
    assert!(install_program(
        &mut world,
        pda,
        "NewsReaderCartridge",
        true
    ));
    let reader = program_with::<NewsReaderCartridge>(&world, pda).unwrap();
    world.init_resource::<Notifications>();
    world.subscribe::<crate::cartridge_loader::CartridgeLoader, CartridgeLoaderNotificationSent>(
        |world, _, event| {
            let message = event.message.clone();
            world.resource_mut::<Notifications>().0.push(message);
        },
    );
    writer::update(&mut world);
    Setup {
        world,
        station,
        writer,
        pda,
        reader,
    }
}

fn publish(world: &mut World, writer: Entity, title: &str) {
    let actor = world.spawn_empty().id();
    writer::on_message(
        world,
        writer,
        actor,
        &NewsWriterMessage::Publish {
            title: title.into(),
            content: "content".into(),
        },
    );
}

fn titles(world: &World, station: Entity) -> Vec<String> {
    world
        .get::<StationNews>(station)
        .unwrap()
        .articles
        .iter()
        .map(|a| a.title.clone())
        .collect()
}

#[test]
fn publishing_cuts_the_title_notifies_readers_and_starts_the_cooldown() {
    let Setup {
        mut world,
        station,
        writer,
        ..
    } = setup("TestNewsWriter");
    // Консоль на карте даёт станции статьи; публикация разрешена после `Update`.
    assert!(world.get::<StationNews>(station).is_some());
    assert!(world.get::<NewsWriter>(writer).unwrap().publish_enabled);
    publish(&mut world, writer, &"a".repeat(30));
    assert_eq!(titles(&world, station), [format!("{}...", "a".repeat(25))]);
    let article = &world.get::<StationNews>(station).unwrap().articles[0];
    assert_eq!(article.author, None);
    assert_eq!(
        world.resource::<Notifications>().0,
        [format!("{}...", "a".repeat(25))]
    );
    // Перерыв: вторая публикация не проходит, пока не пройдёт 20 с.
    publish(&mut world, writer, "second");
    assert_eq!(titles(&world, station).len(), 1);
    let rate = u32::from(world.resource::<GameTime>().tick_rate);
    world.resource_mut::<GameTime>().tick.0 += rate * 21;
    writer::update(&mut world);
    publish(&mut world, writer, "second");
    assert_eq!(titles(&world, station).len(), 2);
}

#[test]
fn deleting_needs_access() {
    let Setup {
        mut world,
        station,
        writer,
        ..
    } = setup("TestLockedNewsWriter");
    try_add_news(&mut world, writer, "first", "text", None, None).unwrap();
    let actor = world.spawn_empty().id();
    writer::on_message(&mut world, writer, actor, &NewsWriterMessage::Delete(0));
    assert_eq!(titles(&world, station), ["first"]);
    world
        .entity_mut(writer)
        .remove::<crate::access::AccessReader>();
    writer::on_message(&mut world, writer, actor, &NewsWriterMessage::Delete(5));
    assert_eq!(titles(&world, station), ["first"]);
    writer::on_message(&mut world, writer, actor, &NewsWriterMessage::Delete(0));
    assert!(titles(&world, station).is_empty());
}

#[test]
fn the_reader_leafs_around_and_can_mute_notifications() {
    let Setup {
        mut world,
        writer,
        pda,
        reader,
        ..
    } = setup("TestNewsWriter");
    try_add_news(&mut world, writer, "one", "text", None, None).unwrap();
    try_add_news(&mut world, writer, "two", "text", None, None).unwrap();
    let action = |world: &mut World, action| {
        let mut event = crate::cartridge_loader::CartridgeMessage {
            loader: pda,
            actor: pda,
            message: NewsReaderUiMessage(action),
        };
        world.raise(reader, &mut event);
    };
    let number = |world: &World| {
        world
            .get::<NewsReaderCartridge>(reader)
            .unwrap()
            .article_number
    };
    action(&mut world, NewsReaderUiAction::Prev);
    assert_eq!(number(&world), 1);
    action(&mut world, NewsReaderUiAction::Next);
    assert_eq!(number(&world), 0);
    action(&mut world, NewsReaderUiAction::NotificationSwitch);
    try_add_news(&mut world, writer, "three", "text", None, None).unwrap();
    assert_eq!(world.resource::<Notifications>().0, ["one", "two"]);
}
