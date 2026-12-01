//! Планировщики событий: обычный (случайный промежуток) и с нарастающим хаосом.
//! Образец — `BasicStationEventSchedulerSystem`, `RampingStationEventSchedulerSystem`
//! SS14 @ 2f4a2aad.
//!
//! Как в SS14: при выключенных событиях таймер стоит; обычный планировщик после конца
//! правила сбрасывает таймер на минимальное время до первого события.
//! Нет пока: команд `stationevent` (`simulate`, `lsprob`, `lsprobtheoretical`, `prob`).

use astrocore_ecs::{EventWorldExt, GameTime, GameWorldExt, Update};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{BasicStationEventScheduler, RampingStationEventScheduler};
use super::manager::{events_enabled, run_random_event};
use crate::game_ticker::{ActiveGameRule, GameRuleEvent, round_duration};
use crate::random::random;

fn frame_time(world: &World) -> f32 {
    world.resource::<GameTime>().frame_time()
}

fn active<T: bevy_ecs::component::Component>(world: &mut World) -> Vec<Entity> {
    let mut list: Vec<Entity> = world
        .query_filtered::<Entity, (
            bevy_ecs::query::With<T>,
            bevy_ecs::query::With<ActiveGameRule>,
        )>()
        .iter(world)
        .collect();
    list.sort();
    list
}

// Обычный планировщик.

fn basic_started(world: &mut World, rule: Entity) {
    let Some((min, span)) = world.get::<BasicStationEventScheduler>(rule).map(|s| {
        (
            s.minimum_time_until_first_event,
            s.maximum_span_until_first_event,
        )
    }) else {
        return;
    };
    let time = random(world).next_f32_range(min, min + span);
    if let Some(mut s) = world.get_mut::<BasicStationEventScheduler>(rule) {
        s.time_until_next_event = time;
    }
}

fn basic_ended(world: &mut World, rule: Entity) {
    if let Some(mut s) = world.get_mut::<BasicStationEventScheduler>(rule) {
        s.time_until_next_event = s.minimum_time_until_first_event;
    }
}

/// Отсчёт и запуск события (`BasicStationEventSchedulerSystem.Update`).
pub fn update_basic(world: &mut World) {
    if !events_enabled(world) {
        return;
    }
    let dt = frame_time(world);
    for rule in active::<BasicStationEventScheduler>(world) {
        let Some(mut scheduler) = world.get_mut::<BasicStationEventScheduler>(rule) else {
            continue;
        };
        if scheduler.time_until_next_event > 0.0 {
            scheduler.time_until_next_event -= dt;
            continue;
        }
        let (table, timing) = (
            scheduler.scheduled_game_rules.clone(),
            scheduler.min_max_event_timing,
        );
        run_random_event(world, &table);
        // `ResetTimer`: `MinMax.Next` — целое в [min, max].
        let next = random(world).range(timing.min, timing.max + 1) as f32;
        if let Some(mut s) = world.get_mut::<BasicStationEventScheduler>(rule) {
            s.time_until_next_event = next;
        }
    }
}

// Планировщик с нарастающим хаосом.

/// Множитель хаоса (`GetChaosModifier`): растёт с временем раунда до максимума.
pub fn chaos_modifier(world: &World, scheduler: &RampingStationEventScheduler) -> f32 {
    let round_time = round_duration(world).as_secs_f32();
    if round_time > scheduler.end_time {
        return scheduler.max_chaos;
    }
    scheduler.max_chaos / scheduler.end_time * round_time + scheduler.starting_chaos
}

/// Время до следующего события (`PickNextEventTime`).
fn pick_next_event_time(world: &mut World, rule: Entity) {
    let Some(scheduler) = world.get::<RampingStationEventScheduler>(rule).cloned() else {
        return;
    };
    let modifier = chaos_modifier(world, &scheduler);
    let time = random(world).next_f32_range(240.0 / modifier, 720.0 / modifier);
    if let Some(mut s) = world.get_mut::<RampingStationEventScheduler>(rule) {
        s.time_until_next_event = time;
    }
}

fn ramping_started(world: &mut World, rule: Entity) {
    let Some((chaos, end)) = world
        .get::<RampingStationEventScheduler>(rule)
        .map(|s| (s.average_chaos, s.average_end_time))
    else {
        return;
    };
    let max_chaos = random(world).next_f32_range(chaos - chaos / 4.0, chaos + chaos / 4.0);
    let end_time = random(world).next_f32_range(end - end / 4.0, end + end / 4.0) * 60.0;
    if let Some(mut s) = world.get_mut::<RampingStationEventScheduler>(rule) {
        s.max_chaos = max_chaos;
        s.end_time = end_time;
        s.starting_chaos = max_chaos / 10.0;
    }
    pick_next_event_time(world, rule);
}

/// Отсчёт и запуск события (`RampingStationEventSchedulerSystem.ActiveTick`).
pub fn update_ramping(world: &mut World) {
    if !events_enabled(world) {
        return;
    }
    let dt = frame_time(world);
    for rule in active::<RampingStationEventScheduler>(world) {
        let Some(mut scheduler) = world.get_mut::<RampingStationEventScheduler>(rule) else {
            continue;
        };
        if scheduler.time_until_next_event > 0.0 {
            scheduler.time_until_next_event -= dt;
            continue;
        }
        let table = scheduler.scheduled_game_rules.clone();
        pick_next_event_time(world, rule);
        run_random_event(world, &table);
    }
}

pub(super) fn install(world: &mut World) {
    world.subscribe_broadcast::<GameRuleEvent>(|world, event| match *event {
        GameRuleEvent::Started(rule) => {
            if world.get::<BasicStationEventScheduler>(rule).is_some() {
                basic_started(world, rule);
            }
            if world.get::<RampingStationEventScheduler>(rule).is_some() {
                ramping_started(world, rule);
            }
        }
        GameRuleEvent::Ended(rule) => basic_ended(world, rule),
        GameRuleEvent::Added(_) => {}
    });
    world.add_game_systems(Update, (update_basic, update_ramping));
}
