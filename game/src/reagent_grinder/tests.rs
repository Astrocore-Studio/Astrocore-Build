use astrocore_ecs::{GameWorldExt, LifecycleWorldExt};
use astrocore_map::{ContainerWorldExt, TransformWorldExt};
use astrocore_net::AppearanceValue;

use super::*;
use crate::hands::HandsWorldExt;
use crate::solution_container::tests::PROTOTYPES as SOLUTIONS;
use crate::testing::{spawn_at, station, world_with};

const EXTRA: &str = r#"
- type: stack
  id: Steel
  name: stack-steel
  maxCount: 30
- type: entity
  parent: Beaker
  id: GrinderBeaker
  components:
  - type: FitsInDispenser
    solution: beaker
- type: entity
  id: Apple
  components:
  - type: Item
  - type: Solution
    id: food
    solution:
      reagents:
      - ReagentId: Water
        Quantity: 10
  - type: Extractable
    grindableSolutionName: food
    juiceSolution:
      reagents:
      - ReagentId: Ethanol
        Quantity: 5
- type: entity
  id: SteelSheet
  components:
  - type: Item
  - type: Stack
    stackType: Steel
    count: 5
  - type: Solution
    id: steel
    solution:
      reagents:
      - ReagentId: Ethanol
        Quantity: 20
  - type: Extractable
    grindableSolutionName: steel
- type: entity
  id: Grinder
  components:
  - type: ReagentGrinder
  - type: Appearance
  - type: ItemSlots
    slots:
      beakerSlot:
        whitelist:
          components:
          - FitsInDispenser
- type: entity
  id: Mortar
  components:
  - type: Item
  - type: Solution
    solution:
      maxVol: 12
  - type: HandheldGrinder
    finishedPopup: handheld-grinder-grinded
    doAfterDuration: 1
- type: entity
  id: Human
  components:
  - type: ComplexInteraction
  - type: DoAfter
  - type: Hands
    startingHands:
      hand_right:
        location: Right
"#;

fn run(world: &mut World, seconds: f32) {
    let rate = f32::from(world.resource::<GameTime>().tick_rate);
    for _ in 0..(seconds * rate).ceil() as u32 {
        world.run_tick();
    }
}

fn setup() -> (World, Entity) {
    let mut world = world_with(&format!("{SOLUTIONS}{EXTRA}"));
    let grid = station(&mut world);
    (world, grid)
}

fn grinder_with_beaker(world: &mut World, grid: Entity) -> (Entity, Entity) {
    let grinder = spawn_at(world, "Grinder", grid, 5, 5);
    let beaker = spawn_at(world, "GrinderBeaker", grid, 5, 5);
    assert!(crate::item_slots::insert(
        world,
        grinder,
        BEAKER_SLOT,
        beaker
    ));
    (grinder, beaker)
}

fn put(world: &mut World, grinder: Entity, item: Entity) {
    world
        .insert_into_container(item, grinder, INPUT_CONTAINER)
        .unwrap();
}

fn quantity(world: &mut World, beaker: Entity, reagent: &str) -> FixedPoint2 {
    let soln = containers::fits_in_dispenser_solution(world, beaker).unwrap();
    containers::solution(world, soln)
        .unwrap()
        .contents
        .iter()
        .filter(|(id, _)| id.prototype == reagent)
        .fold(FixedPoint2::ZERO, |sum, (_, q)| sum + *q)
}

#[test]
fn grinding_fills_the_beaker_and_processes_as_much_of_a_stack_as_fits() {
    let (mut world, grid) = setup();
    let (grinder, beaker) = grinder_with_beaker(&mut world, grid);
    assert_eq!(
        world.appearance(grinder, BEAKER_ATTACHED),
        Some(&AppearanceValue::Bool(true))
    );
    assert!(world.get::<InsideReagentGrinder>(beaker).is_some());
    let apple = spawn_at(&mut world, "Apple", grid, 5, 5);
    let steel = spawn_at(&mut world, "SteelSheet", grid, 5, 5);
    put(&mut world, grinder, apple);
    put(&mut world, grinder, steel);
    start_grinder(&mut world, grinder, GrinderProgram::Grind);
    assert!(is_active(&world, grinder));
    assert!(world.get::<crate::jittering::Jittering>(grinder).is_some());
    // Пока работает, ничего не вынуть.
    assert!(world.remove_from_container(apple, None).is_err());
    assert!(world.remove_from_container(beaker, None).is_err());
    run(&mut world, 4.0);
    world.flush_deletions();
    assert!(!is_active(&world, grinder));
    assert!(world.get::<crate::jittering::Jittering>(grinder).is_none());
    // Яблоко — 10 воды; из 5 листов (по 20) в оставшиеся 50 влезают два.
    assert!(world.get_entity(apple).is_err());
    assert_eq!(quantity(&mut world, beaker, "Water"), FixedPoint2::new(10));
    assert_eq!(
        quantity(&mut world, beaker, "Ethanol"),
        FixedPoint2::new(40)
    );
    assert_eq!(world.stack_count(steel), 3);
}

#[test]
fn juicing_needs_juice_from_everything_and_auto_mode_starts_on_insert() {
    let (mut world, grid) = setup();
    let (grinder, beaker) = grinder_with_beaker(&mut world, grid);
    let steel = spawn_at(&mut world, "SteelSheet", grid, 5, 5);
    put(&mut world, grinder, steel);
    start_grinder(&mut world, grinder, GrinderProgram::Juice);
    assert!(!is_active(&world, grinder), "лист не выжать");
    let _ = world.remove_from_container(steel, None);
    world.get_mut::<ReagentGrinder>(grinder).unwrap().auto_mode = GrinderAutoMode::Juice;
    let apple = spawn_at(&mut world, "Apple", grid, 5, 5);
    put(&mut world, grinder, apple);
    assert!(is_active(&world, grinder));
    assert_eq!(
        world.get::<ReagentGrinder>(grinder).unwrap().program,
        Some(GrinderProgram::Juice)
    );
    run(&mut world, 4.0);
    world.flush_deletions();
    assert_eq!(quantity(&mut world, beaker, "Ethanol"), FixedPoint2::new(5));
    assert_eq!(quantity(&mut world, beaker, "Water"), FixedPoint2::ZERO);
    // Без мензурки не запустить.
    let _ = world.remove_from_container(beaker, None);
    assert_eq!(
        world.appearance(grinder, BEAKER_ATTACHED),
        Some(&AppearanceValue::Bool(false))
    );
    let apple = spawn_at(&mut world, "Apple", grid, 5, 5);
    put(&mut world, grinder, apple);
    assert!(!is_active(&world, grinder));
}

#[test]
fn mortar_grinds_one_item_and_spills_the_overflow() {
    let (mut world, grid) = setup();
    let user = spawn_at(&mut world, "Human", grid, 2, 2);
    let mortar = spawn_at(&mut world, "Mortar", grid, 2, 2);
    let steel = spawn_at(&mut world, "SteelSheet", grid, 2, 2);
    assert!(world.try_pickup_any_hand(user, steel, false));
    let mut event = InteractUsing {
        user,
        used: steel,
        target: mortar,
        click: world.map_coordinates(mortar).unwrap(),
        handled: false,
    };
    world.raise(mortar, &mut event);
    assert!(event.handled);
    run(&mut world, 0.5);
    assert_eq!(world.stack_count(steel), 5, "ещё мелет");
    run(&mut world, 0.6);
    // Один лист — 20 спирта; в ступке 12, остальное проливается.
    assert_eq!(world.stack_count(steel), 4);
    let soln = containers::try_get_solution(&mut world, mortar, "solution").unwrap();
    assert_eq!(
        containers::solution(&world, soln).unwrap().volume,
        FixedPoint2::new(12)
    );
    // Яблоко ступкой «не выжать» — нужна программа сока; измельчить — можно.
    let apple = spawn_at(&mut world, "Apple", grid, 2, 2);
    assert!(can_handheld_be_used(&mut world, mortar, apple).is_ok());
    world.get_mut::<HandheldGrinder>(mortar).unwrap().program = GrinderProgram::Juice;
    assert!(can_handheld_be_used(&mut world, mortar, steel).is_err());
}
