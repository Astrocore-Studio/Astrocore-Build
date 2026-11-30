use astrocore_ecs::GameWorldExt;
use astrocore_net::{AppearanceValue, AppearanceWorldExt};

use super::*;
use crate::entity_storage::EntityStorageWorldExt;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: entity
  id: Beacon
  components:
  - type: Item
  - type: Appearance
  - type: Physics
    bodyType: Dynamic
  - type: Fixtures
    fixtures:
      fix1:
        shape: !type:PhysShapeAabb
          bounds: "-0.25,-0.4,0.25,0.1"
        density: 20
        mask: [ Impassable ]
  - type: Foldable
    folded: true
- type: entity
  id: BodyBag
  components:
  - type: Appearance
  - type: Physics
    bodyType: Dynamic
  - type: EntityStorage
  - type: Foldable
- type: entity
  id: Wall
  components:
  - type: Transform
    anchored: true
  - type: Physics
    bodyType: Static
  - type: Fixtures
    fixtures:
      fix1:
        shape: !type:PhysShapeAabb
          bounds: "-0.5,-0.5,0.5,0.5"
        layer: [ WallLayer ]
        mask: [ FullTileMask ]
- type: entity
  id: Person
  components:
  - type: Hands
    startingHands:
      hand_right:
        location: Right
"#;

#[test]
fn folding_toggles_state_and_appearance() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let beacon = spawn_at(&mut world, "Beacon", grid, 2, 2);
    assert!(is_folded(&world, beacon));
    assert_eq!(
        world.appearance(beacon, FOLDED_VISUALS),
        Some(&AppearanceValue::Bool(true))
    );
    assert!(try_toggle_fold(&mut world, beacon, None));
    assert!(!is_folded(&world, beacon));
    assert_eq!(
        world.appearance(beacon, FOLDED_VISUALS),
        Some(&AppearanceValue::Bool(false))
    );
    // То же состояние — не меняется.
    assert!(!try_set_folded(&mut world, beacon, false, None));
}

#[test]
fn folded_storage_stays_shut_and_unfolded_cannot_be_pocketed() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let person = spawn_at(&mut world, "Person", grid, 1, 1);
    let bag = spawn_at(&mut world, "BodyBag", grid, 2, 2);
    assert!(try_set_folded(&mut world, bag, true, None));
    assert!(!world.try_open_storage(person, bag, true));
    assert!(try_set_folded(&mut world, bag, false, None));
    assert!(world.try_open_storage(person, bag, true));

    // Разложенный маяк в руку не взять.
    let beacon = spawn_at(&mut world, "Beacon", grid, 3, 3);
    try_set_folded(&mut world, beacon, false, None);
    assert!(!crate::hands::HandsWorldExt::try_pickup_any_hand(
        &mut world, person, beacon, true
    ));
    try_set_folded(&mut world, beacon, true, None);
    assert!(crate::hands::HandsWorldExt::try_pickup_any_hand(
        &mut world, person, beacon, true
    ));
    // В руке — не сложить и не разложить.
    assert!(!try_toggle_fold(&mut world, beacon, Some(person)));

    // На клетке со стеной — нельзя.
    let other = spawn_at(&mut world, "Beacon", grid, 5, 5);
    spawn_at(&mut world, "Wall", grid, 5, 5);
    world.run_tick();
    assert!(!try_toggle_fold(&mut world, other, None));
}
