use astrocore_data::DataNode;
use astrocore_ecs::EventWorldExt;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::*;
use crate::actions::ActionEvent;
use crate::implants::{add_implant, force_remove};
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: roleType
  id: Neutral
- type: roleType
  id: TeamAntagonist
- type: entity
  id: MindRoleRevolutionary
  components:
  - type: MindRole
    antag: true
    roleType: TeamAntagonist
  - type: RevolutionaryRole
- type: entity
  id: MindShieldImplant
  components:
  - type: SubdermalImplant
  - type: MindShieldImplant
  - type: MindShield
- type: entity
  id: FakeMindShieldImplant
  components:
  - type: SubdermalImplant
  - type: FakeMindShield
- type: entity
  id: Human
  components:
  - type: MindContainer
  - type: MobState
  - type: StatusEffects
"#;

fn body(world: &mut World) -> Entity {
    let grid = station(world);
    spawn_at(world, "Human", grid, 1, 1)
}

#[test]
fn mindshield_implant_sets_and_clears_status() {
    let mut world = world_with(PROTOTYPES);
    let human = body(&mut world);
    assert_eq!(mindshield_status(&world, human), (false, false));
    let implant = add_implant(&mut world, human, "MindShieldImplant").unwrap();
    assert_eq!(mindshield_status(&world, human), (true, true));
    force_remove(&mut world, human, implant);
    assert_eq!(mindshield_status(&world, human), (false, false));
}

#[test]
fn mindshield_frees_revolutionary_and_breaks_on_head() {
    let mut world = world_with(PROTOTYPES);
    let rev = body(&mut world);
    let mind = crate::mind::create_mind(&mut world, None, Some("Rev"));
    crate::mind::transfer_to(&mut world, mind, Some(rev), false, false);
    crate::roles::mind_add_role(&mut world, mind, "MindRoleRevolutionary", true);
    world.entity_mut(rev).insert(Revolutionary::default());
    add_implant(&mut world, rev, "MindShieldImplant");
    assert!(world.get::<Revolutionary>(rev).is_none());
    assert!(crate::roles::mind_has_role::<RevolutionaryRole>(&world, mind).is_none());
    // Глава революции ломает щит.
    let grid = station(&mut world);
    let head = spawn_at(&mut world, "Human", grid, 2, 2);
    world.entity_mut(head).insert(HeadRevolutionary::default());
    let implant = add_implant(&mut world, head, "MindShieldImplant").unwrap();
    astrocore_ecs::LifecycleWorldExt::flush_deletions(&mut world);
    assert!(world.get_entity(implant).is_err());
}

#[test]
fn fake_mindshield_toggles_visibility_only() {
    let mut world = world_with(PROTOTYPES);
    let human = body(&mut world);
    let implant = add_implant(&mut world, human, "FakeMindShieldImplant").unwrap();
    assert_eq!(mindshield_status(&world, human), (false, false));
    let mut event = ActionEvent {
        kind: "FakeMindShieldToggleEvent".into(),
        data: DataNode::null(),
        performer: human,
        action: implant,
        target: None,
        coordinates: None,
        handled: false,
        toggle: false,
    };
    world.raise(implant, &mut event);
    assert!(event.handled && event.toggle);
    assert_eq!(mindshield_status(&world, human), (false, true));
    force_remove(&mut world, human, implant);
    assert_eq!(mindshield_status(&world, human), (false, false));
}
