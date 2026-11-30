use astrocore_ecs::LifecycleWorldExt;
use astrocore_map::ContainerWorldExt;

use super::*;
use crate::cargo::balance;
use crate::stations::add_grid_to_station;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: cargoBounty
  id: JobCarp
  reward: 1000
  group: SalvageJobTier1
  entries:
  - name: carp
    whitelist:
      tags: [ Carp ]
- type: cargoBounty
  id: JobScrap
  reward: 500
  group: SalvageJobTier1
  entries:
  - name: scrap
    whitelist:
      tags: [ Scrap ]
- type: cargoBounty
  id: JobGold
  reward: 3000
  group: SalvageJobTier2
  entries:
  - name: gold
    whitelist:
      tags: [ Gold ]
- type: cargoBounty
  id: StationThing
  reward: 1
  entries:
  - name: thing
    whitelist:
      tags: [ Carp ]
- type: entity
  id: JobBoard
  components:
  - type: SalvageJobBoardConsole
- type: entity
  id: PaperSalvageJobLabel
  components:
  - type: Item
  - type: Paper
- type: entity
  id: Crate
  components:
  - type: EntityStorage
  - type: PaperLabel
    labelSlot:
      whitelist:
        components: [ Paper ]
- type: entity
  id: CarpTooth
  components:
  - type: Item
  - type: Tag
    tags: [ Carp ]
"#;

const JOBS: &str = r#"
type: SalvageJobsData
rankThresholds:
  0:
    title: salvage-job-rank-title-0
    bountyGroup: SalvageJobTier1
  2:
    title: salvage-job-rank-title-1
    bountyGroup: SalvageJobTier2
    unlockedMarket: SalvageJobReward2
maxRank:
  title: salvage-job-rank-title-MAX
  unlockedMarket: SalvageJobRewardMAX
"#;

struct Scene {
    world: World,
    station: Entity,
    grid: Entity,
}

fn scene() -> Scene {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let station_entity = world.spawn_uninitialized();
    for text in [
        "type: StationData\n",
        "type: StationBankAccount\n",
        "type: StationCargoOrderDatabase\n",
        JOBS,
    ] {
        crate::job_specials::add_component_from_node(
            &mut world,
            station_entity,
            &astrocore_data::parse_yaml(text).unwrap(),
            false,
        );
    }
    add_grid_to_station(&mut world, station_entity, grid, None);
    Scene {
        world,
        station: station_entity,
        grid,
    }
}

fn data(world: &World, station: Entity) -> SalvageJobsData {
    world.get::<SalvageJobsData>(station).unwrap().clone()
}

#[test]
fn ranks_open_groups_and_the_last_job_reaches_the_top() {
    let mut s = scene();
    let jobs = data(&s.world, s.station);
    assert_eq!(available_jobs(&s.world, &jobs), ["JobCarp", "JobScrap"]);
    assert_eq!(
        current_rank(&s.world, &jobs).title,
        "salvage-job-rank-title-0"
    );
    assert_eq!(rank_progression(&s.world, &jobs), 0.0);
    let cargo = balance(&s.world, s.station, "Cargo");
    assert!(try_complete_salvage_job(&mut s.world, s.station, "JobCarp"));
    // Чужую группу не выполнить.
    assert!(!try_complete_salvage_job(
        &mut s.world,
        s.station,
        "JobGold"
    ));
    assert!(!try_complete_salvage_job(
        &mut s.world,
        s.station,
        "JobCarp"
    ));
    // Награда — по долям: карго — основная доля.
    assert_eq!(balance(&s.world, s.station, "Cargo") - cargo, 500);
    assert_eq!(rank_progression(&s.world, &data(&s.world, s.station)), 0.5);

    assert!(try_complete_salvage_job(
        &mut s.world,
        s.station,
        "JobScrap"
    ));
    let jobs = data(&s.world, s.station);
    assert_eq!(
        current_rank(&s.world, &jobs).title,
        "salvage-job-rank-title-1"
    );
    assert_eq!(available_jobs(&s.world, &jobs), ["JobGold"]);
    let markets = &s
        .world
        .get::<StationCargoOrderDatabase>(s.station)
        .unwrap()
        .markets;
    assert!(markets.contains(&"SalvageJobReward2".to_owned()));
    // Последний ранг: до числа всех работ его групп (3).
    assert_eq!(rank_progression(&s.world, &jobs), 0.0);

    assert!(try_complete_salvage_job(&mut s.world, s.station, "JobGold"));
    let jobs = data(&s.world, s.station);
    assert_eq!(
        current_rank(&s.world, &jobs).title,
        "salvage-job-rank-title-MAX"
    );
    let markets = &s
        .world
        .get::<StationCargoOrderDatabase>(s.station)
        .unwrap()
        .markets;
    assert!(markets.contains(&"SalvageJobRewardMAX".to_owned()));
}

#[test]
fn printed_label_on_a_full_crate_completes_the_job_when_sold() {
    let mut s = scene();
    let board = spawn_at(&mut s.world, "JobBoard", s.grid, 1, 1);
    on_print_label(&mut s.world, board, "JobGold");
    on_print_label(&mut s.world, board, "JobCarp");
    on_print_label(&mut s.world, board, "JobScrap");
    let labels: Vec<(Entity, JobBoardLabel)> = s
        .world
        .query::<(Entity, &JobBoardLabel)>()
        .iter(&s.world)
        .map(|(e, l)| (e, l.clone()))
        .collect();
    // Чужую группу не напечатать, вторая — на паузе.
    assert_eq!(labels.len(), 1);
    assert_eq!(labels[0].1.job_id.as_deref(), Some("JobCarp"));

    let crate_entity = spawn_at(&mut s.world, "Crate", s.grid, 2, 2);
    assert!(crate::item_slots::insert(
        &mut s.world,
        crate_entity,
        crate::labels::PAPER_LABEL_SLOT,
        labels[0].0
    ));
    assert!(fulfills_salvage_job(&s.world, crate_entity, None).is_none());
    let tooth = spawn_at(&mut s.world, "CarpTooth", s.grid, 2, 2);
    s.world
        .insert_into_container(
            tooth,
            crate_entity,
            crate::entity_storage::ENTITY_STORAGE_CONTAINER,
        )
        .unwrap();
    assert_eq!(
        fulfills_salvage_job(&s.world, crate_entity, None).as_deref(),
        Some("JobCarp")
    );
    assert!(crate::cargo_orders::sell_goods(
        &mut s.world,
        s.station,
        &[(crate_entity, None, 1.0)]
    ));
    s.world.flush_deletions();
    assert_eq!(data(&s.world, s.station).completed_jobs, ["JobCarp"]);
}
