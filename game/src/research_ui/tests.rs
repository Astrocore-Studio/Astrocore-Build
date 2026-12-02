use super::*;
use crate::sprite_specifier::SpriteSpecifier;

const PROTOTYPES: &str = r##"
- type: techDiscipline
  id: Industrial
  name: Industrial
  color: "#eeac34"
  icon:
    sprite: Interface/Misc/research_disciplines.rsi
    state: industrial
  tierPrerequisites:
    1: 0
    2: 0.5
- type: technology
  id: Mining
  name: Mining
  discipline: Industrial
  tier: 1
  cost: 1000
  recipeUnlocks: [ Drill ]
- type: technology
  id: DeepMining
  name: DeepMining
  discipline: Industrial
  tier: 2
- type: latheRecipe
  id: Drill
  name: drill
"##;

#[test]
fn tiers_servers_and_colors_for_windows() {
    let world = crate::testing::world_with(PROTOTYPES);
    let mut database = TechnologyDatabase {
        supported_disciplines: vec!["Industrial".into()],
        ..TechnologyDatabase::default()
    };
    assert_eq!(
        tier_lines(&world, &database),
        [(
            Some(SpriteSpecifier::Rsi {
                sprite: "Interface/Misc/research_disciplines.rsi".into(),
                state: "industrial".into()
            }),
            "research-console-tier-info-small".to_owned()
        )]
    );
    database.unlocked_technologies.push("Mining".into());
    let protos = research_prototypes_of(&world);
    let mining = protos.by_id.get("Mining").unwrap();
    // Описание: уровень, цена, заголовок и рецепт.
    let description = technology_description(&world, mining, true, true, false);
    assert_eq!(description.len(), 4);
    assert_eq!(
        parse_color("#eeac34"),
        Some(Color::srgb_u8(0xee, 0xac, 0x34))
    );
    assert_eq!(parse_color("bad"), None);
    let state = ResearchClientState {
        server_count: 2,
        server_names: vec!["A".into(), "B".into()],
        server_ids: vec![1, 2],
        selected_server_id: 2,
    };
    let entries = server_entries(&world, &state);
    assert_eq!(entries.len(), 2);
    assert_eq!((entries[0].1, entries[0].2), (1, false));
    assert_eq!((entries[1].1, entries[1].2), (2, true));
}
