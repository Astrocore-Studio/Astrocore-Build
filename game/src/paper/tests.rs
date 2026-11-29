use astrocore_ecs::EventWorldExt;
use astrocore_map::TransformWorldExt;
use astrocore_net::AppearanceValue;
use astrocore_ui::BoundUiMessage;

use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: entity
  id: Human
  components:
  - type: ComplexInteraction
- type: entity
  id: Pen
  components:
  - type: Item
  - type: Tag
    tags: [ Write ]
- type: entity
  id: CyberPen
  components:
  - type: Item
  - type: Tag
    tags: [ Write, WriteIgnoreStamps ]
- type: entity
  id: RubberStamp
  components:
  - type: Item
  - type: Stamp
    stampedName: stamp-component-stamped-name-captain
    stampState: paper_stamp-cap
- type: entity
  id: Sheet
  components:
  - type: Item
  - type: Appearance
  - type: Paper
- type: localizedDataset
  id: Stories
  values:
    prefix: story-
    count: 1
- type: storyTemplate
  id: Simple
  locId: story-template
  variables:
    hero: Stories
"#;

fn use_on(world: &mut World, user: Entity, used: Entity, target: Entity) -> bool {
    let mut event = InteractUsing {
        user,
        used,
        target,
        click: world.map_coordinates(target).unwrap(),
        handled: false,
    };
    world.raise(target, &mut event);
    event.handled
}

fn write(world: &mut World, user: Entity, paper: Entity, text: &str) {
    world.raise(
        paper,
        &mut BoundUiMessage {
            entity: paper,
            key: UI_KEY.into(),
            actor: user,
            message: PaperInputText { text: text.into() },
        },
    );
}

#[test]
fn pen_writes_and_stamps_lock_the_text_except_for_cyber_pens() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "Human", grid, 2, 2);
    let paper = spawn_at(&mut world, "Sheet", grid, 2, 2);
    let pen = spawn_at(&mut world, "Pen", grid, 2, 2);
    assert!(use_on(&mut world, user, pen, paper));
    assert_eq!(world.get::<Paper>(paper).unwrap().mode, PaperAction::Write);
    write(&mut world, user, paper, "Привет");
    let component = world.get::<Paper>(paper).unwrap();
    assert_eq!(component.content, "Привет");
    assert_eq!(component.mode, PaperAction::Read);
    assert_eq!(
        world.appearance(paper, STATUS_VISUALS),
        Some(&AppearanceValue::Text(WRITTEN.into()))
    );
    // Печать — один раз, первая видна на листе.
    let stamp = spawn_at(&mut world, "RubberStamp", grid, 2, 2);
    use_on(&mut world, user, stamp, paper);
    use_on(&mut world, user, stamp, paper);
    assert_eq!(world.get::<Paper>(paper).unwrap().stamped_by.len(), 1);
    assert_eq!(
        world.appearance(paper, STAMP_VISUALS),
        Some(&AppearanceValue::Text("paper_stamp-cap".into()))
    );
    // С печатью обычная ручка не пишет, кибер-ручка — да.
    assert!(use_on(&mut world, user, pen, paper));
    assert_eq!(world.get::<Paper>(paper).unwrap().mode, PaperAction::Read);
    let cyber = spawn_at(&mut world, "CyberPen", grid, 2, 2);
    use_on(&mut world, user, cyber, paper);
    assert_eq!(world.get::<Paper>(paper).unwrap().mode, PaperAction::Write);
}

#[test]
fn illiterate_cannot_write_and_long_text_is_refused() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "Human", grid, 2, 2);
    let paper = spawn_at(&mut world, "Sheet", grid, 2, 2);
    world.get_mut::<Paper>(paper).unwrap().content_size = 3;
    write(&mut world, user, paper, "длинно");
    assert_eq!(world.get::<Paper>(paper).unwrap().content, "");
    world.entity_mut(user).insert(BlockWriting {
        fail_write_message: illiterate(),
    });
    let pen = spawn_at(&mut world, "Pen", grid, 2, 2);
    assert!(use_on(&mut world, user, pen, paper));
    assert_eq!(world.get::<Paper>(paper).unwrap().mode, PaperAction::Read);
    write(&mut world, user, paper, "ок");
    assert_eq!(world.get::<Paper>(paper).unwrap().content, "");
}

#[test]
fn stories_fill_template_variables_from_datasets() {
    let mut world = world_with(PROTOTYPES);
    assert_eq!(
        random_dataset_key(&mut world, "Stories").as_deref(),
        Some("story-1")
    );
    // Без перевода — ключ шаблона.
    assert_eq!(
        generate_story(&mut world, "Simple").as_deref(),
        Some("story-template")
    );
    assert!(generate_story(&mut world, "Missing").is_none());
}
