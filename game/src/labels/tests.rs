use astrocore_ecs::EventWorldExt;
use astrocore_map::TransformWorldExt;

use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: entity
  id: Jug
  name: jug
  components:
  - type: Item
  - type: Label
    localizedLabel: reagent-name-aluminium
- type: entity
  id: Human
  components:
  - type: ComplexInteraction
- type: entity
  id: Labeler
  components:
  - type: Item
  - type: HandLabeler
    maxLabelChars: 5
- type: entity
  id: Crate
  components:
  - type: Item
  - type: Appearance
  - type: PaperLabel
    labelSlot:
      whitelist:
        components: [ Paper ]
- type: entity
  id: Note
  components:
  - type: Item
  - type: Paper
    content: hello
"#;

#[test]
fn localized_label_is_set_on_spawn_and_can_be_changed() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let jug = spawn_at(&mut world, "Jug", grid, 1, 1);
    assert_eq!(
        label_text(&world, jug).as_deref(),
        Some("reagent-name-aluminium")
    );
    // Этикетка — приписка к имени.
    assert_eq!(world.entity_name(jug), "comp-label-format");
    label(&mut world, jug, Some("вода"));
    assert_eq!(label_text(&world, jug).as_deref(), Some("вода"));
    label(&mut world, jug, Some(""));
    assert_eq!(label_text(&world, jug), None);
    assert_eq!(world.entity_name(jug), "jug", "имя вернулось");
    assert!(!remove_label(&mut world, jug));
}

#[test]
fn hand_labeler_applies_its_trimmed_text_and_removes_with_blank() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "Human", grid, 1, 1);
    let labeler = spawn_at(&mut world, "Labeler", grid, 1, 1);
    let jug = spawn_at(&mut world, "Jug", grid, 1, 1);
    world.raise(
        labeler,
        &mut BoundUiMessage {
            entity: labeler,
            key: HAND_LABELER_UI_KEY.into(),
            actor: user,
            message: HandLabelerLabelChanged {
                label: "  кислота  ".into(),
            },
        },
    );
    assert_eq!(
        world.get::<HandLabeler>(labeler).unwrap().assigned_label,
        "кисло"
    );
    let mut event = AfterInteract {
        user,
        used: labeler,
        target: Some(jug),
        click: world.map_coordinates(jug).unwrap(),
        can_reach: true,
        handled: false,
    };
    world.raise(labeler, &mut event);
    assert_eq!(label_text(&world, jug).as_deref(), Some("кисло"));
    world
        .get_mut::<HandLabeler>(labeler)
        .unwrap()
        .assigned_label
        .clear();
    world.raise(labeler, &mut event);
    assert!(!has_label(&world, jug));
}

#[test]
fn paper_label_slot_shows_the_note_when_examined() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let crate_entity = spawn_at(&mut world, "Crate", grid, 1, 1);
    let note = spawn_at(&mut world, "Note", grid, 1, 1);
    assert!(crate::item_slots::insert(
        &mut world,
        crate_entity,
        PAPER_LABEL_SLOT,
        note
    ));
    assert_eq!(
        world.appearance(crate_entity, HAS_LABEL),
        Some(&astrocore_net::AppearanceValue::Bool(true))
    );
    let total = crate::examine::examine_text(&mut world, crate_entity, crate_entity);
    assert!(
        total.iter().any(|l| l == "comp-paper-label-has-label"),
        "{total:?}"
    );
    assert!(total.iter().any(|l| l == "hello"));
}
