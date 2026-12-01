//! Правило ядерных оперативников: при запуске — случайная станция, враждебная фракции
//! правила; брифинг оперативникам; исход по взрыву бомбы (на станции-цели, на аванпосте,
//! в другом месте), по разминированию и гибели оперативников (угрозы нет — ЦК вызывает
//! шаттл), по итогам раунда (взведённая бомба, жив ли кто, где диск); шаттл оперативников
//! не улетает сразу после объявления войны, шаттл эвакуации не вызвать. Образец —
//! `NukeopsRuleSystem`, `ServerNukeopsRuleSystem` SS14 @ 2f4a2aad.
//!
//! Как в SS14: взрыв конкретно в режиме «Ядерные оперативники» заканчивает раунд, у
//! одиночки — заканчивает его правило: проверка «станция взорвана» сравнивает имя в
//! нижнем регистре с именем в разных регистрах и никогда не срабатывает; диск в итогах
//! смотрится только первый.

use astrocore_ecs::{ComponentRemove, EventWorldExt, GameTime, LifecycleWorldExt};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::{MapWorldExt, Transform};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::*;
use crate::antag_selection::AfterAntagEntitySelected;
use crate::examine::loc;
use crate::game_ticker::{ActiveGameRule, GameRuleEvent, GameRunLevel, GameRunLevelChanged};
use crate::mobs::{MobState, MobStateChanged, MobStateComponent};
use crate::nuke::{Nuke, NukeDisarmSuccess, NukeDisk, NukeExploded, NukeStatus};
use crate::roles::{GetBriefing, NukeopsRole};
use crate::round_end::{RoundEndBehavior, RoundEndTexts};
use crate::rule_grids::{RuleGrids, RuleLoadedGrids};
use crate::stations::StationData;

/// Правило режима «Ядерные оперативники» (`NukeopsGameRule`): отличает его от одиночки.
pub const NUKEOPS_GAME_RULE: &str = "Nukeops";

pub(super) fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

/// Запущенные правила (`QueryActiveRules`).
pub(super) fn active_rules(world: &mut World) -> Vec<Entity> {
    let mut rules: Vec<Entity> = world
        .query_filtered::<Entity, (
            bevy_ecs::query::With<NukeopsRule>,
            bevy_ecs::query::With<ActiveGameRule>,
        )>()
        .iter(world)
        .collect();
    rules.sort();
    rules
}

fn edit(world: &mut World, rule: Entity, change: impl FnOnce(&mut NukeopsRule)) {
    if let Some(mut comp) = world.get_mut::<NukeopsRule>(rule) {
        change(&mut comp);
    }
}

fn add_condition(world: &mut World, rule: Entity, condition: WinCondition) {
    edit(world, rule, |c| c.win_conditions.push(condition));
}

fn nukeops_mode_active(world: &mut World) -> bool {
    crate::spawners::is_game_rule_active(world, NUKEOPS_GAME_RULE)
}

/// Аванпост правила (`GetOutpost`): первый его грид без шаттла оперативников.
pub fn get_outpost(world: &World, rule: Entity) -> Option<Entity> {
    world
        .get::<RuleGrids>(rule)?
        .map_grids
        .iter()
        .copied()
        .find(|g| world.get::<NukeOpsShuttle>(*g).is_none())
}

/// Шаттл правила (`GetShuttle`).
pub fn get_shuttle(world: &mut World, rule: Entity) -> Option<Entity> {
    world.get::<NukeopsRule>(rule)?;
    let mut shuttles: Vec<(Entity, Option<Entity>)> = world
        .query::<(Entity, &NukeOpsShuttle)>()
        .iter(world)
        .map(|(e, s)| (e, s.associated_rule))
        .collect();
    shuttles.sort();
    shuttles
        .into_iter()
        .find(|(_, r)| *r == Some(rule))
        .map(|(e, _)| e)
}

/// Задать исход (`SetWinType`); крупный исход заканчивает раунд.
fn set_win_type(world: &mut World, rule: Entity, kind: WinType, end_round: bool) {
    edit(world, rule, |c| c.win_type = kind);
    if end_round && matches!(kind, WinType::CrewMajor | WinType::OpsMajor) {
        crate::round_end::end_round(world, None);
    }
}

fn station_grids(world: &World, station: Option<Entity>) -> Option<Vec<Entity>> {
    world.get::<StationData>(station?).map(|d| d.grids.to_vec())
}

/// Цель — случайная станция, враждебная фракции правила (`Started`).
fn started(world: &mut World, rule: Entity) {
    let Some(faction) = world.get::<NukeopsRule>(rule).map(|c| c.faction.clone()) else {
        return;
    };
    let mut eligible: Vec<Entity> = world
        .query_filtered::<Entity, (
            bevy_ecs::query::With<crate::station_events::StationEventEligible>,
            bevy_ecs::query::With<crate::npc_faction::NpcFactionMember>,
        )>()
        .iter(world)
        .collect();
    eligible.sort();
    eligible.retain(|e| crate::npc_faction::is_faction_hostile(world, &faction, *e));
    if eligible.is_empty() {
        return;
    }
    let target = crate::random::random(world).pick(&eligible).copied();
    edit(world, rule, |c| c.target_station = target);
    world.raise_broadcast(&mut NukeopsTargetStationSelected {
        rule,
        target_station: target,
    });
}

/// Приветствие оперативнику (`OnAfterAntagEntSelected`).
fn on_antag_selected(world: &mut World, rule: Entity, event: &mut AfterAntagEntitySelected) {
    let Some(comp) = world.get::<NukeopsRule>(rule).cloned() else {
        return;
    };
    let target = comp
        .target_station
        .map_or_else(|| "the target".to_owned(), |s| world.entity_name(s));
    let name = world.entity_name(rule);
    let text = loc(
        world,
        "nukeops-welcome",
        &[
            ("station", LocArg::from(target)),
            ("name", LocArg::from(name)),
        ],
    );
    crate::antag_selection::send_briefing(
        world,
        event.session,
        &text,
        Some("#FF0000".into()),
        Some(&comp.greet_sound_notification),
    );
}

/// Взрыв бомбы (`OnNukeExploded`).
fn on_nuke_exploded(world: &mut World, event: &NukeExploded) {
    for rule in active_rules(world) {
        if let Some(owning) = event.owning_station {
            if Some(owning) == get_outpost(world, rule) {
                add_condition(world, rule, WinCondition::NukeExplodedOnNukieOutpost);
                // Раунд кончается, только если это сам режим оперативников.
                let mode = nukeops_mode_active(world);
                set_win_type(world, rule, WinType::CrewMajor, mode);
                if !mode {
                    crate::game_ticker::end_game_rule(world, rule);
                }
                continue;
            }
            let target = world
                .get::<NukeopsRule>(rule)
                .and_then(|c| c.target_station);
            if let Some(grids) = station_grids(world, target) {
                let mut correct_station = false;
                for grid in grids {
                    if grid != owning {
                        continue;
                    }
                    add_condition(world, rule, WinCondition::NukeExplodedOnCorrectStation);
                    set_win_type(world, rule, WinType::OpsMajor, true);
                    correct_station = true;
                }
                if correct_station {
                    continue;
                }
            }
        }
        add_condition(world, rule, WinCondition::NukeExplodedOnIncorrectLocation);
        if nukeops_mode_active(world) {
            crate::round_end::end_round(world, None);
            continue;
        }
        // Одиночка: раунд кончается, только если станция взорвана — но строчное имя
        // условия с именем в разных регистрах не совпадает никогда.
        let conditions = world
            .get::<NukeopsRule>(rule)
            .map(|c| c.win_conditions.clone())
            .unwrap_or_default();
        let handled = conditions
            .iter()
            .any(|c| format!("{c:?}").to_lowercase() == "NukeExplodedOnCorrectStation");
        if handled {
            crate::round_end::end_round(world, None);
        } else {
            crate::game_ticker::end_game_rule(world, rule);
        }
    }
}

/// Итоги, если исход ещё не решён (`OnRoundEnd`).
fn on_round_end(world: &mut World, rule: Entity) {
    let Some(comp) = world.get::<NukeopsRule>(rule).cloned() else {
        return;
    };
    if matches!(comp.win_type, WinType::OpsMajor | WinType::CrewMajor) {
        return;
    }
    let centcomms = crate::emergency_shuttle::centcomm_maps(world);
    let mut nukes: Vec<(Entity, NukeStatus)> = world
        .query::<(Entity, &Nuke)>()
        .iter(world)
        .map(|(e, n)| (e, n.status))
        .collect();
    nukes.sort_by_key(|(e, _)| *e);
    let target_grids = station_grids(world, comp.target_station);
    for (nuke, status) in nukes {
        if status != NukeStatus::Armed {
            continue;
        }
        let transform = world.get::<Transform>(nuke);
        let (map, grid) = (
            transform.and_then(Transform::map),
            transform.and_then(Transform::grid),
        );
        if map.is_some_and(|m| centcomms.contains(&m)) {
            add_condition(world, rule, WinCondition::NukeActiveAtCentCom);
            set_win_type(world, rule, WinType::OpsMajor, true);
            return;
        }
        let (Some(grid), Some(grids)) = (grid, target_grids.as_ref()) else {
            continue;
        };
        if grids.contains(&grid) {
            add_condition(world, rule, WinCondition::NukeActiveInStation);
            set_win_type(world, rule, WinType::OpsMajor, true);
            return;
        }
    }
    let alive = if crate::antag_selection::all_antags_alive(world, rule) {
        WinCondition::AllNukiesAlive
    } else if crate::antag_selection::any_alive_antags(world, rule) {
        WinCondition::SomeNukiesAlive
    } else {
        WinCondition::AllNukiesDead
    };
    add_condition(world, rule, alive);
    // Смотрится только первый диск.
    let mut disks: Vec<Entity> = world
        .query_filtered::<Entity, bevy_ecs::query::With<NukeDisk>>()
        .iter(world)
        .collect();
    disks.sort();
    let disk_at_centcom = disks.first().is_some_and(|&disk| {
        world
            .get::<Transform>(disk)
            .and_then(Transform::map)
            .is_some_and(|m| centcomms.contains(&m))
            || crate::emergency_shuttle::is_target_escaping(world, disk)
    });
    let (kind, condition) = if disk_at_centcom {
        (WinType::CrewMinor, WinCondition::NukeDiskOnCentCom)
    } else {
        (WinType::OpsMinor, WinCondition::NukeDiskNotOnCentCom)
    };
    set_win_type(world, rule, kind, true);
    add_condition(world, rule, condition);
}

fn check_all_rules(world: &mut World) {
    for rule in active_rules(world) {
        check_round_should_end(world, rule);
    }
}

/// Угрозы больше нет? (`CheckRoundShouldEnd`): ни взведённой бомбы, ни живых
/// оперативников у шаттла или на карте цели, ни точек появления, откуда до шаттла можно
/// добраться.
fn check_round_should_end(world: &mut World, rule: Entity) {
    let Some(comp) = world.get::<NukeopsRule>(rule).cloned() else {
        return;
    };
    if matches!(comp.win_type, WinType::CrewMajor | WinType::OpsMajor) {
        return;
    }
    if world
        .query::<&Nuke>()
        .iter(world)
        .any(|n| n.status == NukeStatus::Armed)
    {
        return;
    }
    let shuttle_map = get_shuttle(world, rule)
        .and_then(|s| world.get::<Transform>(s))
        .and_then(Transform::map);
    let target_map = station_grids(world, comp.target_station)
        .and_then(|grids| grids.first().copied())
        .and_then(|g| world.get::<Transform>(g))
        .and_then(Transform::map);
    let operatives_alive = world
        .query_filtered::<(&MobStateComponent, &Transform), bevy_ecs::query::With<NukeOperative>>()
        .iter(world)
        .any(|(mob, transform)| {
            let map = transform.map();
            (map == shuttle_map || map == target_map) && mob.current_state == MobState::Alive
        });
    if operatives_alive {
        return;
    }
    let spawns_available = world
        .query_filtered::<Entity, bevy_ecs::query::With<NukeOperativeSpawner>>()
        .iter(world)
        .next()
        .is_some();
    let rule_map = world
        .get::<RuleGrids>(rule)
        .and_then(|g| g.map)
        .and_then(|id| world.map_entity(id));
    if spawns_available && rule_map == shuttle_map {
        return;
    }
    let condition = if spawns_available {
        WinCondition::NukiesAbandoned
    } else {
        WinCondition::AllNukiesDead
    };
    add_condition(world, rule, condition);
    set_win_type(world, rule, WinType::CrewMajor, false);
    if comp.round_end_behavior == RoundEndBehavior::Nothing {
        return;
    }
    crate::round_end::do_round_end_behavior_with(
        world,
        comp.round_end_behavior,
        std::time::Duration::from_secs_f64(comp.evac_shuttle_time),
        RoundEndTexts {
            sender: &comp.round_end_text_sender,
            call: &comp.round_end_text_shuttle_call,
            announce: &comp.round_end_text_announcement,
        },
    );
    // Чтобы не вызвать ещё раз.
    edit(world, rule, |c| {
        c.round_end_behavior = RoundEndBehavior::Nothing
    });
}

/// Шаттл карты правила — шаттл этого правила (`OnRuleLoadedGrids`).
fn on_rule_loaded_grids(world: &mut World, rule: Entity, event: &mut RuleLoadedGrids) {
    let Some(map) = world.map_entity(event.map) else {
        return;
    };
    let mut shuttles: Vec<Entity> = world
        .query_filtered::<Entity, bevy_ecs::query::With<NukeOpsShuttle>>()
        .iter(world)
        .collect();
    shuttles.sort();
    let found = shuttles
        .into_iter()
        .find(|s| world.get::<Transform>(*s).and_then(Transform::map) == Some(map));
    if let Some(shuttle) = found
        && let Some(mut comp) = world.get_mut::<NukeOpsShuttle>(shuttle)
    {
        comp.associated_rule = Some(rule);
    }
}

/// Время `мм:сс`.
fn minutes_seconds(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    format!("{:02}:{:02}", total / 60, total % 60)
}

/// Шаттл оперативников после объявления войны ждёт (`OnShuttleFTLAttempt`).
fn on_shuttle_ftl_attempt(world: &mut World, event: &mut crate::shuttles::ftl::ConsoleFtlAttempt) {
    let time = now(world);
    for rule in active_rules(world) {
        if Some(event.shuttle) != get_shuttle(world, rule) {
            continue;
        }
        let Some(comp) = world.get::<NukeopsRule>(rule).cloned() else {
            continue;
        };
        if let Some(declared) = comp.war_declared_time {
            let remain = comp.war_nukie_arrive_delay - (time - declared);
            if remain > 0.0 {
                event.cancelled = true;
                event.reason = loc(
                    world,
                    "war-ops-infiltrator-unavailable",
                    &[("time", LocArg::from(minutes_seconds(remain)))],
                );
                continue;
            }
        }
        edit(world, rule, |c| c.left_outpost = true);
    }
}

/// После объявления войны шаттл эвакуации не вызвать (`OnShuttleCallAttempt`).
fn on_shuttle_call_attempt(
    world: &mut World,
    event: &mut crate::communications::CommunicationConsoleCallShuttleAttempt,
) {
    let time = now(world);
    for rule in active_rules(world) {
        let Some(comp) = world.get::<NukeopsRule>(rule).cloned() else {
            continue;
        };
        if let Some(declared) = comp.war_declared_time
            && time - declared < comp.war_evac_shuttle_disabled
        {
            event.cancelled = true;
            event.reason = Some(loc(world, "war-ops-shuttle-call-unavailable", &[]));
            return;
        }
    }
}

pub(super) fn install(world: &mut World) {
    world.subscribe_broadcast::<GameRuleEvent>(|world, event| {
        if let GameRuleEvent::Started(rule) = *event
            && world.get::<NukeopsRule>(rule).is_some()
        {
            started(world, rule);
        }
    });
    world.subscribe::<NukeopsRole, GetBriefing>(|world, _, event| {
        let text = loc(world, "nukeops-briefing", &[]);
        event.append(&text);
    });
    world.subscribe::<NukeopsRule, AfterAntagEntitySelected>(on_antag_selected);
    world.subscribe_broadcast::<NukeExploded>(|world, event| {
        let event = *event;
        on_nuke_exploded(world, &event);
    });
    world.subscribe_broadcast::<GameRunLevelChanged>(|world, event| {
        if event.new != GameRunLevel::PostRound {
            return;
        }
        for rule in active_rules(world) {
            on_round_end(world, rule);
        }
    });
    world.subscribe_broadcast::<NukeDisarmSuccess>(|world, _| check_all_rules(world));
    world.subscribe::<NukeOperative, ComponentRemove>(|world, _, _| check_all_rules(world));
    world.subscribe::<NukeOperative, MobStateChanged>(|world, _, event| {
        if event.new_state == MobState::Dead {
            check_all_rules(world);
        }
    });
    world.subscribe::<NukeOperative, crate::zombies::components::EntityZombified>(
        |world, operative, _| {
            world.remove_comp::<NukeOperative>(operative);
        },
    );
    world.subscribe::<NukeopsRule, RuleLoadedGrids>(on_rule_loaded_grids);
    world.subscribe_broadcast::<crate::shuttles::ftl::ConsoleFtlAttempt>(on_shuttle_ftl_attempt);
    world.subscribe_broadcast::<crate::communications::CommunicationConsoleCallShuttleAttempt>(
        on_shuttle_call_attempt,
    );
}
