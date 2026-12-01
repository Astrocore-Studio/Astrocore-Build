//! Взломы перчатками ниндзя: кража исследований с сервера, вызов угрозы через консоль
//! связи, массовый розыск через консоль записей СБ. Образец — `SharedResearchStealerSystem`,
//! `ResearchStealerSystem`, `ResearchStealerComponent`, `CommsHackerSystem`,
//! `CommsHackerComponent`, `NinjaHackingThreatPrototype`, `SharedCriminalRecordsHackerSystem`,
//! `CriminalRecordsHackerSystem`, `CriminalRecordsHackerComponent` SS14 @ 2f4a2aad.
//!
//! Как в SS14: украденные технологии с сервера исчезают; угроза и розыск — один раз
//! (компонент взлома снимается); причина розыска — ключ перевода из набора, без перевода.

use astrocore_ecs::{EventWorldExt, LifecycleWorldExt, RegistryWorldExt};
use astrocore_math::Color;
use astrocore_prototypes::Prototypes;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use super::gloves::ability_check;
use crate::criminal_records::{CriminalRecord, CriminalRecordsConsole, SecurityStatus};
use crate::do_after::{DoAfterArgs, DoAfterDone, DoAfterWorldExt};
use crate::examine::loc;
use crate::interaction::BeforeInteractHand;
use crate::popups::{PopupType, PopupWorldExt};
use crate::research::{ResearchClient, TechnologyDatabase};
use crate::station_records::StationRecordKey;

fn twenty() -> f64 {
    20.0
}
fn four() -> i32 {
    4
}
fn eight() -> i32 {
    8
}

/// Крадёт исследования (`ResearchStealerComponent`). Задержка — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResearchStealer {
    #[serde(default = "twenty")]
    pub delay: f64,
    #[serde(default = "four")]
    pub min_to_steal: i32,
    #[serde(default = "eight")]
    pub max_to_steal: i32,
}

/// Вызывает угрозу через консоль связи (`CommsHackerComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommsHacker {
    #[serde(default = "twenty")]
    pub delay: f64,
    /// Набор угроз (`weightedRandom` из `ninjaHackingThreat`).
    pub threats: String,
}

fn reasons() -> String {
    "CriminalRecordsWantedReasonPlaceholders".into()
}
fn records_announcement() -> String {
    "ninja-criminal-records-hack-announcement".into()
}

/// Объявляет всех в розыск (`CriminalRecordsHackerComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CriminalRecordsHacker {
    /// Как в SS14: задержка не читается из записи.
    #[serde(skip, default = "twenty")]
    pub delay: f64,
    #[serde(default = "reasons")]
    pub reasons: String,
    #[serde(default = "records_announcement")]
    pub announcement: String,
}

/// Исследования украдены (`ResearchStolenEvent`). На воре.
#[derive(Debug, Clone)]
pub struct ResearchStolen {
    pub used: Entity,
    pub target: Entity,
    pub techs: Vec<String>,
}

/// Угроза вызвана (`ThreatCalledInEvent`). На взломщике.
#[derive(Debug, Clone, Copy)]
pub struct ThreatCalledIn {
    pub used: Entity,
    pub target: Entity,
}

/// Записи взломаны (`CriminalRecordsHackedEvent`). На взломщике.
#[derive(Debug, Clone, Copy)]
pub struct CriminalRecordsHacked {
    pub user: Entity,
    pub target: Entity,
}

/// Кража исследований (`ResearchStealDoAfterEvent`).
#[derive(Debug, Clone, Copy)]
pub struct ResearchStealDoAfter;
/// Вызов угрозы (`TerrorDoAfterEvent`).
#[derive(Debug, Clone, Copy)]
pub struct TerrorDoAfter;
/// Взлом записей (`CriminalRecordsHackDoAfterEvent`).
#[derive(Debug, Clone, Copy)]
pub struct CriminalRecordsHackDoAfter;

fn hack_args(uid: Entity, delay: f64, target: Entity) -> DoAfterArgs {
    let mut args = DoAfterArgs::new(uid, delay, Some(target), Some(uid), Some(uid));
    args.break_on_damage = true;
    args.break_on_move = true;
    args.movement_threshold = 0.5;
    args
}

// Кража исследований.

fn on_steal_interact(world: &mut World, uid: Entity, event: &mut BeforeInteractHand) {
    let target = event.target;
    let Some(delay) = world.get::<ResearchStealer>(uid).map(|c| c.delay) else {
        return;
    };
    if event.handled || !ability_check(world, uid, target) {
        return;
    }
    let Some(database) = world.get::<TechnologyDatabase>(target) else {
        return;
    };
    if world.get::<ResearchClient>(target).is_some() {
        return;
    }
    let empty = database.unlocked_technologies.is_empty();
    event.handled = true;
    if empty {
        let text = loc(world, "ninja-download-fail", &[]);
        world.popup_entity_for(&text, uid, uid, PopupType::Small);
        return;
    }
    world.try_start_do_after(hack_args(uid, delay, target), ResearchStealDoAfter);
}

/// Украсть случайные технологии (`ResearchStealerSystem.OnDoAfter`).
fn steal(world: &mut World, uid: Entity, target: Entity) {
    let Some(comp) = world.get::<ResearchStealer>(uid).cloned() else {
        return;
    };
    if world.get::<TechnologyDatabase>(target).is_none() {
        return;
    }
    let count = crate::random::random(world).range(comp.min_to_steal, comp.max_to_steal + 1);
    let mut techs = Vec::new();
    for _ in 0..count {
        let unlocked = world
            .get::<TechnologyDatabase>(target)
            .map(|d| d.unlocked_technologies.clone())
            .unwrap_or_default();
        if unlocked.is_empty() {
            break;
        }
        let index = crate::random::random(world).range(0, unlocked.len() as i32) as usize;
        if crate::research::try_remove_technology(world, target, &unlocked[index]) {
            techs.push(unlocked[index].clone());
        }
    }
    world.raise(
        uid,
        &mut ResearchStolen {
            used: uid,
            target,
            techs,
        },
    );
}

// Угроза через консоль связи.

fn on_terror_interact(world: &mut World, uid: Entity, event: &mut BeforeInteractHand) {
    let target = event.target;
    let Some(delay) = world.get::<CommsHacker>(uid).map(|c| c.delay) else {
        return;
    };
    if event.handled
        || world
            .get::<crate::communications::CommunicationsConsole>(target)
            .is_none()
    {
        return;
    }
    if !ability_check(world, uid, target) {
        return;
    }
    let mut args = hack_args(uid, delay, target);
    args.cancel_duplicate = false;
    world.try_start_do_after(args, TerrorDoAfter);
    event.handled = true;
}

/// Вызвать угрозу (`CallInThreat`): правило раунда и объявление.
pub fn call_in_threat(world: &mut World, threat: &str) {
    let Some(node) = world
        .get_resource::<Prototypes>()
        .and_then(|p| p.resolved_node("ninjaHackingThreat", threat))
        .cloned()
    else {
        eprintln!("угроза ниндзя {threat} не найдена");
        return;
    };
    let text = |key: &str| crate::entity_effects::text(&node, key).unwrap_or_default();
    let (announcement, rule) = (text("announcement"), text("rule"));
    if let Some(entity) = crate::game_ticker::add_game_rule(world, &rule, false) {
        crate::game_ticker::start_game_rule(world, entity);
    }
    let message = loc(world, &announcement, &[]);
    crate::chat::dispatch_global_announcement(
        world,
        &message,
        None,
        true,
        Some(Color::rgba(1.0, 0.0, 0.0, 1.0).to_hex()),
    );
}

fn on_terror_done(world: &mut World, uid: Entity, user: Entity, target: Entity) {
    let Some(threats) = world.get::<CommsHacker>(uid).map(|c| c.threats.clone()) else {
        return;
    };
    let weights = crate::salvage_magnet::weighted_random(world, &threats);
    let values: Vec<f32> = weights.iter().map(|(_, w)| *w).collect();
    if let Some(index) = crate::random::random(world).pick_weighted(&values) {
        let threat = weights[index].0.clone();
        call_in_threat(world, &threat);
    }
    world.remove_comp::<CommsHacker>(uid);
    world.raise(user, &mut ThreatCalledIn { used: uid, target });
}

// Розыск через записи СБ.

fn on_records_interact(world: &mut World, uid: Entity, event: &mut BeforeInteractHand) {
    let target = event.target;
    let Some(delay) = world.get::<CriminalRecordsHacker>(uid).map(|c| c.delay) else {
        return;
    };
    if event.handled || !ability_check(world, uid, target) {
        return;
    }
    if world.get::<CriminalRecordsConsole>(target).is_none() {
        return;
    }
    world.try_start_do_after(hack_args(uid, delay, target), CriminalRecordsHackDoAfter);
    event.handled = true;
}

fn on_records_done(world: &mut World, uid: Entity, user: Entity, target: Entity) {
    let Some(comp) = world.get::<CriminalRecordsHacker>(uid).cloned() else {
        return;
    };
    let Some(station) = crate::stations::owning_station(world, uid) else {
        return;
    };
    let records = crate::station_records::records_of_type::<CriminalRecord>(world, station);
    for (id, _) in records {
        let reason = crate::paper::random_dataset_key(world, &comp.reasons);
        crate::criminal_records::overwrite_status(
            world,
            StationRecordKey { id, station },
            SecurityStatus::Wanted,
            reason,
            None,
        );
    }
    let message = loc(world, &comp.announcement, &[]);
    crate::chat::dispatch_global_announcement(
        world,
        &message,
        None,
        true,
        Some(Color::rgba(1.0, 0.0, 0.0, 1.0).to_hex()),
    );
    world.remove_comp::<CriminalRecordsHacker>(uid);
    world.raise(user, &mut CriminalRecordsHacked { user: uid, target });
}

pub(super) fn register(world: &mut World) {
    world.register_data_component::<ResearchStealer>();
    world.register_data_component::<CommsHacker>();
    world.register_data_component::<CriminalRecordsHacker>();
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<ResearchStealer, BeforeInteractHand>(on_steal_interact);
    world.subscribe::<ResearchStealer, DoAfterDone<ResearchStealDoAfter>>(|world, uid, event| {
        if event.cancelled || event.handled {
            return;
        }
        let Some(target) = event.target else {
            return;
        };
        steal(world, uid, target);
        event.handled = true;
    });
    world.subscribe::<CommsHacker, BeforeInteractHand>(on_terror_interact);
    world.subscribe::<CommsHacker, DoAfterDone<TerrorDoAfter>>(|world, uid, event| {
        if event.cancelled || event.handled {
            return;
        }
        if let Some(target) = event.target {
            on_terror_done(world, uid, event.user, target);
        }
    });
    world.subscribe::<CriminalRecordsHacker, BeforeInteractHand>(on_records_interact);
    world.subscribe::<CriminalRecordsHacker, DoAfterDone<CriminalRecordsHackDoAfter>>(
        |world, uid, event| {
            if event.cancelled || event.handled {
                return;
            }
            if let Some(target) = event.target {
                on_records_done(world, uid, event.user, target);
            }
        },
    );
}
