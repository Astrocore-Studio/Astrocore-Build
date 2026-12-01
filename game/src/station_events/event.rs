//! Общая часть станционных событий: объявления при добавлении и конце, длительность,
//! автозапуск и автоостановка правила. Образец — `StationEventSystem<T>` SS14 @ 2f4a2aad.
//!
//! Как в SS14: объявление и длительность — только у правил, у которых есть компонент
//! вида события (`StationEventSystem<T>`); запуск и остановка по времени — у любого
//! правила со `StationEvent`.
//! Отличие: объявление звучит один раз, даже если у правила несколько видов событий (в
//! SS14 — по разу на каждую систему вида).

use std::time::Duration;

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{EventWorldExt, GameTime, GameWorldExt, Update};
use astrocore_net::{NetTarget, Session};
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;

use super::components::StationEvent;
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::chat::{Announcement, announce_filtered};
use crate::examine::loc;
use crate::game_ticker::{
    ActiveGameRule, DelayedStartRule, GameRule, GameRuleEvent, end_game_rule, start_game_rule,
    user_has_joined_game,
};

/// Виды событий: проверки «у правила есть компонент вида» (`StationEventSystem<T>`).
#[derive(Resource, Default)]
struct EventKinds(Vec<fn(&World, Entity) -> bool>);

/// Зарегистрировать вид события — компонент, чья система наследует `StationEventSystem`.
pub fn register_event_kind<T: bevy_ecs::component::Component>(world: &mut World) {
    world
        .get_resource_or_insert_with(EventKinds::default)
        .0
        .push(|world, rule| world.get::<T>(rule).is_some());
}

fn is_event_kind(world: &World, rule: Entity) -> bool {
    world
        .get_resource::<EventKinds>()
        .is_some_and(|k| k.0.iter().any(|has| has(world, rule)))
}

fn now(world: &World) -> Duration {
    world.resource::<GameTime>().cur_time()
}

fn rule_name(world: &World, rule: Entity) -> String {
    astrocore_loc::EntityNameWorldExt::entity_name(world, rule)
}

/// Сессии игроков в игре (`Filter.Empty().AddWhere(GameTicker.UserHasJoinedGame)`).
fn joined_players(world: &mut World) -> Vec<Entity> {
    let mut list: Vec<Entity> = world
        .query::<(Entity, &Session)>()
        .iter(world)
        .filter(|(_, s)| user_has_joined_game(world, s.user_id))
        .map(|(e, _)| e)
        .collect();
    list.sort();
    list
}

/// Объявление и звук события игрокам в игре.
fn announce(
    world: &mut World,
    text: Option<&str>,
    color: astrocore_math::Color,
    audio: Option<&SoundSpecifier>,
) {
    let players = joined_players(world);
    if let Some(key) = text {
        let message = loc(world, key, &[]);
        announce_filtered(
            world,
            &players,
            &message,
            &Announcement {
                play_sound: false,
                color: Some(color.to_hex()),
                ..Announcement::default()
            },
        );
    }
    if let Some(sound) = audio {
        for session in players {
            world.play_global(sound, NetTarget::Session(session));
        }
    }
}

/// Правило добавлено (`Added`): объявление о начале.
fn added(world: &mut World, rule: Entity) {
    // Правило закончило себя при добавлении (`ForceEndSelf` до `base.Added`).
    if !is_event_kind(world, rule) || world.get::<GameRule>(rule).is_none() {
        return;
    }
    let Some(event) = world.get::<StationEvent>(rule).cloned() else {
        return;
    };
    let text = format!("Event added / announced: {}", rule_name(world, rule));
    add_admin_log(
        world,
        LogType::EventAnnounced,
        LogImpact::Medium,
        &text,
        &[],
        &[],
    );
    announce(
        world,
        event.start_announcement.as_deref(),
        event.start_announcement_color,
        event.start_audio.as_ref(),
    );
}

/// Правило запущено (`Started`): время конца по длительности.
fn started(world: &mut World, rule: Entity) {
    if !is_event_kind(world, rule) {
        return;
    }
    let Some(event) = world.get::<StationEvent>(rule).cloned() else {
        return;
    };
    let text = format!("Event started: {}", rule_name(world, rule));
    add_admin_log(
        world,
        LogType::EventStarted,
        LogImpact::High,
        &text,
        &[],
        &[],
    );
    let Some(duration) = event.duration else {
        return;
    };
    let seconds = match event.max_duration {
        None => duration,
        Some(max) => duration + crate::random::random(world).next_f64() * (max - duration),
    };
    let end = now(world) + Duration::from_secs_f64(seconds.max(0.0));
    if let Some(mut comp) = world.get_mut::<StationEvent>(rule) {
        comp.end_time = Some(end);
    }
}

/// Правило завершено (`Ended`): объявление о конце.
fn ended(world: &mut World, rule: Entity) {
    if !is_event_kind(world, rule) {
        return;
    }
    let Some(event) = world.get::<StationEvent>(rule).cloned() else {
        return;
    };
    let text = format!("Event ended: {}", rule_name(world, rule));
    add_admin_log(
        world,
        LogType::EventStopped,
        LogImpact::Medium,
        &text,
        &[],
        &[],
    );
    announce(
        world,
        event.end_announcement.as_deref(),
        event.end_announcement_color,
        event.end_audio.as_ref(),
    );
}

/// Запуск добавленных и остановка отыгравших событий (`Update`).
pub fn update(world: &mut World) {
    let time = now(world);
    let mut rules: Vec<(Entity, Option<Duration>, bool, bool)> = world
        .query_filtered::<(
            Entity,
            &StationEvent,
            bevy_ecs::prelude::Has<ActiveGameRule>,
            bevy_ecs::prelude::Has<DelayedStartRule>,
        ), bevy_ecs::query::With<GameRule>>()
        .iter(world)
        .map(|(e, s, active, delayed)| (e, s.end_time, active, delayed))
        .collect();
    rules.sort_by_key(|r| r.0);
    for (rule, end_time, active, delayed) in rules {
        if !active && !delayed {
            start_game_rule(world, rule);
        } else if end_time.is_some_and(|t| time >= t) && active {
            end_game_rule(world, rule);
        }
    }
}

pub(super) fn install(world: &mut World) {
    world.init_resource::<EventKinds>();
    world.subscribe_broadcast::<GameRuleEvent>(|world, event| match *event {
        GameRuleEvent::Added(rule) => added(world, rule),
        GameRuleEvent::Started(rule) => started(world, rule),
        GameRuleEvent::Ended(rule) => ended(world, rule),
    });
    world.add_game_systems(Update, update);
}
