use astrocore_ecs::{EventWorldExt, MetaData};
use astrocore_map::TransformWorldExt;

use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: species
  id: Human
  name: species-name-human
  prototype: MobHuman
- type: entity
  id: MobHuman
  name: urist
  components:
  - type: HumanoidProfile
  - type: Dna
- type: cloningSettings
  id: Body
  components:
  - Dna
- type: cloningSettings
  id: Pod
  parent: [ Body ]
  forceCloning: false
  copyEquipment: null
  copyInternalStorage: false
- type: entity
  id: Bolts
  components:
  - type: Item
  - type: Stack
    stackType: Bolts
    count: 1
- type: stack
  id: Bolts
  spawn: Bolts
  maxCount: 30
- type: entity
  id: Jug
  components:
  - type: Item
  - type: Label
"#;

#[test]
fn clone_gets_species_body_components_and_name() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let original = spawn_at(&mut world, "MobHuman", grid, 2, 2);
    world.get_mut::<MetaData>(original).unwrap().name = Some("Joe Doe".into());
    world
        .get_mut::<crate::forensics::Dna>(original)
        .unwrap()
        .dna = Some("ACGT".into());
    let options = options(&world, "Pod").unwrap();
    assert!(!options.force_cloning);
    assert_eq!(options.copy_equipment, None);
    let at = world.map_coordinates(original);
    let clone = try_cloning(&mut world, original, at, "Pod").unwrap();
    assert_ne!(clone, original);
    assert_eq!(
        world.get::<MetaData>(clone).unwrap().prototype.as_deref(),
        Some("MobHuman")
    );
    assert_eq!(world.entity_name(clone), "Joe Doe");
    assert_eq!(
        crate::forensics::dna(&world, clone).as_deref(),
        Some("ACGT")
    );
}

#[test]
fn original_can_refuse_unless_forced() {
    let mut world = world_with(PROTOTYPES);
    world.subscribe::<HumanoidProfile, CloningAttempt>(|_, _, event| event.cancelled = true);
    let grid = station(&mut world);
    let original = spawn_at(&mut world, "MobHuman", grid, 2, 2);
    let at = world.map_coordinates(original);
    assert!(try_cloning(&mut world, original, at, "Pod").is_none());
    // «Body» клонирует принудительно.
    assert!(try_cloning(&mut world, original, at, "Body").is_some());
}

#[test]
fn copied_items_keep_stack_size_and_label() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let bolts = spawn_at(&mut world, "Bolts", grid, 2, 2);
    world.set_stack_count(bolts, 7);
    let jug = spawn_at(&mut world, "Jug", grid, 2, 2);
    crate::labels::label(&mut world, jug, Some("water"));
    let at = world.coordinates(bolts).unwrap();
    let copy = copy_item(&mut world, bolts, at, None, None).unwrap();
    assert_eq!(world.stack_count(copy), 7);
    let copy = copy_item(&mut world, jug, at, None, None).unwrap();
    assert_eq!(
        world
            .get::<crate::labels::Label>(copy)
            .unwrap()
            .current_label
            .as_deref(),
        Some("water")
    );
    // Чёрный список не даёт копировать.
    let blacklist = EntityWhitelist {
        components: Some(vec!["Label".into()]),
        ..EntityWhitelist::default()
    };
    assert!(copy_item(&mut world, jug, at, None, Some(&blacklist)).is_none());
}
