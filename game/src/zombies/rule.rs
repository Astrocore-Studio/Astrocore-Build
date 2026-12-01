//! Правило зомби: раз в 30 секунд — если человек остался один, ему сообщают; если
//! заражено больше 70% станции, ЦК вызывает шаттл; если заражены все — раунд кончается.
//! Итоги: доля заражённых, первые заражённые, выжившие (если их немного). Брифинги ролей,
//! действие «обратиться» неизлечимого. Образец — `ZombieRuleSystem`,
//! `ServerZombieRuleSystem`, `ZombieRuleComponent` SS14 @ 2f4a2aad.
//!
//! Как в SS14: без людей и зомби доля не определена, и в итогах — «заражены все»;
//! выжившие перечисляются, только если их не больше двух на первого заражённого.
//! Отличие: «на станции» — на гриде, принадлежащем станции (в SS14 — на её самом большом
//! гриде).

use std::time::Duration;

use astrocore_ecs::{EventWorldExt, GameTime, GameWorldExt, LifecycleWorldExt, Update};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_net::{Actor, Session};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{IncurableZombie, Zombie, ZombieRule};
use super::transform::zombify_entity;
use crate::actions::ActionEvent;
use crate::body::HumanoidProfile;
use crate::examine::loc;
use crate::game_ticker::{ActiveGameRule, GameRuleEvent, GameTicker, RoundEndTextAppend};
use crate::mind::Mind;
use crate::mobs::{MobState, MobStateComponent, MobStateWorldExt};
use crate::popups::{PopupType, PopupWorldExt};
use crate::roles::{GetBriefing, InitialInfectedRole, ZombieRole};
use crate::round_end::{RoundEndBehavior, do_round_end_behavior};

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

/// Живые незаражённые люди-игроки (`GetHealthyHumans`).
pub fn healthy_humans(world: &mut World, include_off_station: bool) -> Vec<Entity> {
    let mut players: Vec<Entity> = world
        .query_filtered::<Entity, (
            bevy_ecs::query::With<HumanoidProfile>,
            bevy_ecs::query::With<Actor>,
            bevy_ecs::query::With<MobStateComponent>,
        )>()
        .iter(world)
        .collect();
    players.sort();
    players
        .into_iter()
        .filter(|uid| world.is_mob_alive(*uid))
        .filter(|uid| world.get::<Zombie>(*uid).is_none())
        .filter(|uid| include_off_station || crate::stations::owning_station(world, *uid).is_some())
        .collect()
}

/// Доля заражённых (`GetInfectedFraction`).
pub fn infected_fraction(world: &mut World, include_off_station: bool, include_dead: bool) -> f32 {
    let players = healthy_humans(world, include_off_station).len();
    let zombies = world
        .query_filtered::<&MobStateComponent, (
            bevy_ecs::query::With<HumanoidProfile>,
            bevy_ecs::query::With<Zombie>,
        )>()
        .iter(world)
        .filter(|m| include_dead || m.current_state != MobState::Dead)
        .count();
    zombies as f32 / (players + zombies) as f32
}

/// Проверка конца раунда (`CheckRoundEnd`).
fn check_round_end(world: &mut World, rule: &ZombieRule) {
    let healthy = healthy_humans(world, true);
    if healthy.len() == 1 {
        let text = loc(world, "zombie-alone", &[]);
        world.popup_entity_for(&text, healthy[0], healthy[0], PopupType::Small);
    }
    if infected_fraction(world, false, false) > rule.zombie_shuttle_call_percentage
        && !crate::round_end::is_round_end_requested(world)
    {
        let text = loc(world, "zombie-shuttle-call", &[]);
        for station in crate::stations::stations(world) {
            crate::chat::dispatch_station_announcement(
                world,
                station,
                &text,
                None,
                true,
                Some("#DC143C".into()),
            );
        }
        do_round_end_behavior(
            world,
            RoundEndBehavior::ShuttleCall,
            Duration::from_secs_f64(rule.zombie_evac_shuttle_time),
        );
    }
    if infected_fraction(world, true, false) >= 1.0 {
        crate::round_end::end_round(world, None);
    }
}

/// Проверки по таймеру (`ActiveTick`).
pub fn update(world: &mut World) {
    let time = now(world);
    let rules: Vec<(Entity, ZombieRule)> = world
        .query_filtered::<(Entity, &ZombieRule), bevy_ecs::query::With<ActiveGameRule>>()
        .iter(world)
        .map(|(e, r)| (e, r.clone()))
        .collect();
    for (rule, comp) in rules {
        if comp.next_round_end_check.is_none_or(|t| t > time) {
            continue;
        }
        check_round_end(world, &comp);
        if let Some(mut c) = world.get_mut::<ZombieRule>(rule) {
            c.next_round_end_check = Some(time + c.end_check_delay);
        }
    }
}

fn percent(fraction: f32) -> String {
    let value = (f64::from(fraction) * 100.0 * 100.0).round() / 100.0;
    value.to_string()
}

/// Итоги раунда (`AppendRoundEndText`).
fn append_round_end_text(world: &mut World, rule: Entity, event: &mut RoundEndTextAppend) {
    let fraction = infected_fraction(world, true, true);
    let line = if fraction <= 0.0 {
        loc(world, "zombie-round-end-amount-none", &[])
    } else if fraction <= 0.25 {
        loc(world, "zombie-round-end-amount-low", &[])
    } else if fraction <= 0.5 {
        let args = [("percent", LocArg::from(percent(fraction)))];
        loc(world, "zombie-round-end-amount-medium", &args)
    } else if fraction < 1.0 {
        let args = [("percent", LocArg::from(percent(fraction)))];
        loc(world, "zombie-round-end-amount-high", &args)
    } else {
        loc(world, "zombie-round-end-amount-all", &[])
    };
    event.add_line(&line);
    let antags = crate::antag_selection::antag_identities(world, rule);
    event.add_line(&loc(
        world,
        "zombie-round-end-initial-count",
        &[("initialCount", LocArg::from(antags.len()))],
    ));
    for (mind, name) in &antags {
        let username = world
            .get::<Mind>(*mind)
            .and_then(|m| m.original_owner_user_id)
            .and_then(|u| world.resource::<GameTicker>().player_names.get(&u).cloned())
            .unwrap_or_default();
        event.add_line(&loc(
            world,
            "zombie-round-end-user-was-initial",
            &[
                ("name", LocArg::from(name.clone())),
                ("username", LocArg::from(username)),
            ],
        ));
    }
    let healthy = healthy_humans(world, true);
    if healthy.is_empty() || healthy.len() > 2 * antags.len() {
        return;
    }
    event.add_line("");
    event.add_line(&loc(
        world,
        "zombie-round-end-survivor-count",
        &[("count", LocArg::from(healthy.len()))],
    ));
    for survivor in healthy {
        let username = crate::mind::mind_of(world, survivor)
            .and_then(|m| world.get::<Mind>(m)?.user_id)
            .and_then(|u| crate::mind::session_of_user(world, u))
            .and_then(|s| world.get::<Session>(s).map(|s| s.name.clone()))
            .unwrap_or_default();
        let name = world.entity_name(survivor);
        event.add_line(&loc(
            world,
            "zombie-round-end-user-was-survivor",
            &[
                ("name", LocArg::from(name)),
                ("username", LocArg::from(username)),
            ],
        ));
    }
    event.add_line("");
}

pub(super) fn install(world: &mut World) {
    world.subscribe_broadcast::<GameRuleEvent>(|world, event| {
        let GameRuleEvent::Started(rule) = *event else {
            return;
        };
        let time = now(world);
        if let Some(mut comp) = world.get_mut::<ZombieRule>(rule) {
            comp.next_round_end_check = Some(time + comp.end_check_delay);
        }
    });
    world.subscribe_broadcast::<RoundEndTextAppend>(|world, event| {
        let mut rules: Vec<Entity> = world
            .query_filtered::<Entity, bevy_ecs::query::With<ZombieRule>>()
            .iter(world)
            .collect();
        rules.sort();
        for rule in rules {
            append_round_end_text(world, rule, event);
        }
    });
    world.subscribe::<InitialInfectedRole, GetBriefing>(|world, _, event| {
        if crate::roles::mind_has_role::<ZombieRole>(world, event.mind).is_none() {
            let text = loc(world, "zombie-patientzero-role-greeting", &[]);
            event.append(&text);
        }
    });
    world.subscribe::<ZombieRole, GetBriefing>(|world, _, event| {
        let text = loc(world, "zombie-infection-greeting", &[]);
        event.append(&text);
    });
    // Неизлечимый обращается сам (`OnZombifySelf`).
    world.subscribe::<IncurableZombie, ActionEvent>(|world, entity, event| {
        if event.kind != "ZombifySelfActionEvent" {
            return;
        }
        zombify_entity(world, entity);
        if let Some(action) = world.get::<IncurableZombie>(entity).and_then(|c| c.action) {
            world.delete_entity(action);
        }
    });
    world.add_game_systems(Update, update);
}
