use astrocore_ecs::GameWorldExt;
use astrocore_map::EntityCoordinates;
use astrocore_physics::Physics;

use super::*;
use crate::damage::DamageableWorldExt;
use crate::inventory::EquipOptions;
use crate::projectiles::{PROJECTILE_SPEED, shoot_projectile};
use crate::testing::{spawn_at, station, world_with};

const ENTITIES: &str = r#"
- type: inventoryTemplate
  id: human
  slots:
  - name: outerClothing
    slotFlags: OUTERCLOTHING
    uiWindowPos: 1,1
    strippingWindowPos: 1,1
    displayName: Suit
- type: entity
  id: MirrorVest
  components:
  - type: Item
  - type: Clothing
    slots: [outerClothing]
  - type: Reflect
    reflectProb: 1
    spread: 0
- type: entity
  id: Wearer
  parent: Target
  components:
  - type: Inventory
    templateId: human
- type: entity
  id: TestLaser
  components:
  - type: HitscanAmmo
  - type: HitscanBasicRaycast
  - type: HitscanReflect
  - type: HitscanBasicDamage
    damage:
      types:
        Heat: 7
"#;

fn scene() -> (World, Entity, Entity) {
    let mut world = world_with(&format!(
        "{}{ENTITIES}",
        crate::projectiles::tests::PROTOTYPES
    ));
    let grid = station(&mut world);
    let wearer = spawn_at(&mut world, "Wearer", grid, 10, 3);
    let vest = spawn_at(&mut world, "MirrorVest", grid, 10, 3);
    let options = EquipOptions {
        silent: true,
        force: true,
        delay: false,
    };
    world.try_equip(wearer, wearer, vest, "outerClothing", options);
    assert!(world.get::<Reflect>(vest).unwrap().in_right_place);
    (world, grid, wearer)
}

fn run(world: &mut World, seconds: f32) {
    for _ in 0..(seconds * 30.0).ceil() as u32 {
        world.run_tick();
    }
}

#[test]
fn worn_mirror_turns_bolts_back() {
    let (mut world, grid, wearer) = scene();
    let bolt = spawn_at(&mut world, "TestBolt", grid, 2, 3);
    world.entity_mut(bolt).insert(Reflective {
        reflective: ReflectType::NON_ENERGY,
    });
    shoot_projectile(
        &mut world,
        bolt,
        Vec2::new(1.0, 0.0),
        Vec2::ZERO,
        None,
        None,
        PROJECTILE_SPEED,
    );
    run(&mut world, 0.25);
    assert_eq!(world.total_damage(wearer).to_string(), "0");
    let velocity = world.get::<Physics>(bolt).unwrap().linear_velocity;
    assert!(velocity.x < 0.0, "летит обратно: {velocity:?}");
    assert_eq!(
        world
            .get::<crate::projectiles::Projectile>(bolt)
            .unwrap()
            .shooter,
        Some(wearer)
    );
}

#[test]
fn energy_mirror_reflects_lasers_back_at_the_shooter() {
    let (mut world, grid, wearer) = scene();
    let shooter = spawn_at(&mut world, "Target", grid, 4, 3);
    let laser = spawn_at(&mut world, "TestLaser", grid, 5, 3);
    let from = EntityCoordinates::new(grid, Vec2::new(5.5, 3.5));
    world.raise(
        laser,
        &mut crate::guns::HitscanTrace {
            from,
            shot_direction: Vec2::new(1.0, 0.0),
            gun: laser,
            shooter: Some(shooter),
            target: None,
        },
    );
    assert_eq!(world.total_damage(wearer).to_string(), "0");
    assert_eq!(world.total_damage(shooter).to_string(), "7");
}
