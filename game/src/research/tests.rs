use astrocore_ecs::{GameWorldExt, LifecycleWorldExt};

use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r##"
- type: material
  id: Steel
- type: material
  id: Plasma
- type: techDiscipline
  id: Industrial
  name: research-discipline-industrial
  color: "#eeac34"
  tierPrerequisites:
    1: 0
    2: 0.5
    3: 0.75
- type: techDiscipline
  id: Arsenal
  name: research-discipline-arsenal
  color: "#dc373b"
  tierPrerequisites:
    1: 0
    2: 0.5
    3: 0.75
- type: technology
  id: Mining
  name: research-technology-mining
  discipline: Industrial
  tier: 1
  cost: 1000
  recipeUnlocks: [ Drill ]
- type: technology
  id: Scanning
  name: research-technology-scanning
  discipline: Industrial
  tier: 1
  cost: 1000
  recipeUnlocks: [ Drill ]
- type: technology
  id: DeepMining
  name: research-technology-deep-mining
  discipline: Industrial
  tier: 2
  cost: 2000
  technologyPrerequisites: [ Mining ]
- type: technology
  id: Bluespace
  name: research-technology-bluespace
  discipline: Industrial
  tier: 3
  cost: 3000
- type: technology
  id: Guns
  name: research-technology-guns
  discipline: Arsenal
  tier: 1
- type: technology
  id: BigGuns
  name: research-technology-big-guns
  discipline: Arsenal
  tier: 2
- type: technology
  id: HugeGuns
  name: research-technology-huge-guns
  discipline: Arsenal
  tier: 3
- type: technology
  id: Secret
  name: research-technology-secret
  discipline: Industrial
  tier: 1
  hidden: true
- type: latheRecipe
  id: Drill
  result: Drill
  materials:
    Plasma: 100
- type: latheRecipe
  id: Wrench
  result: Drill
  materials:
    Steel: 100
- type: latheRecipePack
  id: Basic
  recipes: [ Wrench ]
- type: latheRecipePack
  id: Mining
  recipes: [ Drill ]
- type: entity
  id: Drill
  components:
  - type: Item
- type: entity
  id: Server
  components:
  - type: ResearchServer
    serverName: RDSERVER
  - type: TechnologyDatabase
    supportedDisciplines: [ Industrial, Arsenal ]
- type: entity
  id: Source
  components:
  - type: ResearchClient
  - type: ResearchPointSource
    pointspersecond: 10
    active: true
- type: entity
  id: Console
  components:
  - type: ResearchClient
  - type: ResearchConsole
  - type: TechnologyDatabase
- type: entity
  parent: Console
  id: LockedConsole
  components:
  - type: AccessReader
    access: [["Research"]]
- type: entity
  id: Protolathe
  components:
  - type: MaterialStorage
  - type: Lathe
    staticPacks: [ Basic ]
    dynamicPacks: [ Mining ]
  - type: ResearchClient
  - type: TechnologyDatabase
- type: entity
  id: Scientist
  name: scientist
  components:
  - type: Item
"##;

struct Lab {
    world: World,
    grid: Entity,
    server: Entity,
    console: Entity,
    lathe: Entity,
    user: Entity,
}

fn lab() -> Lab {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let server = spawn_at(&mut world, "Server", grid, 1, 1);
    let console = spawn_at(&mut world, "Console", grid, 2, 2);
    let lathe = spawn_at(&mut world, "Protolathe", grid, 3, 3);
    let user = spawn_at(&mut world, "Scientist", grid, 2, 3);
    Lab {
        world,
        grid,
        server,
        console,
        lathe,
        user,
    }
}

fn db(world: &World, entity: Entity) -> TechnologyDatabase {
    world.get::<TechnologyDatabase>(entity).unwrap().clone()
}

fn points(world: &World, server: Entity) -> i32 {
    world.get::<ResearchServer>(server).unwrap().points
}

#[test]
fn clients_register_and_sources_earn_points() {
    let Lab {
        mut world,
        grid,
        server,
        console,
        lathe,
        ..
    } = lab();
    let source = spawn_at(&mut world, "Source", grid, 4, 4);
    assert_eq!(world.get::<ResearchServer>(server).unwrap().id, 1);
    assert_eq!(
        world.get::<ResearchServer>(server).unwrap().clients,
        [console, lathe, source]
    );
    assert_eq!(client_server(&world, console), Some(server));
    // Базы синхронизированы: дисциплины сервера и карточки по одной на дисциплину.
    let console_db = db(&world, console);
    assert_eq!(console_db.supported_disciplines, ["Industrial", "Arsenal"]);
    assert_eq!(console_db.current_technology_cards.len(), 2);
    assert_eq!(db(&world, lathe), db(&world, server));
    for _ in 0..40 {
        world.run_tick();
    }
    // Первое начисление — сразу, затем раз в секунду.
    assert_eq!(points(&world, server), 20);
    // Второй сервер — следующий номер.
    let second = spawn_at(&mut world, "Server", grid, 5, 5);
    assert_eq!(world.get::<ResearchServer>(second).unwrap().id, 2);
    assert_eq!(servers(&mut world, console), [server, second]);
    // Отключение очищает базу клиента.
    unregister_client(&mut world, console);
    assert_eq!(client_server(&world, console), None);
    assert_eq!(db(&world, console), TechnologyDatabase::default());
    assert!(
        !world
            .get::<ResearchServer>(server)
            .unwrap()
            .clients
            .contains(&console)
    );
    register_client(&mut world, console, second);
    assert_eq!(client_server(&world, console), Some(second));
    // Удалённый сервер отключает клиентов.
    world.delete_entity(second);
    world.flush_deletions();
    assert_eq!(client_server(&world, console), None);
}

#[test]
fn tiers_open_by_share_of_previous_tier_and_lock_out_other_disciplines() {
    let mut world = world_with(PROTOTYPES);
    let protos = research_prototypes(&mut world).clone();
    let industrial = protos.disciplines["Industrial"].clone();
    let arsenal = protos.disciplines["Arsenal"].clone();
    let mut database = TechnologyDatabase {
        supported_disciplines: vec!["Industrial".into(), "Arsenal".into()],
        ..TechnologyDatabase::default()
    };
    assert_eq!(highest_discipline_tier(&protos, &database, &industrial), 1);
    let names =
        |list: Vec<Arc<Technology>>| -> Vec<String> { list.iter().map(|t| t.id.clone()).collect() };
    // Скрытые не доступны; предпосылки и уровень — обязательны.
    assert_eq!(
        names(available_technologies(&protos, &database)),
        ["Guns", "Mining", "Scanning"]
    );
    // Половина первого уровня открывает второй.
    database.unlocked_technologies.push("Mining".into());
    assert_eq!(highest_discipline_tier(&protos, &database, &industrial), 2);
    assert_eq!(
        names(available_technologies(&protos, &database)),
        ["DeepMining", "Guns", "Scanning"]
    );
    // Третий — от 75 % второго; блокировка: главная дисциплина — другая.
    database.unlocked_technologies.push("DeepMining".into());
    assert_eq!(highest_discipline_tier(&protos, &database, &industrial), 3);
    database.main_discipline = Some("Arsenal".into());
    assert_eq!(highest_discipline_tier(&protos, &database, &industrial), 2);
    assert_eq!(highest_discipline_tier(&protos, &database, &arsenal), 1);
}

#[test]
fn console_unlocks_technology_for_points_and_lathes_get_recipes() {
    let Lab {
        mut world,
        server,
        console,
        lathe,
        user,
        ..
    } = lab();
    assert!(!crate::lathe::available_recipes(&mut world, lathe, false).contains(&"Drill".into()));
    // Без очков — нельзя.
    console_unlock(&mut world, console, user, "Mining");
    assert!(!is_technology_unlocked(&world, server, "Mining"));
    modify_server_points(&mut world, server, 2500);
    // Нет предпосылки — нельзя.
    console_unlock(&mut world, console, user, "DeepMining");
    assert!(!is_technology_unlocked(&world, server, "DeepMining"));
    console_unlock(&mut world, console, user, "Mining");
    assert!(is_technology_unlocked(&world, server, "Mining"));
    assert_eq!(points(&world, server), 1500);
    // Списки общие: консоль и фабрикатор видят изученное сразу.
    assert!(is_technology_unlocked(&world, console, "Mining"));
    assert_eq!(db(&world, lathe).unlocked_recipes, ["Drill"]);
    assert_eq!(
        crate::lathe::available_recipes(&mut world, lathe, false),
        ["Drill", "Wrench"]
    );
    // Белый список материалов обновился вместе с базой.
    let whitelist = world
        .get::<crate::materials::MaterialStorage>(lathe)
        .unwrap()
        .material_white_list
        .clone()
        .unwrap();
    assert!(whitelist.contains(&"Plasma".into()));
    // Второй уровень открыт; на третий очков не хватит.
    console_unlock(&mut world, console, user, "DeepMining");
    assert!(!is_technology_unlocked(&world, server, "DeepMining"));
    modify_server_points(&mut world, server, 1000);
    console_unlock(&mut world, console, user, "DeepMining");
    assert!(is_technology_unlocked(&world, server, "DeepMining"));
    assert_eq!(points(&world, server), 500);
}

#[test]
fn tier_three_sets_main_discipline() {
    let Lab {
        mut world,
        server,
        console,
        user,
        ..
    } = lab();
    modify_server_points(&mut world, server, 100_000);
    for tech in ["Mining", "DeepMining", "Bluespace"] {
        console_unlock(&mut world, console, user, tech);
        assert!(is_technology_unlocked(&world, server, tech), "{tech}");
    }
    assert_eq!(
        db(&world, server).main_discipline.as_deref(),
        Some("Industrial")
    );
    // Главная дисциплина — копия: консоль получает её синхронизацией.
    assert_eq!(
        db(&world, console).main_discipline.as_deref(),
        Some("Industrial")
    );
    for tech in ["Guns", "BigGuns", "HugeGuns"] {
        console_unlock(&mut world, console, user, tech);
    }
    assert!(is_technology_unlocked(&world, server, "BigGuns"));
    assert!(!is_technology_unlocked(&world, server, "HugeGuns"));
}

#[test]
fn console_needs_access_and_removing_keeps_shared_recipes() {
    let Lab {
        mut world,
        grid,
        server,
        user,
        ..
    } = lab();
    let locked = spawn_at(&mut world, "LockedConsole", grid, 6, 6);
    modify_server_points(&mut world, server, 5000);
    console_unlock(&mut world, locked, user, "Mining");
    assert!(!is_technology_unlocked(&world, server, "Mining"));
    // Рецепт даёт и другая изученная технология — остаётся.
    add_technology(&mut world, server, "Mining");
    add_technology(&mut world, server, "Scanning");
    assert!(try_remove_technology(&mut world, server, "Mining"));
    assert_eq!(db(&world, server).unlocked_recipes, ["Drill"]);
    assert!(try_remove_technology(&mut world, server, "Scanning"));
    assert!(db(&world, server).unlocked_recipes.is_empty());
    assert!(!try_remove_technology(&mut world, server, "Scanning"));
}
