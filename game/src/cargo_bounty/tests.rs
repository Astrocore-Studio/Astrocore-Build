use astrocore_ecs::{GameWorldExt, LifecycleWorldExt};
use astrocore_map::ContainerWorldExt;

use super::*;
use crate::cargo::{StationBankAccount, balance};
use crate::stations::add_grid_to_station;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: nameIdentifierGroup
  id: Bounty
  minValue: 0
  maxValue: 999
- type: cargoBounty
  id: BountyBread
  reward: 2000
  description: bounty-description-bread
  entries:
  - name: bounty-item-bread
    amount: 3
    whitelist:
      tags: [ Bread ]
    blacklist:
      tags: [ Slice ]
- type: cargoBounty
  id: BountyMouse
  reward: 500
  idPrefix: CC
  entries:
  - name: bounty-item-mouse
    whitelist:
      components: [ MobState ]
  - name: bounty-item-bread
    whitelist:
      tags: [ Bread ]
- type: cargoBounty
  id: BountyCarrot
  reward: 100
  entries:
  - name: bounty-item-carrot
    whitelist:
      tags: [ Carrot ]
- type: cargoBounty
  id: SalvageThing
  reward: 1
  group: SalvageJobTier1
  entries:
  - whitelist:
      tags: [ Carrot ]
- type: entity
  id: BountyConsole
  components:
  - type: CargoBountyConsole
  - type: AccessReader
    access: [ [ Cargo ] ]
- type: entity
  id: PaperCargoBountyManifest
  components:
  - type: Item
  - type: Paper
  - type: CargoBountyLabel
- type: entity
  id: Crate
  components:
  - type: EntityStorage
  - type: StaticPrice
    price: 50
  - type: PaperLabel
    labelSlot:
      whitelist:
        components: [ Paper ]
- type: entity
  id: Bread
  components:
  - type: Item
  - type: Tag
    tags: [ Bread ]
  - type: StaticPrice
    price: 10
- type: entity
  id: BreadSlice
  components:
  - type: Item
  - type: Tag
    tags: [ Bread, Slice ]
- type: entity
  id: Mouse
  components:
  - type: Item
  - type: MobState
- type: entity
  id: Cargonian
  components:
  - type: Access
    tags: [ Cargo ]
"#;

struct Scene {
    world: World,
    station: Entity,
    grid: Entity,
}

fn scene(max: usize) -> Scene {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let station_entity = world.spawn_uninitialized();
    for text in [
        "type: StationData\n".to_owned(),
        "type: StationBankAccount\n".to_owned(),
        format!("type: StationCargoBountyDatabase\nmaxBounties: {max}\n"),
    ] {
        crate::job_specials::add_component_from_node(
            &mut world,
            station_entity,
            &astrocore_data::parse_yaml(&text).unwrap(),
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

fn bounties(world: &World, station: Entity) -> Vec<CargoBountyData> {
    world
        .get::<StationCargoBountyDatabase>(station)
        .unwrap()
        .bounties
        .clone()
}

fn database(
    world: &mut World,
    station: Entity,
) -> bevy_ecs::world::Mut<'_, StationCargoBountyDatabase> {
    world
        .get_mut::<StationCargoBountyDatabase>(station)
        .unwrap()
}

/// Ящик с манифестом награды `bounty` и предметами.
fn labelled_crate(s: &mut Scene, bounty: &CargoBountyData, items: &[&str]) -> Entity {
    let crate_entity = spawn_at(&mut s.world, "Crate", s.grid, 2, 2);
    let label = spawn_at(&mut s.world, "PaperCargoBountyManifest", s.grid, 2, 2);
    setup_bounty_label(&mut s.world, label, s.station, bounty);
    assert!(crate::item_slots::insert(
        &mut s.world,
        crate_entity,
        PAPER_LABEL_SLOT,
        label
    ));
    for item in items {
        let entity = spawn_at(&mut s.world, item, s.grid, 2, 2);
        s.world
            .insert_into_container(
                entity,
                crate_entity,
                crate::entity_storage::ENTITY_STORAGE_CONTAINER,
            )
            .unwrap();
    }
    crate_entity
}

fn set_bounty(s: &mut Scene, id: &str, proto: &str) -> CargoBountyData {
    let data = CargoBountyData {
        id: id.into(),
        bounty: proto.into(),
    };
    database(&mut s.world, s.station).bounties = vec![data.clone()];
    data
}

#[test]
fn database_fills_from_its_group_without_repeats() {
    let mut s = scene(3);
    fill_bounty_database(&mut s.world, s.station);
    let list = bounties(&s.world, s.station);
    assert_eq!(list.len(), 3);
    let mut kinds: Vec<&str> = list.iter().map(|b| b.bounty.as_str()).collect();
    kinds.sort();
    assert_eq!(kinds, ["BountyBread", "BountyCarrot", "BountyMouse"]);
    for bounty in &list {
        let prefix = if bounty.bounty == "BountyMouse" {
            "CC"
        } else {
            "NT"
        };
        assert!(bounty.id.starts_with(prefix));
        assert_eq!(bounty.id.len(), prefix.len() + 3);
    }
    assert_eq!(
        s.world
            .get::<StationCargoBountyDatabase>(s.station)
            .unwrap()
            .total_bounties,
        3
    );
    // Полна — больше не добавляется.
    assert!(!try_add_bounty(&mut s.world, s.station));
}

#[test]
fn complete_crate_is_worth_the_reward_once_per_tick() {
    let mut s = scene(6);
    let bounty = set_bounty(&mut s, "NT001", "BountyBread");
    // Ломтики не в счёт.
    let short = labelled_crate(&mut s, &bounty, &["Bread", "Bread", "BreadSlice"]);
    assert!(!is_bounty_complete(&s.world, short).0);
    assert_eq!(
        crate::pricing::get_price(&mut s.world, short, true),
        50.0 + 20.0
    );

    let full = labelled_crate(&mut s, &bounty, &["Bread", "Bread", "Bread"]);
    let (complete, used) = is_bounty_complete(&s.world, full);
    assert!(complete);
    assert_eq!(used.len(), 3);
    assert_eq!(crate::pricing::get_price(&mut s.world, full, true), 2000.0);
    // Как в SS14: в том же тике награда второй раз не считается.
    assert_eq!(
        crate::pricing::get_price(&mut s.world, full, true),
        50.0 + 30.0
    );
    s.world.run_tick();
    assert_eq!(crate::pricing::get_price(&mut s.world, full, true), 2000.0);
}

#[test]
fn selling_a_complete_crate_fulfils_the_bounty_even_with_a_mob_inside() {
    let mut s = scene(1);
    let bounty = set_bounty(&mut s, "CC042", "BountyMouse");
    let done = labelled_crate(&mut s, &bounty, &["Mouse", "Bread"]);
    let mouse_only = labelled_crate(&mut s, &bounty, &["Mouse"]);
    assert!(crate::cargo_orders::can_sell(&s.world, done));
    assert!(!crate::cargo_orders::can_sell(&s.world, mouse_only));
    let cargo = balance(&s.world, s.station, "Cargo");
    let price = crate::pricing::get_price(&mut s.world, done, true);
    assert_eq!(price, 500.0);
    assert!(crate::cargo_orders::sell_goods(
        &mut s.world,
        s.station,
        &[(done, None, price)]
    ));
    let db = s
        .world
        .get::<StationCargoBountyDatabase>(s.station)
        .unwrap();
    assert_eq!(db.history.len(), 1);
    assert_eq!(db.history[0].result, BountyResult::Completed);
    assert_eq!(db.history[0].id, "CC042");
    // На место выполненного — новое.
    assert_eq!(db.bounties.len(), 1);
    assert_ne!(db.bounties[0].id, "CC042");
    let primary = s
        .world
        .get::<StationBankAccount>(s.station)
        .unwrap()
        .primary_cut;
    assert_eq!(
        balance(&s.world, s.station, "Cargo") - cargo,
        (500.0 * primary) as i32
    );
}

#[test]
fn console_prints_manifests_and_skips_with_access_and_delay() {
    let mut s = scene(2);
    fill_bounty_database(&mut s.world, s.station);
    let console = spawn_at(&mut s.world, "BountyConsole", s.grid, 1, 1);
    let first = bounties(&s.world, s.station)[0].clone();
    on_print_label(&mut s.world, console, &first.id);
    on_print_label(&mut s.world, console, &first.id);
    let labels: Vec<Entity> = s
        .world
        .query_filtered::<Entity, bevy_ecs::query::With<CargoBountyLabel>>()
        .iter(&s.world)
        .collect();
    assert_eq!(labels.len(), 1, "пауза печати");
    let label = s.world.get::<CargoBountyLabel>(labels[0]).unwrap();
    assert_eq!(label.id, first.id);
    assert_eq!(label.associated_station_id, Some(s.station));

    // Без доступа не пропустить.
    let stranger = spawn_at(&mut s.world, "Bread", s.grid, 1, 1);
    on_skip(&mut s.world, console, stranger, &first.id);
    assert!(bounty_from_id(&s.world, s.station, &first.id).is_some());
    let cargonian = spawn_at(&mut s.world, "Cargonian", s.grid, 1, 1);
    on_skip(&mut s.world, console, cargonian, &first.id);
    assert!(bounty_from_id(&s.world, s.station, &first.id).is_none());
    let db = s
        .world
        .get::<StationCargoBountyDatabase>(s.station)
        .unwrap();
    assert_eq!(db.history[0].result, BountyResult::Skipped);
    assert_eq!(db.bounties.len(), 2);
    assert!(db.next_skip_time >= 900.0);
    // Следующий пропуск — через 15 минут.
    let second = db.bounties[0].id.clone();
    on_skip(&mut s.world, console, cargonian, &second);
    assert!(bounty_from_id(&s.world, s.station, &second).is_some());
}
