//! Выбор случайного события: веса, ранний старт, число игроков, задержка повтора, предел
//! повторов, конец раунда. Образец — `EventManagerSystem`, `EventTable` SS14 @ 2f4a2aad.
//!
//! Как в SS14: прошлые запуски считаются только по правилам, которые ещё не завершены
//! (у завершённого правила снимается `GameRuleComponent`).
//! Отличие: список всех событий не кешируется, а собирается по прототипам заново, по
//! порядку идентификаторов.
//! Нет пока: списков вероятностей и прогона (`stationevent lsprob`, `simulate` и др.).

use std::time::Duration;

use astrocore_console::{CVarDef, CVarFlags, ConfigWorldExt};
use astrocore_data::DataNode;
use astrocore_ecs::MetaData;
use astrocore_prototypes::Prototypes;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::StationEvent;
use crate::game_ticker::{GameRule, add_game_rule, is_ignored, round_duration};

pub const EVENTS_ENABLED: CVarDef<bool> = CVarDef::new(
    "events.enabled",
    true,
    CVarFlags::ARCHIVE.union(CVarFlags::SERVERONLY),
    "Случайные станционные события.",
);

/// Включены ли события (`EventsEnabled`).
pub fn events_enabled(world: &World) -> bool {
    world.cvar(&EVENTS_ENABLED)
}

/// События с весами и их сумма (`EventTable`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EventTable {
    pub events: Vec<(String, f32)>,
    pub weight: f64,
}

/// Компонент события прототипа (`TryComp<StationEventComponent>` у прототипа).
pub fn prototype_event(world: &World, id: &str) -> Option<StationEvent> {
    let node = world
        .get_resource::<Prototypes>()?
        .entity(id)?
        .component("StationEvent")?
        .node
        .clone();
    astrocore_data::from_node(&node).ok()
}

/// Все события (`AllEvents`): неабстрактные прототипы со `StationEvent`.
pub fn all_events(world: &World) -> Vec<(String, StationEvent)> {
    let Some(prototypes) = world.get_resource::<Prototypes>() else {
        return Vec::new();
    };
    let mut ids: Vec<String> = prototypes
        .entities()
        .filter(|p| p.component("StationEvent").is_some())
        .map(|p| p.id.to_string())
        .collect();
    ids.sort();
    ids.into_iter()
        .filter_map(|id| prototype_event(world, &id).map(|e| (id, e)))
        .collect()
}

fn player_count(world: &mut World) -> i32 {
    crate::game_maps::player_count(world)
}

/// Можно ли запустить событие сейчас (`CanRun`).
pub fn can_run(
    world: &mut World,
    id: &str,
    event: &StationEvent,
    player_count: i32,
    current_time: Duration,
) -> bool {
    if player_count < event.minimum_players {
        return false;
    }
    if current_time < Duration::from_secs(60 * event.earliest_start.max(0) as u64) {
        return false;
    }
    if is_ignored(world, id) {
        return false;
    }
    let mut count = 0;
    let mut last_run = Duration::ZERO;
    let rules: Vec<(Option<String>, Duration)> = world
        .query::<(&GameRule, &MetaData)>()
        .iter(world)
        .map(|(rule, meta)| {
            (
                meta.prototype.as_deref().map(str::to_owned),
                rule.activated_at,
            )
        })
        .collect();
    for (prototype, activated_at) in rules {
        if prototype.as_deref() != Some(id) {
            continue;
        }
        count += 1;
        // Как в SS14: у найденного правила `GameRuleComponent` всегда есть, ветка
        // «не добавлено» (`lastRun = currentTime`) недостижима.
        if last_run < activated_at {
            last_run = activated_at;
        }
    }
    if event.max_occurrences.is_some_and(|max| count >= max) {
        return false;
    }
    let delay = Duration::from_secs(60 * event.reoccurrence_delay.max(0) as u64);
    if count > 0 && current_time < delay + last_run {
        return false;
    }
    !crate::round_end::is_round_end_requested(world)
        || event.occurs_during_round_end
        || crate::round_end::can_call_or_recall(world)
}

/// Отобрать запускаемые события из выпавших (`TryBuildLimitedEvents`).
pub fn try_build_limited_events(
    world: &mut World,
    selected: &[String],
    current_time: Option<Duration>,
    player_count_override: Option<i32>,
) -> Option<EventTable> {
    let players = player_count_override.unwrap_or_else(|| player_count(world));
    let time = current_time.unwrap_or_else(|| round_duration(world));
    let mut table = EventTable::default();
    for id in selected {
        let Some(event) = prototype_event(world, id) else {
            // Как в SS14: прототип без события пропускается молча, без прототипа — с
            // предупреждением.
            let exists = world
                .get_resource::<Prototypes>()
                .is_some_and(|p| p.entity_or_abstract(id).is_some());
            if !exists {
                eprintln!("событие {id}: нет прототипа");
            }
            continue;
        };
        if !can_run(world, id, &event, players, time) {
            continue;
        }
        table.events.push((id.clone(), event.weight));
        table.weight += f64::from(event.weight);
    }
    (!table.events.is_empty()).then_some(table)
}

/// Выбрать событие по весам (`FindEvent`).
pub fn find_event(world: &mut World, table: &EventTable) -> Option<String> {
    if table.weight <= 0.0 {
        eprintln!("нет доступных событий");
        return None;
    }
    let mut target = crate::random::random(world).next_f64() * table.weight;
    for (id, weight) in &table.events {
        target -= f64::from(*weight);
        if target <= 0.0 {
            return Some(id.clone());
        }
    }
    eprintln!("событие не найдено после выбора по весам");
    None
}

/// Доступные события из всех (`AvailableEvents`).
pub fn available_events(
    world: &mut World,
    player_count_override: Option<i32>,
    current_time_override: Option<Duration>,
) -> EventTable {
    let players = player_count_override.unwrap_or_else(|| player_count(world));
    let time = current_time_override.unwrap_or_else(|| round_duration(world));
    let mut table = EventTable::default();
    for (id, event) in all_events(world) {
        if can_run(world, &id, &event, players, time) {
            table.weight += f64::from(event.weight);
            table.events.push((id, event.weight));
        }
    }
    table
}

/// Случайное событие из всех (`PickRandomEvent`).
pub fn pick_random_event(world: &mut World) -> Option<String> {
    let table = available_events(world, None, None);
    find_event(world, &table)
}

/// Добавить случайное событие по таблице (`RunRandomEvent`).
pub fn run_random_event(world: &mut World, table: &DataNode) -> Option<Entity> {
    world.get_resource::<Prototypes>()?;
    let selected = world.resource_scope(|world, prototypes: bevy_ecs::world::Mut<Prototypes>| {
        crate::container_fill::table_spawns(table, &prototypes, &mut crate::random::random(world))
    });
    let Some(limited) = try_build_limited_events(world, &selected, None, None) else {
        eprintln!("таблица событий не дала ни одного события");
        return None;
    };
    let Some(event) = find_event(world, &limited) else {
        eprintln!("выбранное событие пусто");
        return None;
    };
    add_game_rule(world, &event, false)
}
