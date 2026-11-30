use astrocore_ecs::LifecycleWorldExt;
use astrocore_map::ContainerWorldExt;

use super::*;
use crate::hands::HandsWorldExt;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: stack
  id: Fulton
  spawn: Fulton1
  maxCount: 10
- type: entity
  id: Fulton
  components:
  - type: Item
  - type: Fulton
  - type: Stack
    stackType: Fulton
    count: 2
- type: entity
  id: Fulton1
  parent: Fulton
  components:
  - type: Stack
    stackType: Fulton
    count: 1
- type: entity
  id: FultonBeacon
  components:
  - type: Item
  - type: Appearance
  - type: Physics
    bodyType: Dynamic
  - type: Foldable
    folded: true
  - type: FultonBeacon
- type: entity
  id: FultonEffect
  components:
  - type: TimedDespawn
    lifetime: 60
- type: entity
  id: Ore
  components:
  - type: Item
- type: entity
  id: Rock
  components:
  - type: Transform
    anchored: true
  - type: Item
- type: entity
  id: Box
  components:
  - type: EntityStorage
- type: entity
  id: Miner
  components:
  - type: DoAfter
  - type: Hands
    startingHands:
      hand_right:
        location: Right
"#;

struct Scene {
    world: World,
    grid: Entity,
    miner: Entity,
    fulton: Entity,
    beacon: Entity,
}

fn scene() -> Scene {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let miner = spawn_at(&mut world, "Miner", grid, 2, 2);
    let fulton = spawn_at(&mut world, "Fulton", grid, 2, 2);
    assert!(world.try_pickup_any_hand(miner, fulton, true));
    let beacon = spawn_at(&mut world, "FultonBeacon", grid, 12, 12);
    Scene {
        world,
        grid,
        miner,
        fulton,
        beacon,
    }
}

fn click(s: &mut Scene, target: Entity) -> bool {
    let mut event = AfterInteract {
        user: s.miner,
        used: s.fulton,
        target: Some(target),
        click: s.world.map_coordinates(target).unwrap(),
        can_reach: true,
        handled: false,
    };
    s.world.raise(s.fulton, &mut event);
    event.handled
}

fn run(world: &mut World, seconds: f32) {
    let rate = f32::from(world.resource::<GameTime>().tick_rate);
    for _ in 0..(seconds * rate).ceil() as u32 {
        world.run_tick();
    }
}

fn beacon_of(s: &Scene) -> Option<Entity> {
    s.world.get::<Fulton>(s.fulton).unwrap().beacon
}

#[test]
fn fulton_links_only_to_an_unfolded_beacon() {
    let mut s = scene();
    let beacon = s.beacon;
    click(&mut s, beacon);
    assert_eq!(beacon_of(&s), None);
    crate::foldable::set_folded(&mut s.world, s.beacon, false, None);
    let beacon = s.beacon;
    click(&mut s, beacon);
    assert_eq!(beacon_of(&s), Some(s.beacon));
    crate::foldable::set_folded(&mut s.world, s.beacon, true, None);
    let beacon = s.beacon;
    click(&mut s, beacon);
    assert_eq!(beacon_of(&s), None);
}

#[test]
fn fultoned_cargo_flies_to_the_beacon_after_the_timer() {
    let mut s = scene();
    crate::foldable::set_folded(&mut s.world, s.beacon, false, None);
    let beacon = s.beacon;
    click(&mut s, beacon);
    let ore = spawn_at(&mut s.world, "Ore", s.grid, 3, 2);
    assert!(click(&mut s, ore));
    run(&mut s.world, 3.2);
    let fultoned = s.world.get::<Fultoned>(ore).cloned().expect("шар привязан");
    let effect = fultoned.effect.expect("шар над целью");
    assert_eq!(s.world.parent(effect), Some(ore));
    assert_eq!(s.world.stack_count(s.fulton), 1);
    // Уже на шаре — второй не привязать.
    assert!(!click(&mut s, ore));
    run(&mut s.world, 45.0);
    assert!(s.world.get::<Fultoned>(ore).is_none());
    assert!(s.world.get_entity(effect).is_err());
    let at = s.world.world_transform(ore).unwrap().position;
    let beacon_at = s.world.world_transform(s.beacon).unwrap().position;
    assert!((at - beacon_at).length() <= 1.5 + 1e-3);
}

#[test]
fn fulton_needs_a_beacon_and_a_loose_target_and_can_be_taken_off() {
    let mut s = scene();
    let ore = spawn_at(&mut s.world, "Ore", s.grid, 3, 2);
    // Без маяка — нельзя.
    assert!(!click(&mut s, ore));
    crate::foldable::set_folded(&mut s.world, s.beacon, false, None);
    let beacon = s.beacon;
    click(&mut s, beacon);
    let rock = spawn_at(&mut s.world, "Rock", s.grid, 3, 3);
    assert!(!click(&mut s, rock));

    assert!(click(&mut s, ore));
    run(&mut s.world, 3.2);
    unfulton(&mut s.world, ore);
    assert!(s.world.get::<Fultoned>(ore).is_none());
    // Положили в ящик — шар пропал.
    let other = spawn_at(&mut s.world, "Ore", s.grid, 2, 3);
    assert!(click(&mut s, other));
    run(&mut s.world, 3.2);
    assert!(s.world.get::<Fultoned>(other).is_some());
    let boxed = spawn_at(&mut s.world, "Box", s.grid, 2, 3);
    s.world
        .insert_into_container(
            other,
            boxed,
            crate::entity_storage::ENTITY_STORAGE_CONTAINER,
        )
        .unwrap();
    assert!(s.world.get::<Fultoned>(other).is_none());
    s.world.flush_deletions();
}
