use astrocore_ecs::EventWorldExt;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::*;
use crate::game_ticker::RoundStarting;
use crate::objectives::ObjectivesTextPrepend;
use crate::roles::{RoleBriefing, TraitorRole, mind_has_role};
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: localizedDataset
  id: Adjectives
  values:
    prefix: adjectives-dataset-
    count: 5
- type: localizedDataset
  id: Verbs
  values:
    prefix: verbs-dataset-
    count: 5
- type: localizedDataset
  id: TraitorCorporations
  values:
    prefix: traitor-corporations-dataset-
    count: 2
- type: codewordGenerator
  id: TraitorCodewordGenerator
  words: [ Adjectives, Verbs ]
  amount: 4
- type: codewordFaction
  id: Traitor
  generator: TraitorCodewordGenerator
- type: entity
  id: MindRoleTraitor
  components:
  - type: TraitorRole
  - type: MindRole
    antag: true
    roleType: SoloAntagonist
- type: roleType
  id: Neutral
- type: roleType
  id: SoloAntagonist
- type: entity
  id: Human
  components:
  - type: MobState
  - type: HumanoidProfile
  - type: MindContainer
  - type: Hands
    startingHands:
      hand_right:
        location: Right
- type: currency
  id: Telecrystal
- type: entity
  id: StorePresetRemoteUplink
  components:
  - type: Store
    currencyWhitelist: [ Telecrystal ]
  - type: RingerAccessUplink
- type: entity
  id: TestPDA
  components:
  - type: Item
  - type: Pda
  - type: Ringer
  - type: RingerUplink
  - type: RemoteStore
- type: entity
  id: TestTraitorRule
  components:
  - type: GameRule
  - type: TraitorRule
- type: entity
  id: TestCodePaper
  components:
  - type: Paper
  - type: TraitorCodePaper
- type: entity
  id: TestLimitedObjective
  components:
  - type: Objective
    difficulty: 1
  - type: ObjectiveLimit
    limit: 1
  - type: FreeObjective
"#;

fn traitor_body(world: &mut World, grid: Entity, x: i32) -> (Entity, Entity) {
    let body = spawn_at(world, "Human", grid, x, 1);
    let mind = crate::mind::create_mind(world, None, Some("Agent"));
    crate::mind::transfer_to(world, mind, Some(body), false, false);
    crate::roles::mind_add_role(world, mind, "MindRoleTraitor", true);
    (body, mind)
}

#[test]
fn make_traitor_gives_briefing_and_codewords() {
    let mut world = world_with(PROTOTYPES);
    world.raise_broadcast(&mut RoundStarting { round_id: 1 });
    let grid = station(&mut world);
    let (body, mind) = traitor_body(&mut world, grid, 1);
    let rule = crate::game_ticker::add_game_rule(&mut world, "TestTraitorRule", true).unwrap();
    assert!(make_traitor(&mut world, body, rule));
    assert_eq!(
        world.get::<TraitorRule>(rule).unwrap().traitor_minds,
        vec![mind]
    );
    let role = mind_has_role::<TraitorRole>(&world, mind).unwrap();
    // Брифинг роли — короткий с кодовыми словами (без аплинка).
    let briefing = world.get::<RoleBriefing>(role).unwrap().briefing.clone();
    assert!(
        briefing.starts_with("traitor-role-codewords-short"),
        "{briefing}"
    );
    let words = crate::codewords::mind_codewords(&world, mind);
    assert_eq!(words.len(), 1);
    assert_eq!(words[0].codewords.len(), 4);
    assert_eq!(words[0].color, rule::TRAITOR_CODEWORD_COLOR);
    // Итоги начинаются с кодовых слов.
    let mut prepend = ObjectivesTextPrepend::default();
    world.raise(rule, &mut prepend);
    assert!(prepend.text.contains("traitor-round-end-codewords"));
}

#[test]
fn objective_limit_counts_other_traitors() {
    let mut world = world_with(PROTOTYPES);
    world.raise_broadcast(&mut RoundStarting { round_id: 1 });
    let grid = station(&mut world);
    let rule = crate::game_ticker::add_game_rule(&mut world, "TestTraitorRule", true).unwrap();
    let (first_body, first) = traitor_body(&mut world, grid, 1);
    let (second_body, second) = traitor_body(&mut world, grid, 2);
    make_traitor(&mut world, first_body, rule);
    make_traitor(&mut world, second_body, rule);
    assert!(crate::objectives::try_add_objective(
        &mut world,
        first,
        "TestLimitedObjective"
    ));
    // Предел 1: у другого предателя уже есть — второму не дать.
    assert!(!crate::objectives::try_add_objective(
        &mut world,
        second,
        "TestLimitedObjective"
    ));
}

#[test]
fn code_paper_shows_one_codeword_or_fakes() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    // До раунда слов нет — поддельное, одно слово из четырёх.
    let fake = spawn_at(&mut world, "TestCodePaper", grid, 1, 1);
    let content = world
        .get::<crate::paper::Paper>(fake)
        .unwrap()
        .content
        .clone();
    assert!(
        content.starts_with("traitor-codes-message-plural"),
        "{content}"
    );
    assert_eq!(content.lines().count(), 2);
    world.raise_broadcast(&mut RoundStarting { round_id: 1 });
    let words = crate::codewords::get_codewords(&mut world, "Traitor");
    let real = spawn_at(&mut world, "TestCodePaper", grid, 2, 1);
    let content = world
        .get::<crate::paper::Paper>(real)
        .unwrap()
        .content
        .clone();
    // Как в SS14: счётчик дошёл до двух, подпись во множественном.
    assert!(
        content.starts_with("traitor-codes-message-plural"),
        "{content}"
    );
    assert!(words.iter().any(|w| content.contains(w.as_str())));
}

#[test]
fn traitor_with_pda_gets_uplink_code_in_briefing() {
    use crate::hands::HandsWorldExt;
    let mut world = world_with(PROTOTYPES);
    world.raise_broadcast(&mut RoundStarting { round_id: 1 });
    let grid = station(&mut world);
    let (body, mind) = traitor_body(&mut world, grid, 1);
    let pda = spawn_at(&mut world, "TestPDA", grid, 1, 1);
    assert!(world.try_pickup_any_hand(body, pda, false));
    let rule = crate::game_ticker::add_game_rule(&mut world, "TestTraitorRule", true).unwrap();
    assert!(make_traitor(&mut world, body, rule));
    let role = mind_has_role::<TraitorRole>(&world, mind).unwrap();
    let briefing = world.get::<RoleBriefing>(role).unwrap().briefing.clone();
    assert!(
        briefing.contains("traitor-role-uplink-code-short"),
        "{briefing}"
    );
    let store = world
        .query::<(Entity, &crate::store::Store)>()
        .iter(&world)
        .find(|(_, s)| s.account_owner == Some(mind))
        .map(|(e, _)| e)
        .unwrap();
    let balance = world.get::<crate::store::Store>(store).unwrap().balance["Telecrystal"];
    assert_eq!(balance, crate::fixed_point::FixedPoint2::new(20));
}
