use astrocore_ecs::{EventWorldExt, GameWorldExt, LifecycleWorldExt, MetaData};
use astrocore_net::AppearanceWorldExt;

use super::*;
use crate::puddle::tests::PROTOTYPES as PUDDLES;
use crate::testing::{spawn_at, station, world_with};

const EXTRA: &str = r##"
- type: material
  id: Steel
  stackEntity: SheetSteel1
- type: stack
  id: Steel
  spawn: SheetSteel1
  maxCount: 30
- type: entity
  id: SheetSteel1
  components:
  - type: Item
  - type: Material
  - type: PhysicalComposition
    materialComposition:
      Steel: 100
  - type: Stack
    stackType: Steel
    count: 1
- type: entity
  id: Recycler
  components:
  - type: MaterialStorage
    insertOnInteract: false
  - type: MaterialReclaimer
    reclaimOnInteract: true
    whitelist:
      components:
      - PhysicalComposition
    blacklist:
      components:
      - Material
- type: entity
  id: Grinder
  components:
  - type: SolutionManager
    solutions: [ GrinderSolution ]
  - type: MaterialReclaimer
    reclaimOnInteract: true
    reclaimMaterials: false
    onlyReclaimDrainable: false
    efficiency: 0.5
    solutionContainerId: solution
- type: entity
  id: GrinderSolution
  components:
  - type: Solution
    id: solution
    solution:
      maxVol: 100
- type: entity
  id: Can
  components:
  - type: Item
  - type: PhysicalComposition
    materialComposition:
      Steel: 150
    chemicalComposition:
      Water: 10
- type: entity
  id: Fruit
  components:
  - type: Item
  - type: Extractable
    grindableSolutionName: food
  - type: SolutionManager
    solutions: [ FruitJuice ]
- type: entity
  id: FruitJuice
  components:
  - type: Solution
    id: food
    solution:
      maxVol: 20
      reagents:
      - ReagentId: Water
        Quantity: 20
- type: entity
  id: Person
  components:
  - type: Hands
- type: entity
  id: Gibber
  components:
  - type: Appearance
  - type: MaterialReclaimer
- type: entity
  id: Victim
  components:
  - type: MobState
  - type: Body
"##;

fn count(world: &mut World, prototype: &str) -> usize {
    world.flush_deletions();
    world
        .query::<&MetaData>()
        .iter(world)
        .filter(|m| m.prototype.as_deref() == Some(prototype))
        .count()
}

fn power(world: &mut World, machine: Entity) {
    world.raise(
        machine,
        &mut PowerChanged {
            powered: true,
            receiving: 0.0,
        },
    );
}

fn setup() -> (World, Entity, Entity) {
    let mut world = world_with(&format!("{PUDDLES}{EXTRA}"));
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "Person", grid, 1, 1);
    (world, grid, user)
}

fn feed(world: &mut World, machine: Entity, item: Entity, user: Entity) -> bool {
    let click = world.map_coordinates(machine).unwrap();
    let mut event = InteractUsing {
        user,
        used: item,
        target: machine,
        click,
        handled: false,
    };
    world.raise(machine, &mut event);
    event.handled
}

#[test]
fn recycler_turns_items_into_material_sheets_after_processing() {
    let (mut world, grid, user) = setup();
    let recycler = spawn_at(&mut world, "Recycler", grid, 3, 3);
    let can = spawn_at(&mut world, "Can", grid, 2, 3);
    // Без питания не берёт.
    assert!(!feed(&mut world, recycler, can, user));
    power(&mut world, recycler);
    // Материал в чёрном списке.
    let sheet = spawn_at(&mut world, "SheetSteel1", grid, 2, 3);
    assert!(!feed(&mut world, recycler, sheet, user));
    assert!(feed(&mut world, recycler, can, user));
    // 150 единиц при скорости 100 — 1,5 с; машина занята.
    assert!((reclaiming_duration(&world, recycler, can) - 1.5).abs() < 1e-6);
    assert!(!can_start(&world, recycler));
    for _ in 0..50 {
        world.run_tick();
    }
    assert!(world.get::<ActiveMaterialReclaimer>(recycler).is_none());
    assert!(world.get_entity(can).is_err() || crate::destructible::is_destroyed(&world, can));
    // Лист, что не взяли, и новый из банки.
    assert_eq!(count(&mut world, "SheetSteel1"), 2);
    assert_eq!(
        world
            .get::<MaterialReclaimer>(recycler)
            .unwrap()
            .items_processed,
        1
    );
    // Вода из состава — лужей (буфера у утилизатора нет).
    assert_eq!(count(&mut world, "Puddle"), 1);
}

#[test]
fn grinder_extracts_juice_into_its_buffer() {
    let (mut world, grid, user) = setup();
    let grinder = spawn_at(&mut world, "Grinder", grid, 3, 3);
    power(&mut world, grinder);
    let fruit = spawn_at(&mut world, "Fruit", grid, 2, 3);
    assert!(feed(&mut world, grinder, fruit, user));
    for _ in 0..20 {
        world.run_tick();
    }
    let buffer = containers::try_get_solution(&mut world, grinder, "solution").unwrap();
    // Раствор переходит целиком: эффективность режет только химический состав, как в SS14.
    assert_eq!(
        containers::solution(&world, buffer).unwrap().volume,
        FixedPoint2::new(20)
    );
}

#[test]
fn broken_reclaimer_cannot_be_enabled() {
    let (mut world, grid, _) = setup();
    let recycler = spawn_at(&mut world, "Recycler", grid, 3, 3);
    power(&mut world, recycler);
    set_broken(&mut world, recycler, true);
    assert!(!set_reclaimer_enabled(&mut world, recycler, true));
    assert!(!can_start(&world, recycler));
    assert!(set_reclaimer_enabled(&mut world, recycler, false));
}

#[test]
fn only_emagged_reclaimer_gibs_creatures() {
    let (mut world, grid, user) = setup();
    let gibber = spawn_at(&mut world, "Gibber", grid, 3, 3);
    power(&mut world, gibber);
    let victim = spawn_at(&mut world, "Victim", grid, 2, 3);
    assert!(!try_start_process_item(&mut world, gibber, victim, None));
    let mut event = crate::emag::GotEmagged::new(user, crate::emag::EmagType::INTERACTION);
    world.raise(gibber, &mut event);
    assert!(event.handled);
    world.add_comp(
        gibber,
        crate::emag::Emagged {
            emag_type: crate::emag::EmagType::INTERACTION,
        },
    );
    assert!(can_damage_and_gib(&world, gibber, victim));
    assert!(try_start_process_item(&mut world, gibber, victim, None));
    for _ in 0..40 {
        world.run_tick();
    }
    assert!(world.get_entity(victim).is_err() || crate::destructible::is_destroyed(&world, victim));
    assert_eq!(
        world.appearance(gibber, VISUALS_BLOODY),
        Some(&astrocore_net::AppearanceValue::Bool(true))
    );
    // Поломка снимает взлом.
    world.raise(gibber, &mut crate::destructible::Broken);
    assert!(world.get::<crate::emag::Emagged>(gibber).is_none());
}
