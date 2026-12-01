use astrocore_ecs::EventWorldExt;

use super::*;
use crate::game_ticker::{ActiveGameRule, GameRule, RoundEndTextAppend};
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: objectiveIssuer
  id: TheSyndicate
  name: objective-issuer-syndicate
- type: job
  id: Passenger
  name: job-name-passenger
- type: job
  id: Captain
  name: job-name-captain
- type: department
  id: Civilian
  name: department-Civilian
  roles: [ Passenger ]
- type: entity
  id: MindRoleJob
  components:
  - type: JobRole
  - type: MindRole
- type: entity
  id: Human
  components:
  - type: MobState
  - type: HumanoidProfile
  - type: MindContainer
- type: entity
  id: BaseObjective
  abstract: true
  components:
  - type: Objective
    difficulty: 1
    issuer: TheSyndicate
    icon:
      sprite: Objects/Misc/bureaucracy.rsi
      state: folder-white
- type: entity
  parent: BaseObjective
  id: SurviveObjective
  name: Survive
  components:
  - type: SurviveCondition
- type: entity
  parent: BaseObjective
  id: DieObjective
  name: Die
  components:
  - type: DieCondition
- type: entity
  parent: BaseObjective
  id: FreeObjective
  name: Free
  components:
  - type: FreeObjective
- type: entity
  parent: BaseObjective
  id: HardObjective
  components:
  - type: Objective
    difficulty: 5
  - type: FreeObjective
- type: entity
  parent: BaseObjective
  id: NoCaptainObjective
  components:
  - type: NotJobRequirement
    jobs: [ Captain ]
  - type: FreeObjective
- type: entity
  parent: BaseObjective
  id: PairObjective
  components:
  - type: MultipleAntagsRequirement
    antags: [ Changeling, SpaceChangeling ]
  - type: FreeObjective
- type: entity
  parent: BaseObjective
  id: NumberedObjective
  components:
  - type: NumberObjective
    min: 3
    max: 3
    title: objective-number-title
  - type: FreeObjective
- type: entity
  parent: BaseObjective
  id: KillRandomObjective
  components:
  - type: Objective
    unique: false
  - type: TargetObjective
    title: objective-condition-kill-person-title
  - type: PickRandomPerson
    conditions:
    - !type:ObjectiveTargetCondition
      inverted: true
      whitelist:
        components:
        - KillPersonCondition
  - type: KillPersonCondition
    requireDead: true
- type: weightedRandom
  id: TestGroups
  weights:
    TestHard: 1
    TestEasy: 1
- type: weightedRandom
  id: TestHard
  weights:
    HardObjective: 1
- type: weightedRandom
  id: TestEasy
  weights:
    FreeObjective: 1
"#;

fn person(world: &mut World, grid: Entity, x: i32, name: &str) -> (Entity, Entity) {
    let body = spawn_at(world, "Human", grid, x, 1);
    let mind = crate::mind::create_mind(world, None, Some(name));
    crate::mind::transfer_to(world, mind, Some(body), false, false);
    (body, mind)
}

#[test]
fn objectives_are_created_checked_and_scored() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let (body, mind) = person(&mut world, grid, 1, "Urist");
    assert!(try_add_objective(&mut world, mind, "SurviveObjective"));
    // Единственная цель не повторяется.
    assert!(!try_add_objective(&mut world, mind, "SurviveObjective"));
    assert!(try_add_objective(&mut world, mind, "DieObjective"));
    let survive = find_objective(&world, mind, "SurviveObjective").unwrap();
    let die = find_objective(&world, mind, "DieObjective").unwrap();
    assert!(is_completed(&mut world, survive, mind));
    assert!(!is_completed(&mut world, die, mind));
    let info = get_info(&mut world, survive, mind).unwrap();
    assert_eq!(info.title, "Survive");
    // Смерть меняет обе.
    world.entity_mut(body).insert(crate::mind::IsDeadIc {});
    assert!(!is_completed(&mut world, survive, mind));
    assert!(is_completed(&mut world, die, mind));
    // Удаление по номеру.
    assert!(try_remove_objective(&mut world, mind, 0));
    assert!(find_objective(&world, mind, "SurviveObjective").is_none());
    assert!(!world.entities().contains(survive));
}

#[test]
fn requirements_and_numbers() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let (_, mind) = person(&mut world, grid, 1, "Urist");
    crate::roles::mind_add_job_role(&mut world, mind, true, Some("Captain"));
    assert!(!try_add_objective(&mut world, mind, "NoCaptainObjective"));
    crate::roles::mind_add_job_role(&mut world, mind, true, Some("Passenger"));
    assert!(try_add_objective(&mut world, mind, "NoCaptainObjective"));
    assert!(try_add_objective(&mut world, mind, "NumberedObjective"));
    let numbered = find_objective(&world, mind, "NumberedObjective").unwrap();
    assert_eq!(number_target(&world, numbered), 3);
}

#[test]
fn random_objective_respects_difficulty() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let (_, mind) = person(&mut world, grid, 1, "Urist");
    for _ in 0..5 {
        let objective = get_random_objective(&mut world, mind, "TestGroups", 2.0).unwrap();
        assert_eq!(
            prototype_of(&world, objective).as_deref(),
            Some("FreeObjective")
        );
        world.delete_entity(objective);
    }
    assert!(get_random_objective(&mut world, mind, "TestGroups", 0.5).is_none());
}

#[test]
fn kill_objective_picks_a_living_target_once() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let (_, killer) = person(&mut world, grid, 1, "Killer");
    let (victim_body, victim) = person(&mut world, grid, 2, "Victim");
    crate::roles::mind_add_job_role(&mut world, victim, true, Some("Passenger"));
    assert!(try_add_objective(&mut world, killer, "KillRandomObjective"));
    let kill = objective_with::<KillPersonCondition>(&world, killer).unwrap();
    assert_eq!(target_of(&world, kill), Some(victim));
    assert_eq!(get_progress(&mut world, kill, killer), Some(0.0));
    // Второй цели на того же человека не будет — других живых нет.
    assert!(!try_add_objective(
        &mut world,
        killer,
        "KillRandomObjective"
    ));
    world
        .entity_mut(victim_body)
        .insert(crate::mind::IsDeadIc {});
    assert_eq!(get_progress(&mut world, kill, killer), Some(1.0));
    // Отдел цели — по должности.
    assert_eq!(
        job_department(&world, "Passenger").as_deref(),
        Some("department-Civilian")
    );
}

#[derive(bevy_ecs::component::Component)]
struct TestRule(Entity);

#[test]
fn round_end_lists_agents_of_active_rules() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let (_, mind) = person(&mut world, grid, 1, "Urist");
    assert!(try_add_objective(&mut world, mind, "FreeObjective"));
    let rule = world
        .spawn((GameRule::default(), ActiveGameRule, TestRule(mind)))
        .id();
    world.subscribe::<TestRule, ObjectivesTextGetInfo>(|world, rule, event| {
        let mind = world.get::<TestRule>(rule).unwrap().0;
        event.minds.push((mind, "Urist".into()));
        event.agent_name = "agent".into();
    });
    let _ = rule;
    let mut append = RoundEndTextAppend::default();
    world.raise_broadcast(&mut append);
    assert!(
        append.text.contains("objectives-round-end-result"),
        "{}",
        append.text
    );
    assert!(
        append.text.contains("objectives-with-objectives"),
        "{}",
        append.text
    );
    assert!(
        append.text.contains("objectives-objective-success"),
        "{}",
        append.text
    );
}

#[test]
fn multiple_antags_requirement_counts_assigned_across_rules() {
    use crate::antag_selection::AntagSelection;
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let (_, mind) = person(&mut world, grid, 1, "Urist");
    world.spawn(AntagSelection {
        assigned_minds: vec![("Changeling".into(), vec![(mind, "Urist".into())])],
        ..AntagSelection::default()
    });
    // Один генокрад (он сам) — мало.
    assert!(!try_add_objective(&mut world, mind, "PairObjective"));
    let (_, other) = person(&mut world, grid, 2, "Other");
    world.spawn(AntagSelection {
        assigned_minds: vec![("SpaceChangeling".into(), vec![(other, "Other".into())])],
        ..AntagSelection::default()
    });
    assert!(try_add_objective(&mut world, mind, "PairObjective"));
}
