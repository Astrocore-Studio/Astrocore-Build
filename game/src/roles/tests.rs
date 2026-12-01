use super::*;
use crate::testing::world_with;

const PROTOTYPES: &str = r#"
- type: roleType
  id: Neutral
  name: role-type-crew-aligned-name
- type: roleType
  id: SoloAntagonist
  name: role-type-solo-antagonist-name
  color: '#d82000'
- type: job
  id: Passenger
  name: job-name-passenger
  supervisors: job-supervisors-hop
- type: antag
  id: Traitor
  name: roles-antag-syndicate-agent-name
  antagonist: true
  objective: roles-antag-syndicate-agent-objective
  tags:
  - OnStation
  - Roundstart
- type: entity
  id: BaseMindRole
  abstract: true
  components:
  - type: MindRole
- type: entity
  parent: BaseMindRole
  id: MindRoleJob
  name: Job Role
  components:
  - type: JobRole
- type: entity
  parent: BaseMindRole
  id: MindRoleObserver
  components:
  - type: ObserverRole
  - type: MindRole
    sortWeight: -10
- type: entity
  parent: BaseMindRole
  id: MindRoleTraitor
  name: Traitor Role
  components:
  - type: MindRole
    antag: true
    antagPrototype: Traitor
    roleType: SoloAntagonist
    subtype: role-subtype-traitor
  - type: TraitorRole
  - type: RoleBriefing
    briefing: traitor-briefing
"#;

fn mind(world: &mut World) -> Entity {
    crate::mind::create_mind(world, None, Some("Urist"))
}

#[test]
fn job_role_is_added_once_and_renamed() {
    let mut world = world_with(PROTOTYPES);
    let m = mind(&mut world);
    mind_add_job_role(&mut world, m, true, Some("Passenger"));
    assert_eq!(
        mind_try_get_job_id(&world, Some(m)).as_deref(),
        Some("Passenger")
    );
    assert!(mind_has_job_with_id(&world, Some(m), &["Passenger"]));
    assert!(mind_try_get_job_name(&world, Some(m)).is_some());
    // Вторая должность меняет прототип, а не добавляет роль.
    mind_add_job_role(&mut world, m, true, Some("Captain"));
    assert_eq!(world.get::<Mind>(m).unwrap().roles.len(), 1);
    assert_eq!(
        mind_try_get_job_id(&world, Some(m)).as_deref(),
        Some("Captain")
    );
    // Без должности — «неизвестно».
    let other = mind(&mut world);
    assert!(mind_try_get_job_name(&world, Some(other)).is_none());
    assert!(!job_name_or_unknown(&world, Some(other)).is_empty());
}

#[test]
fn antag_role_sets_role_type_and_is_removed_by_marker() {
    let mut world = world_with(PROTOTYPES);
    let m = mind(&mut world);
    mind_add_job_role(&mut world, m, true, Some("Passenger"));
    assert_eq!(world.get::<Mind>(m).unwrap().role_type, NEUTRAL);
    assert!(!mind_is_antagonist(&world, Some(m)));
    mind_add_role(&mut world, m, "MindRoleTraitor", true);
    let state = world.get::<Mind>(m).unwrap().clone();
    assert_eq!(state.role_type, "SoloAntagonist");
    assert_eq!(state.subtype.as_deref(), Some("role-subtype-traitor"));
    assert!(mind_is_antagonist(&world, Some(m)));
    assert!(!mind_is_exclusive_antagonist(&world, Some(m)));
    let traitor = mind_has_role::<TraitorRole>(&world, m).unwrap();
    assert!(world.get::<RoleBriefing>(traitor).is_some());
    assert_eq!(
        try_get_all_antag_tags(&world, m),
        Some(vec!["OnStation".to_owned(), "Roundstart".to_owned()])
    );
    // Сведения: должность и антагонист.
    let info = mind_get_all_role_info(&world, m);
    assert_eq!(info.len(), 2);
    assert!(
        info.iter()
            .any(|r| r.antagonist && r.prototype == "Traitor")
    );
    // Брифинг собирается со всех ролей.
    assert_eq!(
        mind_get_briefing(&mut world, Some(m)).as_deref(),
        Some("traitor-briefing")
    );
    // Удаление по маркеру — тип снова нейтральный, сущность роли удалена.
    assert!(mind_remove_role::<TraitorRole>(&mut world, m));
    assert!(!world.entities().contains(traitor));
    assert_eq!(world.get::<Mind>(m).unwrap().role_type, NEUTRAL);
    assert!(!mind_is_antagonist(&world, Some(m)));
    assert!(!mind_remove_role::<TraitorRole>(&mut world, m));
    // По прототипу.
    mind_add_role(&mut world, m, MIND_ROLE_OBSERVER, true);
    assert!(mind_has_role::<ObserverRole>(&world, m).is_some());
    assert!(mind_remove_role_prototype(
        &mut world,
        m,
        MIND_ROLE_OBSERVER
    ));
    assert!(mind_has_role::<ObserverRole>(&world, m).is_none());
}

#[test]
fn deleting_the_mind_deletes_its_roles() {
    let mut world = world_with(PROTOTYPES);
    let m = mind(&mut world);
    mind_add_role(&mut world, m, "MindRoleTraitor", true);
    let role = mind_has_role::<TraitorRole>(&world, m).unwrap();
    world.delete_entity(m);
    assert!(!world.entities().contains(role));
}

#[test]
fn secondary_departments_prefer_command_for_heads() {
    let world = crate::testing::world_with(
        r#"
- type: department
  id: Command
  primary: false
  roles: [ Captain, ResearchDirector ]
- type: department
  id: Science
  roles: [ ResearchDirector, Scientist ]
"#,
    );
    assert_eq!(
        secondary_departments_or_fallback(&world, "ResearchDirector"),
        vec!["Command".to_owned()]
    );
    assert_eq!(
        secondary_departments_or_fallback(&world, "Scientist"),
        vec!["Science".to_owned()]
    );
    assert!(job_is_in_department(&world, "ResearchDirector", "Science"));
    assert!(!job_is_in_department(&world, "Scientist", "Command"));
    assert!(secondary_departments_or_fallback(&world, "Clown").is_empty());
}
