use astrocore_ecs::GameWorldExt;
use astrocore_map::Transform;

use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: entity
  id: Toolbox
  components:
  - type: Item
- type: entity
  id: GoldBar
  components:
  - type: Item
- type: stack
  id: Steel
  spawn: SteelSheet
  maxCount: 2
- type: entity
  id: SteelSheet
  components:
  - type: Item
  - type: Stack
    stackType: Steel
    count: 1
- type: entity
  id: Common
  components:
  - type: RandomSpawner
    prototypes: [ Toolbox ]
    rareChance: 0
- type: entity
  id: AlwaysRare
  components:
  - type: RandomSpawner
    prototypes: [ Toolbox ]
    rarePrototypes: [ GoldBar ]
    rareChance: 1
- type: entity
  id: Never
  components:
  - type: RandomSpawner
    prototypes: [ Toolbox ]
    rareChance: 0
    chance: 0
- type: entity
  id: Table
  components:
  - type: EntityTableSpawner
    table: !type:AllSelector
      children:
      - id: Toolbox
      - id: GoldBar
- type: entity
  id: Sheets
  components:
  - type: EntityTableSpawner
    autoStack: true
    table: !type:AllSelector
      children:
      - id: SteelSheet
        amount: 3
- type: entity
  id: RuleSpawner
  components:
  - type: ConditionalSpawner
    prototypes: [ Toolbox ]
    gameRules: [ Nukeops ]
- type: entity
  id: Nukeops
  components:
  - type: GameRule
- type: entity
  id: Hatchery
  components:
  - type: TimedSpawner
    prototypes: [ Toolbox ]
    intervalSeconds: 2
    minimumEntitiesSpawned: 2
    maximumEntitiesSpawned: 2
- type: entity
  id: Egg
  components:
  - type: TimedDespawn
    lifetime: 0.5
  - type: SpawnOnDespawn
    prototype: GoldBar
"#;

fn count(world: &mut World, prototype: &str) -> usize {
    world
        .query::<&MetaData>()
        .iter(world)
        .filter(|m| m.prototype.as_deref() == Some(prototype))
        .count()
}

fn run(world: &mut World, seconds: f32) {
    let rate = f32::from(world.resource::<GameTime>().tick_rate);
    for _ in 0..(seconds * rate).ceil() as u32 {
        world.run_tick();
    }
}

#[test]
fn random_spawners_pick_common_or_rare_and_go_away() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let spawner = spawn_at(&mut world, "Common", grid, 3, 3);
    spawn_at(&mut world, "AlwaysRare", grid, 4, 4);
    spawn_at(&mut world, "Never", grid, 5, 5);
    world.run_tick();
    assert!(world.get_entity(spawner).is_err());
    assert_eq!(count(&mut world, "Toolbox"), 1);
    assert_eq!(count(&mut world, "GoldBar"), 1);
    assert_eq!(count(&mut world, "Never"), 0);
    // Со сдвигом не дальше 0,2.
    let toolbox = world
        .query::<(Entity, &MetaData)>()
        .iter(&world)
        .find(|(_, m)| m.prototype.as_deref() == Some("Toolbox"))
        .unwrap()
        .0;
    let at = world.world_transform(toolbox).unwrap().position;
    assert!((at - Vec2::new(3.5, 3.5)).abs().max_element() <= 0.2 + 1e-4);
    assert_eq!(world.get::<Transform>(toolbox).unwrap().grid(), Some(grid));
}

#[test]
fn table_spawners_spawn_everything_and_stack_when_asked() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    spawn_at(&mut world, "Table", grid, 3, 3);
    spawn_at(&mut world, "Sheets", grid, 6, 6);
    world.run_tick();
    assert_eq!(count(&mut world, "Table"), 0);
    assert_eq!(count(&mut world, "Toolbox"), 1);
    assert_eq!(count(&mut world, "GoldBar"), 1);
    // Три листа одной кучей, но не больше двух в стопке.
    let mut stacks: Vec<i32> = world
        .query::<(&MetaData, &crate::stack::Stack)>()
        .iter(&world)
        .filter(|(m, _)| m.prototype.as_deref() == Some("SteelSheet"))
        .map(|(_, s)| s.count)
        .collect();
    stacks.sort();
    assert_eq!(stacks, [1, 2]);
}

#[test]
fn conditional_spawner_waits_for_its_game_rule() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let spawner = spawn_at(&mut world, "RuleSpawner", grid, 3, 3);
    assert_eq!(count(&mut world, "Toolbox"), 0);
    let rule = crate::game_ticker::add_game_rule(&mut world, "Nukeops", true).unwrap();
    assert!(crate::game_ticker::start_game_rule(&mut world, rule));
    assert!(is_game_rule_active(&mut world, "Nukeops"));
    assert_eq!(count(&mut world, "Toolbox"), 1);
    // Условный спавнер остаётся.
    assert!(world.get_entity(spawner).is_ok());
    // Правило уже идёт — новый спавнер ставит сразу.
    spawn_at(&mut world, "RuleSpawner", grid, 4, 4);
    assert_eq!(count(&mut world, "Toolbox"), 2);
}

#[test]
fn timed_spawner_fires_on_interval_and_despawn_leaves_something() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    spawn_at(&mut world, "Hatchery", grid, 3, 3);
    spawn_at(&mut world, "Egg", grid, 5, 5);
    run(&mut world, 1.0);
    assert_eq!(count(&mut world, "Toolbox"), 0);
    assert_eq!(count(&mut world, "Egg"), 0);
    assert_eq!(count(&mut world, "GoldBar"), 1);
    run(&mut world, 1.2);
    // Как `Next(2, 2)` в C#: ровно два.
    assert_eq!(count(&mut world, "Toolbox"), 2);
    run(&mut world, 2.0);
    assert_eq!(count(&mut world, "Toolbox"), 4);
}
