use astrocore_ecs::GameWorldExt;
use astrocore_map::ContainerWorldExt;

use super::*;
use crate::damage::Damageable;
use crate::gun_ammo::{BallisticAmmoProvider, ballistic_shots};
use crate::testing::{spawn_at, station, world_with};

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
  id: TestPistol
  components:
  - type: Item
  - type: Gun
    fireRate: 2
    availableModes: [ SemiAuto, Burst ]
  - type: BallisticAmmoProvider
    proto: TestCartridge
    capacity: 3
    whitelist:
      tags: [ Cartridge ]
- type: entity
  id: TestBurstGun
  components:
  - type: Item
  - type: Gun
    selectedMode: Burst
    availableModes: Burst
  - type: BasicEntityAmmoProvider
    proto: TestBolt
- type: entity
  id: TestShell
  components:
  - type: Physics
  - type: ProjectileSpread
    proto: TestBolt
    count: 4
    spread: 20
  - type: Projectile
    damage:
      types:
        Blunt: 5
- type: entity
  id: TestShotgun
  components:
  - type: Item
  - type: Gun
    fireRate: 10
  - type: BasicEntityAmmoProvider
    proto: TestShell
    capacity: 2
- type: entity
  id: Shooter
  components:
  - type: Hands
    startingHands:
      hand_right:
        location: Right
  - type: ComplexInteraction
  - type: CombatMode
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
    // Взял в руку — пауза перед первым выстрелом.
    run(&mut world, 0.6);
    (world, grid, user, gun)
}

fn run(world: &mut World, seconds: f32) {
    for _ in 0..(seconds * 30.0).ceil() as u32 {
        world.run_tick();
    }
}

/// На восемь тайлов вправо от стрелка.
fn ahead(user: Entity) -> EntityCoordinates {
    EntityCoordinates::new(user, Vec2::new(8.0, 0.0))
}

#[derive(bevy_ecs::resource::Resource, Default)]
struct Shots(u32);

fn count_shots(world: &mut World) {
    world.init_resource::<Shots>();
    world.subscribe::<Gun, GunShot>(|world, _, event| {
        world.resource_mut::<Shots>().0 += event.ammo.len() as u32;
    });
}

fn spent_casings(world: &mut World) -> usize {
    world
        .query::<&crate::gun_ammo::CartridgeAmmo>()
        .iter(world)
        .filter(|c| c.spent)
        .count()
}

#[test]
fn pistol_fires_cartridges_ejects_casings_and_clicks_empty() {
    let (mut world, grid, user, pistol) = scene("TestPistol");
    let target = spawn_at(&mut world, "Target", grid, 10, 2);
    assert_eq!(ballistic_shots(&world, pistol), 3);
    assert!(attempt_shoot_at(
        &mut world,
        user,
        pistol,
        ahead(user),
        None
    ));
    assert_eq!(ballistic_shots(&world, pistol), 2);
    // Гильза на полу, не в оружии.
    assert_eq!(spent_casings(&mut world), 1);
    let casing = world
        .query::<(Entity, &crate::gun_ammo::CartridgeAmmo)>()
        .iter(&world)
        .find(|(_, c)| c.spent)
        .map(|(e, _)| e)
        .unwrap();
    assert!(world.containing_container(casing).is_none());
    run(&mut world, 0.5);
    let damage = world.get::<Damageable>(target).unwrap().damage.total();
    assert_eq!(damage.float(), 14.0);
    // Темп: сразу второй не выходит.
    let time_ok = attempt_shoot_at(&mut world, user, pistol, ahead(user), None);
    assert!(time_ok, "полсекунды прошло — можно");
    assert!(!attempt_shoot_at(
        &mut world,
        user,
        pistol,
        ahead(user),
        None
    ));
    run(&mut world, 0.6);
    assert!(attempt_shoot_at(
        &mut world,
        user,
        pistol,
        ahead(user),
        None
    ));
    assert_eq!(ballistic_shots(&world, pistol), 0);
    // Пусто: щелчок, без выстрела.
    run(&mut world, 0.6);
    assert!(!attempt_shoot_at(
        &mut world,
        user,
        pistol,
        ahead(user),
        None
    ));
    assert_eq!(spent_casings(&mut world), 3);
    // Разброс в пределах.
    let gun = world.get::<Gun>(pistol).unwrap();
    assert!(gun.current_angle.0 <= gun.max_angle_modified.0 + 1e-6);
    assert!(gun.current_angle.0 >= gun.min_angle_modified.0 - 1e-6);
}

#[test]
fn modes_cycle_and_burst_fires_three_then_pauses() {
    let (mut world, _, user, pistol) = scene("TestPistol");
    cycle_fire(&mut world, pistol, Some(user));
    assert_eq!(
        world.get::<Gun>(pistol).unwrap().selected_mode,
        SelectiveFire::Burst
    );
    cycle_fire(&mut world, pistol, Some(user));
    assert_eq!(
        world.get::<Gun>(pistol).unwrap().selected_mode,
        SelectiveFire::SemiAuto
    );

    let (mut world, _, user, gun) = scene("TestBurstGun");
    count_shots(&mut world);
    // Клиент просит каждый такт, пока идёт очередь.
    for _ in 0..31 {
        attempt_shoot_at(&mut world, user, gun, ahead(user), None);
        world.run_tick();
    }
    // Очереди по три с паузой 0.25 с: в начале и через 0.625 с.
    assert_eq!(world.resource::<Shots>().0, 6);
}

#[test]
fn shotgun_shell_spreads_pellets_and_runs_out() {
    let (mut world, _, user, shotgun) = scene("TestShotgun");
    assert!(attempt_shoot_at(
        &mut world,
        user,
        shotgun,
        ahead(user),
        None
    ));
    let projectiles = world
        .query::<&crate::projectiles::Projectile>()
        .iter(&world)
        .count();
    assert_eq!(projectiles, 4);
    run(&mut world, 0.2);
    assert!(attempt_shoot_at(
        &mut world,
        user,
        shotgun,
        ahead(user),
        None
    ));
    run(&mut world, 0.2);
    assert!(!attempt_shoot_at(
        &mut world,
        user,
        shotgun,
        ahead(user),
        None
    ));
    assert_eq!(ammo_count(&mut world, shotgun).count, 0);
}

#[test]
fn cartridges_load_by_hand_and_cycle_out() {
    let (mut world, grid, user, pistol) = scene("TestPistol");
    // Опустошить, передёргивая: патроны выпадают целыми.
    for _ in 0..3 {
        let at = world.map_coordinates(pistol).unwrap();
        crate::gun_ammo::manual_cycle(&mut world, pistol, at, Some(user));
    }
    assert_eq!(ballistic_shots(&world, pistol), 0);
    assert_eq!(spent_casings(&mut world), 0);
    let loose = spawn_at(&mut world, "TestCartridge", grid, 3, 2);
    assert!(crate::gun_ammo::try_ballistic_insert(
        &mut world,
        pistol,
        loose,
        Some(user),
        false
    ));
    assert_eq!(ballistic_shots(&world, pistol), 1);
    // Не патрон — не входит.
    let other = spawn_at(&mut world, "TestBolt", grid, 3, 2);
    assert!(!crate::gun_ammo::try_ballistic_insert(
        &mut world,
        pistol,
        other,
        Some(user),
        false
    ));
    assert!(
        world
            .get::<BallisticAmmoProvider>(pistol)
            .is_some_and(|b| b.unspawned_count == 0)
    );
    // Передёрнул — выстрел не сразу.
    assert!(!attempt_shoot_at(
        &mut world,
        user,
        pistol,
        ahead(user),
        None
    ));
    run(&mut world, 0.6);
    assert!(attempt_shoot_at(
        &mut world,
        user,
        pistol,
        ahead(user),
        None
    ));
    assert_eq!(spent_casings(&mut world), 1);
}
