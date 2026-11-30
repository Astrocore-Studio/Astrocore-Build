use astrocore_ecs::{GameWorldExt, LifecycleWorldExt, MetaData};
use astrocore_map::TransformWorldExt;
use astrocore_net::{AppearanceValue, AppearanceWorldExt};

use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r##"
- type: techDiscipline
  id: Industrial
  name: research-discipline-industrial
  color: "#eeac34"
  tierPrerequisites:
    1: 0
- type: technology
  id: Mining
  name: research-technology-mining
  discipline: Industrial
  tier: 1
  cost: 1000
  recipeUnlocks: [ Drill ]
- type: technology
  id: DeepMining
  name: research-technology-deep-mining
  discipline: Industrial
  tier: 2
  cost: 2500
  recipeUnlocks: [ BigDrill ]
- type: weightedRandom
  id: TechDiskTierWeights
  weights:
    2: 1
- type: latheRecipe
  id: Drill
  name: drill
- type: latheRecipe
  id: BigDrill
  name: big-drill
- type: entity
  id: Server
  components:
  - type: ResearchServer
  - type: TechnologyDatabase
    supportedDisciplines: [ Industrial ]
- type: entity
  id: PointsDisk
  components:
  - type: Item
  - type: ResearchDisk
- type: entity
  id: EverythingDisk
  components:
  - type: Item
  - type: ResearchDisk
    unlockAllTech: true
- type: entity
  id: TechnologyDisk
  name: technology disk
  components:
  - type: Item
  - type: Appearance
  - type: TechnologyDisk
- type: entity
  parent: TechnologyDisk
  id: TierOneDisk
  components:
  - type: TechnologyDisk
    tier: 1
    discipline: Industrial
- type: entity
  id: DiskTerminal
  components:
  - type: ResearchClient
  - type: DiskConsole
- type: entity
  id: Scientist
  components:
  - type: Item
"##;

fn click(world: &mut World, user: Entity, used: Entity, target: Entity) -> bool {
    let click = world.map_coordinates(target).unwrap();
    let mut event = AfterInteract {
        user,
        used,
        target: Some(target),
        click,
        can_reach: true,
        handled: false,
    };
    world.raise(used, &mut event);
    event.handled
}

fn points(world: &World, server: Entity) -> i32 {
    world.get::<ResearchServer>(server).unwrap().points
}

#[test]
fn points_disk_adds_points_to_server() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let server = spawn_at(&mut world, "Server", grid, 1, 1);
    let user = spawn_at(&mut world, "Scientist", grid, 2, 1);
    let disk = spawn_at(&mut world, "PointsDisk", grid, 2, 1);
    // Не по серверу — ничего.
    assert!(!click(&mut world, user, disk, user));
    assert!(click(&mut world, user, disk, server));
    world.flush_deletions();
    assert!(world.get_entity(disk).is_err());
    assert_eq!(points(&world, server), 1000);
    // «Всё изучить» — сумма цен технологий.
    let everything = spawn_at(&mut world, "EverythingDisk", grid, 2, 1);
    assert_eq!(world.get::<ResearchDisk>(everything).unwrap().points, 3500);
}

#[test]
fn technology_disk_picks_recipe_and_unlocks_it_on_server() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let server = spawn_at(&mut world, "Server", grid, 1, 1);
    let user = spawn_at(&mut world, "Scientist", grid, 2, 1);
    let disk = spawn_at(&mut world, "TierOneDisk", grid, 2, 1);
    let component = world.get::<TechnologyDisk>(disk).unwrap().clone();
    assert_eq!(component.recipes, Some(vec!["Drill".to_owned()]));
    assert_eq!(
        world.appearance(disk, TIER_VISUALS),
        Some(&AppearanceValue::Int(1))
    );
    assert_eq!(
        world.appearance(disk, DISCIPLINE_VISUALS),
        Some(&AppearanceValue::Text("Industrial".into()))
    );
    // Имя дополнено рецептом.
    assert!(
        world
            .get::<crate::name_modifier::NameModifier>(disk)
            .is_some()
    );
    assert_eq!(technology_disk_examine(&world, &component).len(), 2);
    let mut price = PriceCalculation::default();
    world.raise(disk, &mut price);
    assert!(price.handled);
    assert_eq!(price.price, 50.0);
    assert!(click(&mut world, user, disk, server));
    assert_eq!(
        world
            .get::<TechnologyDatabase>(server)
            .unwrap()
            .unlocked_recipes,
        ["Drill"]
    );
    // Уровень по весам: только второй.
    let random = spawn_at(&mut world, "TechnologyDisk", grid, 3, 1);
    let component = world.get::<TechnologyDisk>(random).unwrap();
    assert_eq!(component.tier, Some(2));
    assert_eq!(component.recipes, Some(vec!["BigDrill".to_owned()]));
}

#[test]
fn disk_console_prints_disk_for_points() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let server = spawn_at(&mut world, "Server", grid, 1, 1);
    let console = spawn_at(&mut world, "DiskTerminal", grid, 2, 2);
    modify_server_points(&mut world, server, 1500);
    print_disk(&mut world, console);
    assert_eq!(points(&world, server), 500);
    assert!(world.get::<DiskConsolePrinting>(console).is_some());
    // Пока печатает — второй нельзя; и очков не хватит.
    print_disk(&mut world, console);
    assert_eq!(points(&world, server), 500);
    for _ in 0..40 {
        world.run_tick();
    }
    assert!(world.get::<DiskConsolePrinting>(console).is_none());
    let disks = world
        .query::<&MetaData>()
        .iter(&world)
        .filter(|m| m.prototype.as_deref() == Some("TechnologyDisk"))
        .count();
    assert_eq!(disks, 1);
    print_disk(&mut world, console);
    assert_eq!(points(&world, server), 500);
}
