use astrocore_ecs::LifecycleWorldExt;

use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: nameIdentifierGroup
  id: Monkey
  format: name-identifier-format-monkey
  minValue: 1
  maxValue: 3
- type: nameIdentifierGroup
  id: Words
  fullName: true
  identifierDataset: Names
- type: localizedDataset
  id: Names
  values:
    prefix: names-dataset-
    count: 2
- type: entity
  id: MonkeyMob
  name: monkey
  components:
  - type: NameIdentifier
    group: Monkey
- type: entity
  id: Named
  name: thing
  components:
  - type: NameIdentifier
    group: Words
"#;

fn identifier(world: &World, entity: Entity) -> NameIdentifier {
    world.get::<NameIdentifier>(entity).unwrap().clone()
}

#[test]
fn group_hands_out_each_number_once_and_takes_it_back() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let monkeys: Vec<Entity> = (0..3)
        .map(|_| spawn_at(&mut world, "MonkeyMob", grid, 1, 1))
        .collect();
    let mut numbers: Vec<i32> = monkeys
        .iter()
        .map(|m| identifier(&world, *m).identifier)
        .collect();
    numbers.sort();
    assert_eq!(numbers, [1, 2, 3]);
    let first = identifier(&world, monkeys[0]);
    assert_eq!(first.full_identifier, "name-identifier-format-monkey");
    // Приписка к имени: формат «добавить в конец».
    assert_eq!(
        astrocore_loc::EntityNameWorldExt::entity_name(&world, monkeys[0]),
        "name-identifier-format-append"
    );
    // Номера кончились.
    let extra = spawn_at(&mut world, "MonkeyMob", grid, 1, 1);
    assert_eq!(identifier(&world, extra).identifier, -1);
    assert_eq!(generate_unique_name_modifier(&mut world, "Monkey").1, -1);
    // Удалённый возвращает номер.
    world.delete_entity(monkeys[0]);
    assert_eq!(
        generate_unique_name_modifier(&mut world, "Monkey").1,
        first.identifier
    );
    assert_eq!(generate_unique_name_modifier(&mut world, "Nothing").1, -1);
}

#[test]
fn dataset_groups_use_words_and_restart_refills() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let named = spawn_at(&mut world, "Named", grid, 1, 1);
    let component = identifier(&world, named);
    assert!(component.full_identifier.starts_with("names-dataset-"));
    assert!((1..=2).contains(&component.identifier));
    assert_ne!(generate_unique_name_modifier(&mut world, "Words").1, -1);
    assert_eq!(generate_unique_name_modifier(&mut world, "Words").1, -1);
    world.raise_broadcast(&mut crate::game_ticker::RoundRestartCleanup);
    assert_ne!(generate_unique_name_modifier(&mut world, "Words").1, -1);
}
