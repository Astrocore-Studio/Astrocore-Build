use astrocore_ecs::GameWorldExt;

use super::*;
use crate::testing::{spawn_at, station, world_with};
use crate::virtual_item::VirtualItem;

const PROTOTYPES: &str = r#"
- type: entity
  id: VirtualItem
  components:
  - type: Item
    size: Ginormous
  - type: VirtualItem
- type: entity
  id: Person
  components:
  - type: ComplexInteraction
  - type: DoAfter
  - type: Cuffable
  - type: Hands
    startingHands:
      hand_right:
        location: Right
      hand_left:
        location: Left
  - type: Physics
    bodyType: KinematicController
- type: entity
  id: TestCuffs
  components:
  - type: Item
  - type: UseDelay
  - type: Handcuff
    cuffTime: 1
    uncuffTime: 1
    breakoutTime: 2
- type: entity
  id: Rock
  components:
  - type: Item
"#;

fn run(world: &mut World, seconds: f32) {
    for _ in 0..(seconds * 30.0).ceil() as u32 {
        world.run_tick();
    }
}

fn cuff(world: &mut World, cop: Entity, suspect: Entity) -> Entity {
    let grid = world
        .get::<astrocore_map::Transform>(cop)
        .and_then(|t| t.grid())
        .unwrap();
    let cuffs = spawn_at(world, "TestCuffs", grid, 2, 2);
    world.run_tick();
    assert!(world.try_pickup(cop, cuffs, None, true));
    assert!(try_cuffing(world, cop, suspect, cuffs));
    run(world, 1.2);
    cuffs
}

#[test]
fn cuffed_suspect_cannot_act_and_cop_uncuffs() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let cop = spawn_at(&mut world, "Person", grid, 2, 2);
    let suspect = spawn_at(&mut world, "Person", grid, 3, 2);
    let rock = spawn_at(&mut world, "Rock", grid, 3, 2);
    world.run_tick();
    assert!(world.try_pickup(suspect, rock, None, true));
    let cuffs = cuff(&mut world, cop, suspect);
    assert!(is_cuffed(&world, suspect, true));
    assert!(!world.get::<Cuffable>(suspect).unwrap().can_still_interact);
    assert!(world.get::<Handcuff>(cuffs).unwrap().used);
    // Камень выпал, руки заняты виртуальными предметами.
    let held = world.held_items(suspect);
    assert_eq!(held.len(), 2);
    assert!(held.iter().all(|e| world.get::<VirtualItem>(*e).is_some()));
    assert!(!world.try_pickup(suspect, rock, None, true));
    // Коп снимает.
    try_uncuff(&mut world, suspect, cop);
    run(&mut world, 1.2);
    assert!(!is_cuffed(&world, suspect, false));
    assert!(world.get::<Cuffable>(suspect).unwrap().can_still_interact);
    assert!(world.held_items(suspect).is_empty());
    assert!(world.held_items(cop).contains(&cuffs));
}

#[test]
fn suspect_breaks_out_slowly() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let cop = spawn_at(&mut world, "Person", grid, 2, 2);
    let suspect = spawn_at(&mut world, "Person", grid, 3, 2);
    world.run_tick();
    cuff(&mut world, cop, suspect);
    try_uncuff(&mut world, suspect, suspect);
    run(&mut world, 1.5);
    assert!(is_cuffed(&world, suspect, true));
    run(&mut world, 0.7);
    assert!(!is_cuffed(&world, suspect, false));
}
