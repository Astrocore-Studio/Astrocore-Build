use astrocore_ecs::GameWorldExt;
use astrocore_map::EntityCoordinates;
use astrocore_math::Vec2;

use super::*;
use crate::damage::Damageable;
use crate::guns::attempt_shoot_at;
use crate::hands::HandsWorldExt;
use crate::testing::{spawn_at, station, world_with};

const GUNS: &str = r#"
- type: entity
  id: TestLaser
  components:
  - type: HitscanAmmo
  - type: HitscanBasicRaycast
  - type: HitscanBasicDamage
    damage:
      types:
        Heat: 7
  - type: HitscanStaminaDamage
    staminaDamage: 25
- type: entity
  id: TestLaserRifle
  components:
  - type: Item
  - type: Gun
    fireRate: 10
  - type: Battery
    maxCharge: 1000
    startingCharge: 1000
  - type: BatteryAmmoProvider
    proto: TestLaser
    fireCost: 100
- type: entity
  id: Shooter
  components:
  - type: Hands
    startingHands:
      hand_right:
        location: Right
  - type: ComplexInteraction
  - type: Physics
    bodyType: KinematicController
- type: entity
  id: TiredTarget
  parent: Target
  components:
  - type: MobState
  - type: Stamina
"#;

#[test]
fn laser_hits_the_first_obstacle_instantly() {
    let prototypes = format!("{}{GUNS}", crate::projectiles::tests::PROTOTYPES);
    let mut world = world_with(&prototypes);
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "Shooter", grid, 2, 2);
    let rifle = spawn_at(&mut world, "TestLaserRifle", grid, 2, 2);
    let near = spawn_at(&mut world, "TiredTarget", grid, 6, 2);
    let far = spawn_at(&mut world, "Target", grid, 10, 2);
    world.run_tick();
    assert!(world.try_pickup(user, rifle, None, true));
    for _ in 0..6 {
        world.run_tick();
    }
    let total =
        |world: &World, e: Entity| world.get::<Damageable>(e).unwrap().damage.total().float();
    assert!(attempt_shoot_at(
        &mut world,
        user,
        rifle,
        EntityCoordinates::new(user, Vec2::new(8.0, 0.0)),
        None
    ));
    // Без полёта: урон сразу, только первому на пути.
    assert_eq!(total(&world, near), 7.0);
    assert_eq!(total(&world, far), 0.0);
    assert_eq!(
        world
            .get::<crate::stamina::Stamina>(near)
            .unwrap()
            .stamina_damage,
        25.0
    );
    world.run_tick();
    let rays = world.query::<&HitscanAmmo>().iter(&world).count();
    assert_eq!(rays, 0);
}
