use astrocore_ecs::EventWorldExt;
use astrocore_net::{NetUserId, PlayerConnected, Session};

use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: job
  id: Passenger
  name: job-name-passenger
- type: job
  id: Captain
  name: job-name-captain
- type: antag
  id: Traitor
  name: roles-antag-syndicate-agent-name
  antagonist: true
  objective: roles-antag-syndicate-agent-objective
- type: antagSpecifier
  abstract: true
  id: CommandBlacklistedAntag
  jobBlacklist:
  - Captain
- type: antagSpecifier
  parent: CommandBlacklistedAntag
  id: Traitor
  prefRoles:
  - Traitor
  jobBlacklist:
  - HeadOfSecurity
  blacklist:
    components:
    - AntagImmune
  mindRoles:
  - MindRoleTraitor
  briefing:
    text: traitor-briefing
- type: entity
  id: MindRoleJob
  components:
  - type: JobRole
  - type: MindRole
- type: entity
  id: MindRoleTraitor
  components:
  - type: TraitorRole
  - type: MindRole
    antag: true
    antagPrototype: Traitor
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
- type: entity
  id: FreeObjective
  name: Free
  components:
  - type: Objective
    difficulty: 1
    icon:
      sprite: Objects/Misc/bureaucracy.rsi
      state: folder-white
  - type: FreeObjective
- type: entity
  id: TraitorTestRule
  components:
  - type: GameRule
  - type: AntagSelection
    agentName: traitor-round-end-agent-name
    antags:
    - !type:FixedAntagCount
      proto: Traitor
  - type: AntagObjectives
    objectives:
    - FreeObjective
"#;

/// Игрок с телом и разумом; `traitor` — хочет быть предателем.
fn player(world: &mut World, grid: Entity, n: u8, traitor: bool) -> (Entity, Entity) {
    let user = NetUserId(uuid::Uuid::from_bytes([n; 16]));
    let body = spawn_at(world, "Human", grid, i32::from(n), 1);
    let session = world
        .spawn(Session {
            conn: astrocore_net::ConnId(u64::from(n)),
            user_id: user,
            name: format!("Player{n}"),
            attached: Some(body),
            last_input: 0,
            sync: Default::default(),
        })
        .id();
    world.raise_broadcast(&mut PlayerConnected { session });
    let mut profile = crate::game_ticker::player_profile(world, user);
    if traitor {
        profile.antag_preferences.insert("Traitor".into());
    }
    crate::preferences::set_profile(world, user, 0, &profile);
    let mind = crate::mind::create_mind(world, Some(user), Some("Urist"));
    crate::mind::transfer_to(world, mind, Some(body), false, false);
    crate::roles::mind_add_job_role(world, mind, true, Some("Passenger"));
    if let Some(mut s) = world.get_mut::<Session>(session) {
        s.attached = Some(body);
    }
    (session, mind)
}

#[test]
fn specifier_inherits_pushed_fields() {
    let world = world_with(PROTOTYPES);
    let def = antag_specifier(&world, "Traitor").unwrap();
    assert_eq!(def.pref_roles, vec!["Traitor".to_owned()]);
    let blacklist = def.job_blacklist.clone().unwrap();
    assert!(blacklist.contains("Captain") && blacklist.contains("HeadOfSecurity"));
    assert_eq!(def.mind_roles, vec!["MindRoleTraitor".to_owned()]);
    assert!(def.pick_player);
    assert_eq!(def.multi_antag_setting, AntagAcceptability::None);
}

#[test]
fn count_selectors() {
    let fixed = AntagCountSelector {
        proto: "A".into(),
        player_ratio: 10,
        kind: AntagCountKind::Fixed(2),
    };
    let linear = AntagCountSelector {
        proto: "B".into(),
        player_ratio: 10,
        kind: AntagCountKind::Linear { min: 1, max: 3 },
    };
    // Следующее описание считается от оставшихся игроков.
    let mut running = 0;
    assert_eq!(target_count(&fixed, 35, &mut running), 2);
    assert_eq!(running, 20);
    assert_eq!(target_count(&linear, 35, &mut running), 1);
    let mut running = 0;
    assert_eq!(target_count(&linear, 80, &mut running), 3);
    assert_eq!(target_count(&linear, 5, &mut 0), 1);
}

#[test]
fn rule_picks_willing_players_and_gives_roles_and_objectives() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let (_, willing_mind) = player(&mut world, grid, 1, true);
    let (unwilling, unwilling_mind) = player(&mut world, grid, 2, false);
    let rule = crate::game_ticker::add_game_rule(&mut world, "TraitorTestRule", true).unwrap();
    let players = active_players(&mut world);
    assert_eq!(players.len(), 2);
    assign_antags(&mut world, rule, players);
    assert!(roles::mind_has_role::<roles::TraitorRole>(&world, willing_mind).is_some());
    assert!(roles::mind_is_antagonist(&world, Some(willing_mind)));
    assert!(!roles::mind_is_antagonist(&world, Some(unwilling_mind)));
    assert_eq!(assigned_antag_count(&world, rule, "Traitor"), 1);
    assert!(all_antags_assigned(&world, rule, "Traitor", 2));
    assert!(crate::objectives::find_objective(&world, willing_mind, "FreeObjective").is_some());
    // Уже антагонист не выбирается вторым правилом; без настройки — тоже.
    assert!(!try_make_antag(
        &mut world, rule, "Traitor", unwilling, true
    ));
    // Итоги: агенты правила.
    let mut info = ObjectivesTextGetInfo::default();
    world.raise(rule, &mut info);
    assert_eq!(info.minds.len(), 1);
    assert_eq!(info.agent_name, "traitor-round-end-agent-name");
}

#[test]
fn job_restrictions_and_immunity() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let (session, mind) = player(&mut world, grid, 1, true);
    let rule = crate::game_ticker::add_game_rule(&mut world, "TraitorTestRule", true).unwrap();
    let def = antag_specifier(&world, "Traitor").unwrap();
    // Капитан не может быть предателем.
    crate::roles::mind_add_job_role(&mut world, mind, true, Some("Captain"));
    assert!(!can_be_antag(&mut world, session, rule, &def, true));
    crate::roles::mind_add_job_role(&mut world, mind, true, Some("Passenger"));
    assert!(can_be_antag(&mut world, session, rule, &def, true));
    // Неуязвимое тело — тоже.
    let body = world.get::<Session>(session).unwrap().attached.unwrap();
    world.entity_mut(body).insert(AntagImmune {});
    assert!(!can_be_antag(&mut world, session, rule, &def, true));
    // Предвыбранный получает ограничения должностей.
    pre_select_session(&mut world, rule, "Traitor", session);
    let user = world.get::<Session>(session).unwrap().user_id;
    let jobs = antag_jobs(&mut world);
    let (_, blacklist) = jobs.get(&user).unwrap();
    assert!(blacklist.as_ref().unwrap().contains("Captain"));
}
