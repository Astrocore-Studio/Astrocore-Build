use astrocore_ecs::{EventWorldExt, GameTime};
use astrocore_map::{ContainerKind, ContainerWorldExt, MapWorldExt, TransformWorldExt};

use super::*;
use crate::game_ticker::{GameRule, add_game_rule, start_game_rule};
use crate::mobs::{MobState, MobStateWorldExt};
use crate::nuke::{Nuke, NukeExploded, NukeStatus};
use crate::round_end::RoundEndBehavior;
use crate::rule_grids::RuleGrids;
use crate::station_events::StationEventEligible;
use crate::stations::StationData;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: npcFaction
  id: NanoTrasen
  hostile: [ Syndicate ]
- type: npcFaction
  id: Syndicate
  hostile: [ NanoTrasen ]
- type: entity
  id: LoneOpsRule
  components:
  - type: GameRule
  - type: NukeopsRule
  - type: RuleGrids
- type: entity
  id: TestOperative
  components:
  - type: NukeOperative
  - type: MobState
  - type: MobThresholds
    thresholds:
      0: Alive
      100: Dead
- type: entity
  id: TestNuke
  components:
  - type: Nuke
    explosionType: Default
- type: entity
  id: TestDisk
  components:
  - type: NukeDisk
- type: entity
  id: TestBag
- type: entity
  id: TestDeclarator
  components:
  - type: WarDeclarator
- type: entity
  id: TestUplink
  components:
  - type: Store
    currencyWhitelist: [ Telecrystal ]
  - type: Tag
    tags: [ NukeOpsUplink ]
- type: entity
  id: TestOperativeMind
  components:
  - type: NukeopsRole
"#;

struct Setup {
    world: World,
    station_grid: Entity,
    outpost: Entity,
    shuttle: Entity,
    rule: Entity,
}

/// Станция NanoTrasen, аванпост и шаттл оперативников на своей карте, запущенное правило
/// одиночки.
fn setup() -> Setup {
    let mut world = world_with(PROTOTYPES);
    let station_grid = station(&mut world);
    let station_entity = world.spawn_entity();
    world
        .entity_mut(station_entity)
        .insert((StationData::default(), StationEventEligible::default()));
    crate::stations::add_grid_to_station(&mut world, station_entity, station_grid, None);
    crate::npc_faction::add_faction(&mut world, station_entity, "NanoTrasen", true);
    let (outpost_map, outpost_map_id) = world.create_map(true);
    let outpost = world.create_grid(outpost_map);
    let shuttle = world.create_grid(outpost_map);
    world.entity_mut(shuttle).insert(NukeOpsShuttle::default());
    let rule = add_game_rule(&mut world, "LoneOpsRule", true).unwrap();
    world.raise(
        rule,
        &mut crate::rule_grids::RuleLoadedGrids {
            map: outpost_map_id,
            grids: vec![outpost, shuttle],
        },
    );
    assert!(start_game_rule(&mut world, rule));
    Setup {
        world,
        station_grid,
        outpost,
        shuttle,
        rule,
    }
}

fn comp(world: &World, rule: Entity) -> &NukeopsRule {
    world.get::<NukeopsRule>(rule).unwrap()
}

#[test]
fn the_target_is_a_hostile_station_and_the_shuttle_belongs_to_the_rule() {
    let Setup {
        mut world,
        station_grid,
        outpost,
        shuttle,
        rule,
    } = setup();
    let target = comp(&world, rule).target_station.unwrap();
    assert!(
        world
            .get::<StationData>(target)
            .unwrap()
            .grids
            .contains(&station_grid)
    );
    assert_eq!(get_shuttle(&mut world, rule), Some(shuttle));
    assert_eq!(get_outpost(&world, rule), Some(outpost));
    assert_eq!(world.get::<RuleGrids>(rule).unwrap().map_grids.len(), 2);
}

#[test]
fn a_blast_on_the_target_station_is_a_major_syndicate_win() {
    let Setup {
        mut world,
        station_grid,
        rule,
        ..
    } = setup();
    world.raise_broadcast(&mut NukeExploded {
        owning_station: Some(station_grid),
    });
    let c = comp(&world, rule);
    assert_eq!(c.win_type, WinType::OpsMajor);
    assert_eq!(
        c.win_conditions,
        vec![WinCondition::NukeExplodedOnCorrectStation]
    );
}

#[test]
fn a_lone_operative_blowing_up_the_outpost_or_space_only_ends_the_rule() {
    let Setup {
        mut world,
        outpost,
        rule,
        ..
    } = setup();
    world.raise_broadcast(&mut NukeExploded {
        owning_station: Some(outpost),
    });
    assert_eq!(comp(&world, rule).win_type, WinType::CrewMajor);
    assert!(world.get::<GameRule>(rule).is_none());

    let Setup {
        mut world, rule, ..
    } = setup();
    world.raise_broadcast(&mut NukeExploded {
        owning_station: None,
    });
    assert_eq!(
        comp(&world, rule).win_conditions,
        vec![WinCondition::NukeExplodedOnIncorrectLocation]
    );
    assert!(world.get::<GameRule>(rule).is_none());
}

#[test]
fn the_last_operative_dying_away_from_the_shuttle_ends_the_threat() {
    let Setup {
        mut world,
        station_grid,
        rule,
        ..
    } = setup();
    let operative = spawn_at(&mut world, "TestOperative", station_grid, 3, 3);
    // Взведённая бомба держит раунд.
    let nuke = spawn_at(&mut world, "TestNuke", station_grid, 5, 5);
    world.get_mut::<Nuke>(nuke).unwrap().status = NukeStatus::Armed;
    world.change_mob_state(operative, MobState::Dead, None);
    assert_eq!(comp(&world, rule).win_type, WinType::Neutral);
    world.get_mut::<Nuke>(nuke).unwrap().status = NukeStatus::AwaitArm;
    world.raise_broadcast(&mut crate::nuke::NukeDisarmSuccess);
    let c = comp(&world, rule);
    assert_eq!(c.win_type, WinType::CrewMajor);
    assert_eq!(c.win_conditions, vec![WinCondition::AllNukiesDead]);
    assert_eq!(c.round_end_behavior, RoundEndBehavior::Nothing);
}

#[test]
fn round_end_without_a_blast_looks_at_the_disk_and_lists_it() {
    let Setup {
        mut world,
        station_grid,
        rule,
        ..
    } = setup();
    let bag = spawn_at(&mut world, "TestBag", station_grid, 2, 2);
    let disk = spawn_at(&mut world, "TestDisk", station_grid, 2, 2);
    world.ensure_container(bag, "storagebase", ContainerKind::List);
    world
        .insert_into_container(disk, bag, "storagebase")
        .unwrap();
    world.raise_broadcast(&mut crate::game_ticker::GameRunLevelChanged {
        old: crate::game_ticker::GameRunLevel::InRound,
        new: crate::game_ticker::GameRunLevel::PostRound,
    });
    let c = comp(&world, rule);
    assert_eq!(c.win_type, WinType::OpsMinor);
    assert_eq!(
        c.win_conditions,
        vec![
            WinCondition::AllNukiesAlive,
            WinCondition::NukeDiskNotOnCentCom
        ]
    );
    let mut text = crate::game_ticker::RoundEndTextAppend::default();
    world.raise_broadcast(&mut text);
    let lines: Vec<&str> = text.text.lines().collect();
    assert_eq!(lines[0], "nukeops-opsminor");
    assert_eq!(lines[1], "nukeops-cond-allnukiesalive");
    assert_eq!(lines[2], "nukeops-cond-nukedisknotoncentcom");
    // Диск в сумке: заголовок, контейнеры и место.
    assert!(lines[3].starts_with("nukeops-disk-location-titlestorage-hierarchy-list "));
    assert_eq!(lines[4], "nukeops-list-start");
}

#[test]
fn after_war_is_declared_the_shuttles_wait() {
    let Setup {
        mut world,
        shuttle,
        rule,
        ..
    } = setup();
    let now = world.resource::<GameTime>().cur_time().as_secs_f64();
    world
        .get_mut::<NukeopsRule>(rule)
        .unwrap()
        .war_declared_time = Some(now);
    let mut ftl = crate::shuttles::ftl::ConsoleFtlAttempt {
        shuttle,
        cancelled: false,
        reason: String::new(),
    };
    world.raise_broadcast(&mut ftl);
    assert!(ftl.cancelled);
    assert!(!comp(&world, rule).left_outpost);
    let mut call = crate::communications::CommunicationConsoleCallShuttleAttempt {
        console: shuttle,
        sender: None,
        cancelled: false,
        reason: None,
    };
    world.raise_broadcast(&mut call);
    assert!(call.cancelled);
    // Без войны шаттл улетает, и аванпост покинут.
    world
        .get_mut::<NukeopsRule>(rule)
        .unwrap()
        .war_declared_time = None;
    let mut ftl = crate::shuttles::ftl::ConsoleFtlAttempt {
        shuttle,
        cancelled: false,
        reason: String::new(),
    };
    world.raise_broadcast(&mut ftl);
    assert!(!ftl.cancelled);
    assert!(comp(&world, rule).left_outpost);
}

#[test]
fn war_needs_four_operatives_two_presses_and_time() {
    use super::war::{WarConditionStatus, WarDeclarator, on_activated};
    let Setup {
        mut world,
        outpost,
        rule,
        ..
    } = setup();
    let declarator = spawn_at(&mut world, "TestDeclarator", outpost, 0, 0);
    let uplink = spawn_at(&mut world, "TestUplink", outpost, 1, 0);
    let status = |world: &World| {
        world
            .get::<WarDeclarator>(declarator)
            .unwrap()
            .current_status
    };
    // Мало оперативников.
    for _ in 0..3 {
        world.spawn((crate::roles::NukeopsRole::default(),));
    }
    on_activated(&mut world, declarator, declarator, "");
    assert_eq!(status(&world), Some(WarConditionStatus::NoWarSmallCrew));
    world.spawn((crate::roles::NukeopsRole::default(),));
    on_activated(&mut world, declarator, declarator, "");
    assert_eq!(status(&world), Some(WarConditionStatus::YesWar));
    assert!(comp(&world, rule).war_declared_time.is_none());
    on_activated(&mut world, declarator, declarator, "  Сдавайтесь!  ");
    assert_eq!(status(&world), Some(WarConditionStatus::WarReady));
    let declared = comp(&world, rule).war_declared_time.unwrap();
    let comp_declarator = world.get::<WarDeclarator>(declarator).unwrap();
    assert_eq!(comp_declarator.message, "Сдавайтесь!");
    assert_eq!(comp_declarator.shuttle_disabled_time, declared + 900.0);
    // Аплинк на аванпосте получил 40 телекристаллов.
    let balance = world
        .get::<crate::store::components::Store>(uplink)
        .unwrap()
        .balance
        .get("Telecrystal")
        .copied();
    assert_eq!(balance, Some(crate::fixed_point::FixedPoint2::new(40)));

    // Время вышло.
    let Setup {
        mut world, outpost, ..
    } = setup();
    let late = spawn_at(&mut world, "TestDeclarator", outpost, 0, 0);
    world.get_mut::<WarDeclarator>(late).unwrap().disable_at = -1.0;
    on_activated(&mut world, late, late, "");
    assert_eq!(
        world.get::<WarDeclarator>(late).unwrap().current_status,
        Some(WarConditionStatus::NoWarTimeout)
    );
}
