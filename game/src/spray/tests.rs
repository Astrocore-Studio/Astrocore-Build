use astrocore_ecs::GameWorldExt;
use astrocore_map::TransformWorldExt;

use super::*;
use crate::solution_container::tests::PROTOTYPES as SOLUTIONS;
use crate::testing::{spawn_at, station, world_with};
use crate::vapor::Vapor;

const EXTRA: &str = r##"
- type: reagent
  id: SpaceLube
  color: "#77b58e"
  tileReactions:
  - !type:SpillTileReaction {}
- type: edgeSpreader
  id: Puddle
  updatesPerSecond: 16
- type: entity
  id: Puddle
  components:
  - type: Transform
    anchored: true
  - type: Puddle
  - type: Solution
    id: puddle
  - type: EdgeSpreader
    id: Puddle
- type: entity
  id: Vapor
  components:
  - type: Solution
    solution:
      maxVol: 50
  - type: Vapor
    active: true
    transferAmountPercentage: 0.5
  - type: Physics
    bodyType: Dynamic
  - type: Fixtures
    fixtures:
      fix1:
        shape:
          !type:PhysShapeAabb
          bounds: "-0.25,-0.25,0.25,0.25"
        hard: false
  - type: Appearance
  - type: VaporVisuals
- type: entity
  id: SprayBottle
  components:
  - type: Item
  - type: Solution
    id: spray
    solution:
      maxVol: 100
      reagents:
      - ReagentId: SpaceLube
        Quantity: 30
  - type: Spray
    spraySound:
      path: /Audio/Effects/spray2.ogg
- type: entity
  parent: SprayBottle
  id: Extinguisher
  components:
  - type: ItemToggle
  - type: SpraySafety
"##;

fn volume(world: &World, entity: Entity) -> FixedPoint2 {
    containers::solution(world, entity).unwrap().volume
}

fn clouds(world: &mut World) -> Vec<Entity> {
    world
        .query_filtered::<Entity, bevy_ecs::query::With<Vapor>>()
        .iter(world)
        .collect()
}

#[test]
fn spraying_sends_a_cloud_that_reacts_with_tiles_on_its_way() {
    let mut world = world_with(&format!("{SOLUTIONS}{EXTRA}"));
    let grid = station(&mut world);
    let bottle = spawn_at(&mut world, "SprayBottle", grid, 3, 3);
    let target = world
        .to_map_coordinates(astrocore_map::EntityCoordinates::new(
            grid,
            Vec2::new(6.5, 3.5),
        ))
        .unwrap();
    spray(&mut world, bottle, target, None);
    assert_eq!(volume(&world, bottle), FixedPoint2::new(20));
    let cloud = *clouds(&mut world).first().expect("облачко");
    assert_eq!(volume(&world, cloud), FixedPoint2::new(10));
    for _ in 0..60 {
        world.run_tick();
    }
    // По пути — лужи смазки.
    let puddles = world.query::<&crate::puddle::Puddle>().iter(&world).count();
    assert!(puddles >= 1);
}

#[test]
fn extinguisher_safety_blocks_spraying_until_toggled() {
    let mut world = world_with(&format!("{SOLUTIONS}{EXTRA}"));
    let grid = station(&mut world);
    let extinguisher = spawn_at(&mut world, "Extinguisher", grid, 3, 3);
    let target = world.map_coordinates(extinguisher).unwrap();
    let target = MapCoordinates {
        position: target.position + Vec2::new(2.0, 0.0),
        ..target
    };
    spray(&mut world, extinguisher, target, None);
    assert_eq!(volume(&world, extinguisher), FixedPoint2::new(30));
    crate::item_toggle::try_activate(&mut world, extinguisher, None, false);
    spray(&mut world, extinguisher, target, None);
    assert_eq!(volume(&world, extinguisher), FixedPoint2::new(20));
}

#[test]
fn spraying_with_gravity_pushes_the_grid_underfoot() {
    use astrocore_movement::GravityAffected;
    use astrocore_physics::BodyType;
    let mut world = world_with(&format!("{SOLUTIONS}{EXTRA}"));
    let grid = station(&mut world);
    let bottle = spawn_at(&mut world, "SprayBottle", grid, 3, 3);
    world.entity_mut(bottle).insert((
        Physics {
            body_type: BodyType::Dynamic,
            ..Physics::default()
        },
        GravityAffected::default(),
    ));
    world.get_mut::<GravityAffected>(bottle).unwrap().weightless = false;
    let target = world
        .to_map_coordinates(astrocore_map::EntityCoordinates::new(
            grid,
            Vec2::new(6.5, 3.5),
        ))
        .unwrap();
    spray(&mut world, bottle, target, None);
    // На восток — грид толкает на запад и вращает: бутылка ниже и левее центра масс.
    let body = world.get::<Physics>(grid).unwrap();
    assert!(body.linear_velocity.x < 0.0, "{:?}", body.linear_velocity);
    assert!(body.angular_velocity < 0.0, "{}", body.angular_velocity);
    assert_eq!(
        world.get::<Physics>(bottle).unwrap().linear_velocity,
        Vec2::ZERO
    );
}
