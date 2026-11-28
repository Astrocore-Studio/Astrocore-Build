use astrocore_ecs::GameWorldExt;
use astrocore_map::EntityCoordinates;
use astrocore_math::Vec2;

use super::*;
use crate::guns::{ammo_count, attempt_shoot_at};
use crate::hands::HandsWorldExt;
use crate::testing::{spawn_at, station, world_with};
use astrocore_map::ContainerWorldExt;

const GUNS: &str = r#"
- type: entity
  id: TestCartridge
  components:
  - type: Item
  - type: Physics
    bodyType: Dynamic
  - type: Tag
    tags: [ Cartridge ]
  - type: CartridgeAmmo
    proto: TestBolt
- type: entity
  id: TestMagazine
  components:
  - type: Item
  - type: Tag
    tags: [ Magazine ]
  - type: BallisticAmmoProvider
    proto: TestCartridge
    capacity: 2
    whitelist:
      tags: [ Cartridge ]
- type: entity
  id: TestRifle
  components:
  - type: Item
  - type: Gun
    fireRate: 10
  - type: ChamberMagazineAmmoProvider
  - type: ItemSlots
    slots:
      gun_magazine:
        name: Magazine
        startingItem: TestMagazine
        whitelist:
          tags: [ Magazine ]
      gun_chamber:
        name: Chamber
        whitelist:
          tags: [ Cartridge ]
- type: entity
  id: TestSmg
  components:
  - type: Item
  - type: Gun
    fireRate: 10
  - type: MagazineAmmoProvider
    autoEject: true
  - type: ItemSlots
    slots:
      gun_magazine:
        name: Magazine
        startingItem: TestMagazine
        whitelist:
          tags: [ Magazine ]
- type: entity
  id: TestRevolver
  components:
  - type: Item
  - type: Gun
    fireRate: 10
  - type: RevolverAmmoProvider
    capacity: 3
    proto: TestCartridge
    whitelist:
      tags: [ Cartridge, SpeedLoader ]
- type: entity
  id: TestSpeedLoader
  components:
  - type: Item
  - type: Tag
    tags: [ SpeedLoader ]
  - type: SpeedLoader
  - type: BallisticAmmoProvider
    proto: TestCartridge
    capacity: 2
    whitelist:
      tags: [ Cartridge ]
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
"#;

fn scene(gun: &str) -> (World, Entity, Entity, Entity) {
    let prototypes = format!("{}{GUNS}", crate::projectiles::tests::PROTOTYPES);
    let mut world = world_with(&prototypes);
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "Shooter", grid, 2, 2);
    let gun = spawn_at(&mut world, gun, grid, 2, 2);
    world.run_tick();
    assert!(world.try_pickup(user, gun, None, true));
    run(&mut world, 0.2);
    (world, grid, user, gun)
}

fn run(world: &mut World, seconds: f32) {
    for _ in 0..(seconds * 30.0).ceil() as u32 {
        world.run_tick();
    }
}

fn shoot(world: &mut World, user: Entity, gun: Entity) -> bool {
    let result = attempt_shoot_at(
        world,
        user,
        gun,
        EntityCoordinates::new(user, Vec2::new(8.0, 0.0)),
        None,
    );
    run(world, 0.15);
    result
}

fn bolt_closed(world: &World, rifle: Entity) -> Option<bool> {
    world
        .get::<ChamberMagazineAmmoProvider>(rifle)
        .and_then(|c| c.bolt_closed)
}

#[test]
fn rifle_chambers_from_magazine_and_bolt_locks_open_when_empty() {
    let (mut world, _, user, rifle) = scene("TestRifle");
    assert!(magazine_entity(&world, rifle).is_some());
    // Затвор открыт: не стреляет.
    assert_eq!(bolt_closed(&world, rifle), Some(false));
    assert!(!shoot(&mut world, user, rifle));
    // Закрыл — патрон дослан.
    toggle_bolt(&mut world, rifle, Some(user));
    assert_eq!(bolt_closed(&world, rifle), Some(true));
    assert!(chamber_entity(&world, rifle).is_some());
    let ammo = ammo_count(&mut world, rifle);
    assert_eq!((ammo.count, ammo.capacity), (2, 3));
    run(&mut world, 0.4);
    assert!(shoot(&mut world, user, rifle));
    assert!(chamber_entity(&world, rifle).is_some());
    assert!(shoot(&mut world, user, rifle));
    // Последний — и затвор открылся.
    assert!(chamber_entity(&world, rifle).is_none());
    assert_eq!(bolt_closed(&world, rifle), Some(false));
    assert_eq!(ammo_count(&mut world, rifle).count, 0);
    assert!(!shoot(&mut world, user, rifle));
}

#[test]
fn empty_magazine_ejects_itself() {
    let (mut world, _, user, smg) = scene("TestSmg");
    let magazine = magazine_entity(&world, smg).unwrap();
    assert!(shoot(&mut world, user, smg));
    assert!(magazine_entity(&world, smg).is_some());
    assert!(shoot(&mut world, user, smg));
    assert!(magazine_entity(&world, smg).is_none());
    assert!(world.containing_container(magazine).is_none());
    assert!(!shoot(&mut world, user, smg));
}

#[test]
fn revolver_fires_each_chamber_empties_and_reloads() {
    let (mut world, grid, user, revolver) = scene("TestRevolver");
    assert_eq!(ammo_count(&mut world, revolver).count, 3);
    for _ in 0..3 {
        assert!(shoot(&mut world, user, revolver));
    }
    // Стреляные гильзы остаются в барабане.
    assert!(!shoot(&mut world, user, revolver));
    assert_eq!(ammo_count(&mut world, revolver).count, 3);
    empty_revolver(&mut world, revolver, Some(user));
    assert_eq!(ammo_count(&mut world, revolver).count, 0);
    let spent = world
        .query::<&CartridgeAmmo>()
        .iter(&world)
        .filter(|c| c.spent)
        .count();
    assert_eq!(spent, 3);
    // По одному и ускорителем.
    let round = spawn_at(&mut world, "TestCartridge", grid, 3, 2);
    assert!(try_revolver_insert(&mut world, revolver, round, Some(user)));
    assert_eq!(ammo_count(&mut world, revolver).count, 1);
    let loader = spawn_at(&mut world, "TestSpeedLoader", grid, 3, 2);
    assert!(try_revolver_insert(
        &mut world,
        revolver,
        loader,
        Some(user)
    ));
    assert_eq!(ammo_count(&mut world, revolver).count, 3);
    assert_eq!(ammo_count(&mut world, loader).count, 0);
    assert!(!try_revolver_insert(
        &mut world,
        revolver,
        loader,
        Some(user)
    ));
}
