//! Правило революции: раз в 20 секунд проверяется командование — если все главы отделов
//! мертвы, в наручниках, обращены или покинули станцию, вызывается шаттл и правило
//! заканчивается; если все главы революции мертвы, революционеры освобождаются (с
//! оглушением и окном «вас вернули»). Итоги раунда: исход, число глав и их обращённые.
//! Образец — `ServerRevolutionaryRuleSystem`, `RevolutionaryRuleSystem` SS14 @ 2f4a2aad.
//!
//! Как в SS14: исход — по двум проверкам (командование проиграло, революция
//! проиграла); главе революции наручников мало — нужно убить; брифинг роли — для главы
//! или рядового; освобождённый выходит из фракции NPC `Revolutionary`. Отличие: в
//! сообщениях — имя, а не опознанная личность.

use std::time::Duration;

use astrocore_ecs::{EventWorldExt, GameTime, GameWorldExt, LifecycleWorldExt, Update};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_net::{NetEventWorldExt, NetTarget};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use super::components::{
    CommandStaff, HeadRevolutionary, REVOLUTIONARY_NPC_FACTION, Revolutionary, RevolutionaryRule,
};
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::examine::loc;
use crate::game_ticker::{ActiveGameRule, GameRuleEvent, GameTicker, RoundEndTextAppend};
use crate::mind::{Mind, MindContainer};
use crate::mobs::{MobState, MobStateChanged, MobStateComponent};
use crate::popups::{PopupType, PopupWorldExt};
use crate::roles::{GetBriefing, RevolutionaryRole};
use crate::round_end::{RoundEndBehavior, do_round_end_behavior};

/// Исходы (`Outcomes`): индекс — `командование проиграло | революция проиграла << 1`.
pub const OUTCOMES: [&str; 4] = [
    "rev-reverse-stalemate",
    "rev-won",
    "rev-lost",
    "rev-stalemate",
];

/// Открыть окно «вас вернули» (`DeconvertedEui`). Сервер → клиент.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevDeconvertedOpen;

/// Окно открыто у клиента. Ресурс клиента.
#[derive(bevy_ecs::resource::Resource, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ClientDeconverted {
    pub open: bool,
}

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

/// Группа выбыла: мертвы, в наручниках, обращены или вне станции (`IsGroupDetainedOrDead`).
pub fn is_group_detained_or_dead(
    world: &World,
    list: &[Entity],
    check_off_station: bool,
    count_cuffed: bool,
    count_revolutionaries: bool,
) -> bool {
    let mut gone = 0;
    for entity in list {
        let entity = *entity;
        if count_cuffed && crate::cuffs::cuffed_hand_count(world, entity) > 0 {
            gone += 1;
            continue;
        }
        let Some(state) = world
            .get::<MobStateComponent>(entity)
            .map(|m| m.current_state)
        else {
            gone += 1;
            continue;
        };
        if matches!(state, MobState::Dead | MobState::Invalid) {
            gone += 1;
            continue;
        }
        if check_off_station
            && crate::stations::owning_station(world, entity).is_none()
            && !crate::emergency_shuttle::emergency_shuttle_arrived(world)
        {
            gone += 1;
            continue;
        }
        if count_revolutionaries
            && (world.get::<Revolutionary>(entity).is_some()
                || world.get::<HeadRevolutionary>(entity).is_some())
        {
            gone += 1;
            continue;
        }
    }
    gone == list.len() || list.is_empty()
}

fn sorted<T: bevy_ecs::component::Component>(world: &mut World) -> Vec<Entity> {
    let mut list: Vec<Entity> = world
        .query_filtered::<Entity, bevy_ecs::query::With<T>>()
        .iter(world)
        .collect();
    list.sort();
    list
}

/// Командование проиграло (`CheckCommandLose`).
pub fn check_command_lose(world: &mut World) -> bool {
    let heads = sorted::<CommandStaff>(world);
    is_group_detained_or_dead(world, &heads, true, true, true)
}

/// Освободить рядового революционера.
fn deconvert(world: &mut World, uid: Entity, stun: Duration) {
    crate::npc_faction::remove_faction(world, uid, REVOLUTIONARY_NPC_FACTION, true);
    crate::stun::try_update_paralyze_duration(world, uid, Some(stun), true);
    world.remove_comp::<Revolutionary>(uid);
    let name = LocArg::from(world.entity_name(uid));
    let text = loc(world, "rev-break-control", &[("name", name)]);
    world.popup_entity(&text, uid, PopupType::Small);
    let log = format!(
        "{} was deconverted due to all Head Revolutionaries dying.",
        world.entity_name(uid)
    );
    add_admin_log(world, LogType::Mind, LogImpact::Medium, &log, &[], &[]);
    let Some(mind) = crate::mind::mind_of(world, uid) else {
        return;
    };
    crate::roles::mind_remove_role::<RevolutionaryRole>(world, mind);
    let user = world.get::<Mind>(mind).and_then(|m| m.user_id);
    if let Some(session) = user.and_then(|u| crate::mind::session_of_user(world, u)) {
        world.send_net_event(NetTarget::Session(session), &RevDeconvertedOpen);
    }
}

/// Революция проиграла (`CheckRevsLose`): все главы мертвы — рядовые освобождаются.
pub fn check_revs_lose(world: &mut World) -> bool {
    let heads: Vec<Entity> = world
        .query_filtered::<Entity, (
            bevy_ecs::query::With<HeadRevolutionary>,
            bevy_ecs::query::With<MobStateComponent>,
        )>()
        .iter(world)
        .collect();
    if !is_group_detained_or_dead(world, &heads, false, false, false) {
        return false;
    }
    let mut revs: Vec<Entity> = world
        .query_filtered::<Entity, (
            bevy_ecs::query::With<Revolutionary>,
            bevy_ecs::query::With<MindContainer>,
        )>()
        .iter(world)
        .collect();
    revs.sort();
    for uid in revs {
        if world.get::<HeadRevolutionary>(uid).is_some() {
            continue;
        }
        deconvert(world, uid, Duration::from_secs(4));
    }
    true
}

/// Проверка командования по таймеру (`ActiveTick`).
pub fn update(world: &mut World) {
    let time = now(world);
    let rules: Vec<(Entity, RevolutionaryRule)> = world
        .query_filtered::<(Entity, &RevolutionaryRule), bevy_ecs::query::With<ActiveGameRule>>()
        .iter(world)
        .map(|(e, r)| (e, r.clone()))
        .collect();
    for (rule, comp) in rules {
        if comp.command_check > time {
            continue;
        }
        if let Some(mut c) = world.get_mut::<RevolutionaryRule>(rule) {
            c.command_check = time + c.timer_wait;
        }
        if check_command_lose(world) {
            do_round_end_behavior(
                world,
                RoundEndBehavior::ShuttleCall,
                Duration::from_secs_f64(comp.shuttle_call_time),
            );
            crate::game_ticker::end_game_rule(world, rule);
        }
    }
}

/// Итоги раунда (`AppendRoundEndText`).
fn append_round_end_text(world: &mut World, rule: Entity, event: &mut RoundEndTextAppend) {
    let revs_lost = check_revs_lose(world);
    let command_lost = check_command_lose(world);
    let index = usize::from(command_lost) | (usize::from(revs_lost) << 1);
    event.add_line(&loc(world, OUTCOMES[index], &[]));
    let heads = crate::antag_selection::antag_identities(world, rule);
    event.add_line(&loc(
        world,
        "rev-headrev-count",
        &[("initialCount", LocArg::from(heads.len()))],
    ));
    for (mind, name) in heads {
        let count = crate::roles::mind_has_role::<RevolutionaryRole>(world, mind)
            .and_then(|r| world.get::<RevolutionaryRole>(r))
            .map_or(0, |r| r.converted_count);
        let username = world
            .get::<Mind>(mind)
            .and_then(|m| m.original_owner_user_id)
            .and_then(|u| world.resource::<GameTicker>().player_names.get(&u).cloned())
            .unwrap_or_default();
        event.add_line(&loc(
            world,
            "rev-headrev-name-user",
            &[
                ("name", LocArg::from(name)),
                ("username", LocArg::from(username)),
                ("count", LocArg::from(count)),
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
        if let Some(mut comp) = world.get_mut::<RevolutionaryRule>(rule) {
            comp.command_check = time + comp.timer_wait;
        }
    });
    world.subscribe::<CommandStaff, MobStateChanged>(|world, _, event| {
        if matches!(event.new_state, MobState::Dead | MobState::Invalid) {
            check_command_lose(world);
        }
    });
    world.subscribe::<HeadRevolutionary, MobStateChanged>(|world, _, event| {
        if matches!(event.new_state, MobState::Dead | MobState::Invalid) {
            check_revs_lose(world);
        }
    });
    world.subscribe_broadcast::<RoundEndTextAppend>(|world, event| {
        let rules = sorted::<RevolutionaryRule>(world);
        for rule in rules {
            append_round_end_text(world, rule, event);
        }
    });
    // Брифинг роли: главы или рядового (`OnGetBriefing`).
    world.subscribe::<RevolutionaryRole, GetBriefing>(|world, _, event| {
        let body = world.get::<Mind>(event.mind).and_then(|m| m.owned_entity);
        let head = body.is_some_and(|b| world.get::<HeadRevolutionary>(b).is_some());
        let key = if head {
            "head-rev-briefing"
        } else {
            "rev-briefing"
        };
        let text = loc(world, key, &[]);
        event.append(&text);
    });
    world.add_game_systems(Update, update);
}

pub(super) fn install_net(world: &mut World, server: bool) {
    world.register_net_event::<RevDeconvertedOpen>();
    if !server {
        world.init_resource::<ClientDeconverted>();
        world.subscribe_net_event::<RevDeconvertedOpen>(|world, _| {
            world.insert_resource(ClientDeconverted { open: true });
        });
    }
}
