use super::*;
use crate::testing::world_with;

const PROTOTYPES: &str = r#"
- type: localizedDataset
  id: Adjectives
  values:
    prefix: adjectives-dataset-
    count: 3
- type: localizedDataset
  id: Verbs
  values:
    prefix: verbs-dataset-
    count: 2
- type: codewordGenerator
  id: TraitorCodewordGenerator
  words:
  - Adjectives
  - Verbs
  amount: 4
- type: codewordFaction
  id: Traitor
  generator: TraitorCodewordGenerator
"#;

#[test]
fn codewords_are_generated_once_per_round_without_repeats() {
    let mut world = world_with(PROTOTYPES);
    // Без менеджера (раунд не начат) слов нет.
    assert!(get_codewords(&mut world, "Traitor").is_empty());
    world.raise_broadcast(&mut RoundStarting { round_id: 1 });
    let words = get_codewords(&mut world, "Traitor");
    assert_eq!(words.len(), 4);
    let mut unique = words.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), 4);
    // Второй запрос — тот же набор.
    assert_eq!(get_codewords(&mut world, "Traitor"), words);
    // Больше слов, чем в наборах, не бывает.
    assert_eq!(dataset_keys(&world, "Verbs").len(), 2);
}

#[test]
fn own_codewords_are_colored_in_chat_outside_tags() {
    let mut world = world_with(PROTOTYPES);
    let role = world.spawn_uninitialized();
    set_role_codewords(&mut world, role, vec!["Red Apple".into()], "#cc3b3b");
    assert_eq!(
        color_codewords(
            &mut world,
            "[Name]red apple[/Name] says, \"a red APPLE [color=red apple]\""
        ),
        "[Name][color=#CC3B3BFF]red apple[/color][/Name] says, \"a [color=#CC3B3BFF]red APPLE[/color] [color=red apple]\""
    );
}
