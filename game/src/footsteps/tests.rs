use astrocore_ecs::GameWorldExt;

use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: tile
  id: Plating
  footstepSounds:
    collection: FootstepPlating
  barestepSounds:
    collection: BarestepHard
- type: reagent
  id: Water
  footstepSound:
    collection: FootstepWater
- type: tag
  id: FootstepSound
- type: entity
  id: Puddle
  components:
  - type: Transform
    anchored: true
  - type: Puddle
  - type: Solution
    id: puddle
- type: entity
  id: Walker
  components:
  - type: Tag
    tags: [ FootstepSound ]
  - type: InputMover
  - type: MobMover
  - type: Inventory
  - type: Physics
    bodyType: KinematicController
- type: entity
  id: ClownShoes
  components:
  - type: Item
  - type: Clothing
    slots: [ FEET ]
  - type: FootstepModifier
    footstepSoundCollection:
      collection: FootstepClown
"#;

fn setup() -> (World, Entity) {
    let mut world = world_with(PROTOTYPES);
    world
        .resource_mut::<TileDefinitions>()
        .register("Plating", None, 1);
    let grid = station(&mut world);
    (world, grid)
}

fn collection(sound: Option<SoundSpecifier>) -> Option<String> {
    match sound? {
        SoundSpecifier::Collection { collection, .. } => Some(collection),
        SoundSpecifier::Path { path, .. } => Some(path),
    }
}

#[test]
fn step_sound_comes_from_feet_shoes_puddle_or_tile() {
    let (mut world, grid) = setup();
    let walker = spawn_at(&mut world, "Walker", grid, 2, 2);
    // Босиком — звук босых ног тайла.
    assert_eq!(
        collection(footstep_sound(&mut world, walker)).as_deref(),
        Some("BarestepHard")
    );
    // Лужа на клетке звучит реагентом.
    let coord = TileCoord::new(2, 2, 0);
    let tile = astrocore_map::TileRef {
        grid,
        coord,
        tile: world.get::<MapGrid>(grid).unwrap().tile(coord),
    };
    let water = crate::solution::Solution::of("Water", crate::fixed_point::FixedPoint2::new(10));
    crate::puddle::try_spill_at_tile(&mut world, tile, &water, false, true).unwrap();
    assert_eq!(
        collection(footstep_sound(&mut world, walker)).as_deref(),
        Some("FootstepWater")
    );
    // Свой звук важнее всего.
    world.entity_mut(walker).insert(FootstepModifier {
        footstep_sound_collection: Some(SoundSpecifier::Collection {
            collection: "FootstepClown".into(),
            params: Default::default(),
        }),
    });
    assert_eq!(
        collection(footstep_sound(&mut world, walker)).as_deref(),
        Some("FootstepClown")
    );
}

#[test]
fn steps_are_counted_by_distance() {
    let (mut world, grid) = setup();
    let walker = spawn_at(&mut world, "Walker", grid, 2, 2);
    world.get_mut::<InputMover>(walker).unwrap().held = MoveButtons::RIGHT;
    world.run_tick();
    // Первый шаг звучит сразу.
    let first = *world.get::<FootstepTracker>(walker).unwrap();
    assert!(first.distance < 0.5);
    world
        .set_local_position(walker, Vec2::new(3.5, 2.5))
        .unwrap();
    world.get_mut::<InputMover>(walker).unwrap().held = MoveButtons::RIGHT;
    world.run_tick();
    let tracker = *world.get::<FootstepTracker>(walker).unwrap();
    assert!(tracker.distance >= 0.9 && tracker.distance < 2.0);
}
