use astrocore_ecs::EventWorldExt;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::*;
use crate::flash::AfterFlashed;
use crate::game_ticker::RoundEndTextAppend;
use crate::implants::add_implant;
use crate::mobs::{MobState, MobStateWorldExt};
use crate::roles::RevolutionaryRole;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: roleType
  id: Neutral
- type: roleType
  id: TeamAntagonist
- type: entity
  id: MindRoleHeadRevolutionary
  components:
  - type: MindRole
    antag: true
    antagPrototype: HeadRev
    roleType: TeamAntagonist
  - type: RevolutionaryRole
- type: entity
  parent: MindRoleHeadRevolutionary
  id: MindRoleRevolutionary
  components:
  - type: MindRole
    antag: true
    antagPrototype: Rev
    roleType: TeamAntagonist
- type: entity
  id: MindShieldImplant
  components:
  - type: SubdermalImplant
  - type: MindShieldImplant
  - type: MindShield
- type: entity
  id: Human
  components:
  - type: MindContainer
  - type: HumanoidProfile
  - type: MobState
  - type: MobThresholds
    thresholds:
      0: Alive
      100: Dead
  - type: StatusEffects
- type: entity
  id: Flash
  components:
  - type: RevolutionaryConverter
"#;

fn person(world: &mut World, grid: Entity, x: i32, name: &str) -> (Entity, Entity) {
    let body = spawn_at(world, "Human", grid, x, 1);
    let mind = crate::mind::create_mind(world, None, Some(name));
    crate::mind::transfer_to(world, mind, Some(body), false, false);
    (body, mind)
}

fn flash(world: &mut World, head: Entity, target: Entity, used: Entity, melee: bool) {
    let mut event = AfterFlashed {
        target,
        user: Some(head),
        used: Some(used),
        melee,
    };
    world.raise(head, &mut event);
}

#[test]
fn head_rev_converts_by_melee_flash_unless_shielded() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let (head, head_mind) = person(&mut world, grid, 1, "Head");
    world.entity_mut(head).insert(HeadRevolutionary::default());
    crate::roles::mind_add_role(&mut world, head_mind, "MindRoleHeadRevolutionary", true);
    let device = spawn_at(&mut world, "Flash", grid, 1, 1);
    let (target, target_mind) = person(&mut world, grid, 2, "Crew");
    // Не удар — не обращает.
    flash(&mut world, head, target, device, false);
    assert!(world.get::<Revolutionary>(target).is_none());
    flash(&mut world, head, target, device, true);
    assert!(world.get::<Revolutionary>(target).is_some());
    assert!(crate::roles::mind_has_role::<RevolutionaryRole>(&world, target_mind).is_some());
    let role = crate::roles::mind_has_role::<RevolutionaryRole>(&world, head_mind).unwrap();
    assert_eq!(
        world
            .get::<RevolutionaryRole>(role)
            .unwrap()
            .converted_count,
        1
    );
    // Со щитом разума — нет.
    let (shielded, _) = person(&mut world, grid, 3, "Sec");
    add_implant(&mut world, shielded, "MindShieldImplant");
    flash(&mut world, head, shielded, device, true);
    assert!(world.get::<Revolutionary>(shielded).is_none());
}

#[test]
fn command_lose_counts_dead_cuffed_and_converted() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    // Нет командования — проиграло.
    assert!(check_command_lose(&mut world));
    let (captain, _) = person(&mut world, grid, 1, "Captain");
    world.entity_mut(captain).insert(CommandStaff::default());
    // Грид теста не принадлежит станции, шаттл не прилетел — «вне станции».
    assert!(check_command_lose(&mut world));
    assert!(!rule::is_group_detained_or_dead(
        &world,
        &[captain],
        false,
        true,
        true
    ));
    world.entity_mut(captain).insert(Revolutionary::default());
    assert!(rule::is_group_detained_or_dead(
        &world,
        &[captain],
        false,
        true,
        true
    ));
    world.entity_mut(captain).remove::<Revolutionary>();
    world.change_mob_state(captain, MobState::Dead, None);
    assert!(rule::is_group_detained_or_dead(
        &world,
        &[captain],
        false,
        true,
        true
    ));
}

#[test]
fn dead_head_revs_free_everyone() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let (head, _) = person(&mut world, grid, 1, "Head");
    world.entity_mut(head).insert(HeadRevolutionary::default());
    world.entity_mut(head).insert(Revolutionary::default());
    let (rev, rev_mind) = person(&mut world, grid, 2, "Rev");
    world.entity_mut(rev).insert(Revolutionary::default());
    crate::roles::mind_add_role(&mut world, rev_mind, "MindRoleRevolutionary", true);
    assert!(!check_revs_lose(&mut world));
    world.change_mob_state(head, MobState::Dead, None);
    assert!(world.get::<Revolutionary>(rev).is_none());
    assert!(crate::roles::mind_has_role::<RevolutionaryRole>(&world, rev_mind).is_none());
    // Глава остаётся революционером.
    assert!(world.get::<Revolutionary>(head).is_some());
}

#[test]
fn round_end_text_reports_outcome() {
    let mut world = world_with(PROTOTYPES);
    world.spawn((
        crate::game_ticker::GameRule::default(),
        RevolutionaryRule::default(),
    ));
    let mut event = RoundEndTextAppend::default();
    world.raise_broadcast(&mut event);
    // Нет ни глав, ни командования: обе стороны проиграли — «ничья».
    assert!(event.text.starts_with("rev-stalemate"), "{}", event.text);
    assert!(event.text.contains("rev-headrev-count"));
}
