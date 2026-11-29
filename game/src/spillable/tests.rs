use astrocore_map::TileCoord;

use super::*;
use crate::hands::HandsWorldExt;
use crate::inventory::SlotFlags;
use crate::solution_container::tests::PROTOTYPES as SOLUTIONS;
use crate::testing::{spawn_at, station, world_with};
use crate::verbs::VerbWorldExt;

const EXTRA: &str = r#"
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
  parent: Beaker
  id: Cup
  components:
  - type: Spillable
    solution: beaker
  - type: Solution
    solution:
      reagents:
      - ReagentId: Water
        Quantity: 40
- type: entity
  parent: Cup
  id: ClosedCup
  components:
  - type: Openable
- type: entity
  parent: Cup
  id: Bucket
  components:
  - type: SpillWhenWorn
    solution: beaker
- type: entity
  id: Person
  components:
  - type: Hands
  - type: Reactive
"#;

fn setup() -> (World, Entity, Entity) {
    let mut world = world_with(&format!("{SOLUTIONS}{EXTRA}"));
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "Person", grid, 1, 1);
    world.add_hand(user, "right", crate::hands::Hand::default());
    (world, grid, user)
}

fn volume(world: &World, entity: Entity) -> FixedPoint2 {
    containers::solution(world, entity).unwrap().volume
}

fn puddle_volume(world: &mut World, grid: Entity, x: i32, y: i32) -> FixedPoint2 {
    let puddle = crate::puddle::puddle_at(world, grid, TileCoord::new(x, y, 0)).expect("лужа");
    crate::puddle::current_volume(world, puddle)
}

#[test]
fn spill_verb_pours_everything_unless_closed() {
    let (mut world, grid, user) = setup();
    let closed = spawn_at(&mut world, "ClosedCup", grid, 1, 1);
    assert!(world.try_pickup(user, closed, None, false));
    assert!(
        world
            .local_verbs(closed, user, &[VerbKind::Other])
            .is_empty()
    );
    assert!(world.try_drop(user, "right", None, false));

    let cup = spawn_at(&mut world, "Cup", grid, 2, 2);
    assert!(world.try_pickup(user, cup, None, false));
    let verbs = world.local_verbs(cup, user, &[VerbKind::Other]);
    let verb = verbs.first().expect("глагол «вылить»").clone();
    world.execute_verb(&verb, user, cup);
    assert_eq!(volume(&world, cup), FixedPoint2::ZERO);
    assert_eq!(puddle_volume(&mut world, grid, 1, 1), FixedPoint2::new(40));
}

#[test]
fn landing_splashes_the_cup_out() {
    let (mut world, grid, _) = setup();
    let cup = spawn_at(&mut world, "Cup", grid, 6, 6);
    world.raise(
        cup,
        &mut Land {
            user: None,
            play_sound: false,
        },
    );
    assert_eq!(volume(&world, cup), FixedPoint2::ZERO);
    assert_eq!(puddle_volume(&mut world, grid, 6, 6), FixedPoint2::new(40));
}

#[test]
fn melee_hits_splash_a_quarter_capped_at_twenty() {
    let (mut world, grid, user) = setup();
    let cup = spawn_at(&mut world, "Cup", grid, 1, 1);
    let target = spawn_at(&mut world, "Person", grid, 2, 1);
    let mut hit = MeleeHit {
        hit_entities: vec![target],
        user,
        weapon: cup,
        base_damage: Default::default(),
        bonus_damage: Default::default(),
        modifiers_list: Vec::new(),
        direction: None,
        hit_sound_override: None,
        handled: false,
    };
    world.raise(cup, &mut hit);
    assert!(hit.handled);
    // Четверть от вместимости 60 — 15.
    assert_eq!(volume(&world, cup), FixedPoint2::new(25));
}

#[test]
fn worn_buckets_pour_onto_the_wearer() {
    let (mut world, grid, user) = setup();
    let bucket = spawn_at(&mut world, "Bucket", grid, 3, 3);
    world.raise(
        bucket,
        &mut Equipped {
            wearer: user,
            item: bucket,
            slot: "head".into(),
            slot_flags: SlotFlags(0),
        },
    );
    assert_eq!(volume(&world, bucket), FixedPoint2::ZERO);
    assert!(world.get::<SpillWhenWorn>(bucket).unwrap().is_worn);
    let mut attempt = SolutionAccessAttempt {
        solution_name: "beaker".into(),
        cancelled: false,
    };
    world.raise(bucket, &mut attempt);
    assert!(attempt.cancelled);
}
