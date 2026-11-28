use astrocore_ecs::GameWorldExt;
use astrocore_map::EntityCoordinates;
use astrocore_math::Vec2;

use super::*;
use crate::guns::{ammo_count, attempt_shoot_at};
use crate::hands::HandsWorldExt;
use crate::testing::{spawn_at, station, world_with};

const GUNS: &str = r#"
- type: entity
  id: TestHeavyBolt
  components:
  - type: Physics
  - type: Projectile
    damage:
      types:
        Heat: 30
- type: entity
  id: TestLaserGun
  components:
  - type: Item
  - type: Gun
    fireRate: 10
  - type: Battery
    maxCharge: 1000
    startingCharge: 1000
  - type: BatterySelfRecharger
    autoRechargeRate: 100
  - type: BatteryAmmoProvider
    proto: TestBolt
    fireCost: 100
  - type: BatteryWeaponFireModes
    fireModes:
    - proto: TestBolt
      fireCost: 100
    - proto: TestHeavyBolt
      fireCost: 250
- type: entity
  id: TestCell
  components:
  - type: Battery
    maxCharge: 300
    startingCharge: 300
  - type: PowerCell
- type: entity
  id: TestCellGun
  components:
  - type: Item
  - type: Gun
    fireRate: 10
  - type: BatteryAmmoProvider
    proto: TestBolt
    fireCost: 100
  - type: PowerCellSlot
    cellSlotId: cell_slot
  - type: ItemSlots
    slots:
      cell_slot:
        startingItem: TestCell
- type: entity
  id: TestStaff
  components:
  - type: Item
  - type: Gun
    fireRate: 10
  - type: BasicEntityAmmoProvider
    proto: TestBolt
    capacity: 2
  - type: RechargeBasicEntityAmmo
    rechargeCooldown: 1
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

fn scene(gun: &str) -> (World, Entity, Entity) {
    let prototypes = format!("{}{GUNS}", crate::projectiles::tests::PROTOTYPES);
    let mut world = world_with(&prototypes);
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "Shooter", grid, 2, 2);
    let gun = spawn_at(&mut world, gun, grid, 2, 2);
    world.run_tick();
    assert!(world.try_pickup(user, gun, None, true));
    run(&mut world, 0.2);
    (world, user, gun)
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

fn shots(world: &World, gun: Entity) -> u32 {
    world.get::<BatteryAmmoProvider>(gun).unwrap().shots
}

#[test]
fn laser_spends_charge_switches_modes_and_recharges() {
    let (mut world, user, gun) = scene("TestLaserGun");
    assert_eq!(shots(&world, gun), 10);
    assert!(shoot(&mut world, user, gun));
    assert!(shots(&world, gun) <= 9);
    // Режим тяжёлого выстрела: дороже — меньше выстрелов.
    try_cycle_fire_mode(&mut world, gun, Some(user));
    let provider = world.get::<BatteryAmmoProvider>(gun).unwrap();
    assert_eq!(provider.prototype, "TestHeavyBolt");
    assert_eq!(provider.fire_cost, 250.0);
    assert!(shots(&world, gun) <= 3);
    assert_eq!(ammo_count(&mut world, gun).capacity, 4);
    // Самозарядка 100 Дж/с: через 3 с снова полный заряд и 4 выстрела.
    run(&mut world, 3.0);
    assert_eq!(shots(&world, gun), 4);
}

#[test]
fn cell_gun_shoots_from_the_cell_in_its_slot() {
    let (mut world, user, gun) = scene("TestCellGun");
    assert_eq!(shots(&world, gun), 3);
    for _ in 0..3 {
        assert!(shoot(&mut world, user, gun));
    }
    assert_eq!(shots(&world, gun), 0);
    assert!(!shoot(&mut world, user, gun));
    let cell = crate::power_cell::battery_in_slot(&world, gun).unwrap();
    assert_eq!(crate::battery::charge(&world, cell), 0.0);
}

#[test]
fn staff_regains_charges_over_time() {
    let (mut world, user, staff) = scene("TestStaff");
    assert!(shoot(&mut world, user, staff));
    assert!(shoot(&mut world, user, staff));
    assert_eq!(ammo_count(&mut world, staff).count, 0);
    assert!(!shoot(&mut world, user, staff));
    run(&mut world, 1.0);
    assert_eq!(ammo_count(&mut world, staff).count, 1);
    run(&mut world, 1.1);
    assert_eq!(ammo_count(&mut world, staff).count, 2);
}
