use astrocore_ecs::{GameTime, GameWorldExt, LifecycleWorldExt, MetaData};

use super::*;
use crate::hands::HandsWorldExt;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: reagent
  id: Nutriment
- type: tool
  id: Slicing
  name: tool-quality-slicing-name
- type: entity
  id: Human
  components:
  - type: ComplexInteraction
  - type: DoAfter
  - type: Hands
    startingHands:
      hand_right:
        location: Right
- type: entity
  id: Knife
  components:
  - type: Item
  - type: Tool
    qualities: [ Slicing ]
- type: entity
  id: Bread
  components:
  - type: Item
  - type: Solution
    id: food
    solution:
      maxVol: 40
      reagents:
      - ReagentId: Nutriment
        Quantity: 20
  - type: ToolRefinable
    qualityNeeded: Slicing
    refineTime: 1
    verbText: refined-slice-verb-name
    refineResult:
    - id: BreadSlice
      amount: 4
  - type: ToolRefinableSolution
- type: entity
  id: BreadSlice
  components:
  - type: Item
  - type: Solution
    id: food
    solution:
      maxVol: 10
      reagents:
      - ReagentId: Nutriment
        Quantity: 1
- type: entity
  id: Mouse
  components:
  - type: MobState
  - type: ToolRefinable
    qualityNeeded: Slicing
    refineResult:
    - id: BreadSlice
"#;

fn run(world: &mut World, seconds: f32) {
    let rate = f32::from(world.resource::<GameTime>().tick_rate);
    for _ in 0..(seconds * rate).ceil() as u32 {
        world.run_tick();
    }
}

fn slices(world: &mut World) -> Vec<Entity> {
    world
        .query::<(Entity, &MetaData)>()
        .iter(world)
        .filter(|(_, m)| m.prototype.as_deref() == Some("BreadSlice"))
        .map(|(e, _)| e)
        .collect()
}

fn use_on(world: &mut World, user: Entity, tool: Entity, target: Entity) -> bool {
    let mut event = InteractUsing {
        user,
        used: tool,
        target,
        click: world.map_coordinates(target).unwrap(),
        handled: false,
    };
    world.raise(target, &mut event);
    event.handled
}

#[test]
fn slicing_spawns_results_and_splits_the_solution_evenly() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "Human", grid, 2, 2);
    let knife = spawn_at(&mut world, "Knife", grid, 2, 2);
    assert!(world.try_pickup_any_hand(user, knife, false));
    let bread = spawn_at(&mut world, "Bread", grid, 3, 2);
    assert!(use_on(&mut world, user, knife, bread));
    run(&mut world, 1.2);
    world.flush_deletions();
    assert!(world.get_entity(bread).is_err());
    let list = slices(&mut world);
    assert_eq!(list.len(), 4);
    // Прежний раствор ломтя выливается; каждому — четверть хлеба.
    for slice in list {
        let soln = containers::try_get_solution(&mut world, slice, "food").unwrap();
        let solution = containers::solution(&world, soln).unwrap();
        assert_eq!(solution.volume, FixedPoint2::new(5));
    }
}

#[test]
fn living_things_are_not_refined_and_verbs_need_the_quality() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "Human", grid, 2, 2);
    let knife = spawn_at(&mut world, "Knife", grid, 2, 2);
    assert!(world.try_pickup_any_hand(user, knife, false));
    let mouse = spawn_at(&mut world, "Mouse", grid, 3, 2);
    assert!(!use_on(&mut world, user, knife, mouse));
    assert!(attempt(&mut world, mouse, Some(knife)).cancelled);
    // Глагол хлеба без ножа недоступен.
    let bread = spawn_at(&mut world, "Bread", grid, 3, 2);
    let mut event = GetVerbs {
        kind: VerbKind::Interaction,
        user,
        target: bread,
        using: None,
        can_interact: true,
        can_complex_interact: true,
        can_access: true,
        verbs: Vec::new(),
    };
    world.raise(bread, &mut event);
    assert_eq!(event.verbs.len(), 1);
    assert!(event.verbs[0].disabled);
    event.verbs.clear();
    event.using = Some(knife);
    world.raise(bread, &mut event);
    assert!(!event.verbs[0].disabled);
}
