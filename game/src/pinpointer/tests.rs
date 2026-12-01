use astrocore_ecs::EventWorldExt;
use astrocore_map::MapCoordinates;
use astrocore_net::{AppearanceValue, AppearanceWorldExt};

use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: entity
  id: TestPinpointer
  components:
  - type: Appearance
  - type: Pinpointer
    component: NukeDisk
    targetName: nuclear authentication disk
- type: entity
  id: TestUniversal
  components:
  - type: Pinpointer
    canRetarget: true
    updateTargetName: true
- type: entity
  id: TestDisk
  name: disk
  components:
  - type: NukeDisk
- type: entity
  id: TestUser
"#;

fn activate(world: &mut World, pinpointer: Entity, user: Entity) {
    let mut event = ActivateInWorld {
        user,
        target: pinpointer,
        complex: true,
        handled: false,
    };
    world.raise(pinpointer, &mut event);
    assert!(event.handled);
}

fn pin(world: &World, entity: Entity) -> &Pinpointer {
    world.get::<Pinpointer>(entity).unwrap()
}

#[test]
fn turning_on_finds_the_nearest_disk_and_points_at_it() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let pinpointer = spawn_at(&mut world, "TestPinpointer", grid, 1, 1);
    let user = spawn_at(&mut world, "TestUser", grid, 1, 2);
    let far = spawn_at(&mut world, "TestDisk", grid, 1, 15);
    let near = spawn_at(&mut world, "TestDisk", grid, 6, 1);
    activate(&mut world, pinpointer, user);
    let p = pin(&world, pinpointer);
    assert!(p.is_active);
    assert_eq!(p.target, Some(near));
    // Ближний диск — в пяти клетках к востоку.
    assert_eq!(p.distance_to_target, Distance::Close);
    assert!(
        p.arrow_angle
            .equals_approx(Angle::from_world_vec(astrocore_math::Vec2::X), 0.01)
    );
    assert_eq!(
        world
            .appearance(pinpointer, VISUALS_TARGET_DISTANCE)
            .cloned(),
        Some(AppearanceValue::Text("Close".into()))
    );
    // Ближний пропал — цели нет до нового поиска (прибытия шаттла).
    astrocore_ecs::LifecycleWorldExt::delete_entity(&mut world, near);
    update(&mut world);
    assert_eq!(
        pin(&world, pinpointer).distance_to_target,
        Distance::Unknown
    );
    world.raise_broadcast(&mut crate::shuttles::ftl::FtlCompleted { map: None });
    assert_eq!(pin(&world, pinpointer).target, Some(far));
    update(&mut world);
    assert_eq!(pin(&world, pinpointer).distance_to_target, Distance::Medium);
    // Выключенный не следит.
    activate(&mut world, pinpointer, user);
    assert!(!pin(&world, pinpointer).is_active);
    assert_eq!(
        world.appearance(pinpointer, VISUALS_IS_ACTIVE).cloned(),
        Some(AppearanceValue::Bool(false))
    );
}

#[test]
fn a_retargetable_pinpointer_is_aimed_by_clicking_while_off() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let pinpointer = spawn_at(&mut world, "TestUniversal", grid, 1, 1);
    let user = spawn_at(&mut world, "TestUser", grid, 1, 2);
    let disk = spawn_at(&mut world, "TestDisk", grid, 1, 1);
    let click = MapCoordinates::new(astrocore_map::MapId(1), astrocore_math::Vec2::ZERO);
    let mut event = AfterInteract {
        user,
        used: pinpointer,
        target: Some(disk),
        click,
        can_reach: true,
        handled: false,
    };
    world.raise(pinpointer, &mut event);
    assert!(event.handled);
    assert_eq!(pin(&world, pinpointer).target, Some(disk));
    assert_eq!(pin(&world, pinpointer).target_name.as_deref(), Some("disk"));
    activate(&mut world, pinpointer, user);
    update(&mut world);
    assert_eq!(
        pin(&world, pinpointer).distance_to_target,
        Distance::Reached
    );
    // Включённый не перенастраивается.
    let mut again = AfterInteract {
        target: Some(user),
        handled: false,
        ..event
    };
    world.raise(pinpointer, &mut again);
    assert!(!again.handled);
}

#[test]
fn an_emag_makes_any_pinpointer_retargetable() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let pinpointer = spawn_at(&mut world, "TestPinpointer", grid, 1, 1);
    let user = spawn_at(&mut world, "TestUser", grid, 1, 2);
    let mut event = GotEmagged::new(user, crate::emag::EmagType::INTERACTION);
    world.raise(pinpointer, &mut event);
    assert!(event.handled);
    assert!(pin(&world, pinpointer).can_retarget);
}
