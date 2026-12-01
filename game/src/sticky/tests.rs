use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: entity
  id: Sticker
  components:
  - type: Item
  - type: Sticky
    blacklist:
      components:
      - Door
- type: entity
  id: SlowSticker
  components:
  - type: Item
  - type: Sticky
    stickDelay: 2
- type: entity
  id: Crate
- type: entity
  id: DoorTest
  components:
  - type: Door
- type: entity
  id: Person
  components:
  - type: Hands
    startingHands:
      hand_right:
        location: Right
"#;

#[test]
fn sticks_unless_blacklisted_and_waits_for_delay() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "Person", grid, 1, 1);
    let sticker = spawn_at(&mut world, "Sticker", grid, 1, 1);
    let door = spawn_at(&mut world, "DoorTest", grid, 2, 1);
    let crate_entity = spawn_at(&mut world, "Crate", grid, 1, 2);
    assert!(!start_sticking(&mut world, sticker, door, user));
    assert!(start_sticking(&mut world, sticker, crate_entity, user));
    assert_eq!(
        world.get::<Sticky>(sticker).unwrap().stuck_to,
        Some(crate_entity)
    );
    assert_eq!(
        world
            .container(crate_entity, STICKER_SLOT)
            .unwrap()
            .entities(),
        &[sticker]
    );
    // С задержкой — сначала только начало.
    let slow = spawn_at(&mut world, "SlowSticker", grid, 1, 1);
    assert!(start_sticking(&mut world, slow, crate_entity, user));
    assert!(world.get::<Sticky>(slow).unwrap().stuck_to.is_none());
}
