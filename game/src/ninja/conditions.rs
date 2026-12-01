//! Цели ниндзя и их выполнение: кража исследований (сколько узлов скачано), взлом дверей
//! (счётчик), заряд-паук (место выбирается при назначении), угроза и массовый арест
//! («коды»); заряд-паук срабатывает только у цели. Образец — `NinjaConditionsSystem`,
//! `DoorJackObjectiveConditionSystem`, `SpiderChargeSystem`, `SpaceNinjaSystem`
//! (`OnResearchStolen`, `OnThreatCalledIn`, `OnCriminalRecordsHacked`,
//! `DetonatedSpiderCharge`), компоненты `StealResearchCondition`, `DoorjackCondition`,
//! `SpiderChargeCondition`, `SpiderCharge` SS14 @ 2f4a2aad.
//!
//! Отличие: в сообщениях — имя, а не опознанная личность.

use std::collections::BTreeSet;

use astrocore_ecs::{EventWorldExt, RegistryWorldExt};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::TransformWorldExt;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use super::components::{EmaggedSomething, SpaceNinja};
use super::hacking::{CriminalRecordsHacked, ResearchStolen, ThreatCalledIn};
use crate::examine::loc;
use crate::objective_conditions::{CounterCondition, increase_count, set_code_completed_for};
use crate::objectives::{
    ObjectiveAfterAssign, ObjectiveGetProgress, RequirementCheck, number_target,
};
use crate::popups::{PopupType, PopupWorldExt};
use crate::roles::{NinjaRole, mind_has_role};
use crate::sticky::{AttemptEntityStick, EntityStuck};
use crate::trigger::Trigger;
use crate::whitelist::EntityWhitelist;

/// Цель «скачать исследования» (`StealResearchConditionComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StealResearchCondition {
    pub downloaded_nodes: BTreeSet<String>,
}

/// Цель «взломать двери» (`DoorjackConditionComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct DoorjackCondition {}

/// Цель «взорвать заряд в месте» (`SpiderChargeConditionComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SpiderChargeCondition {
    #[serde(skip)]
    pub target: Option<Entity>,
    pub whitelist: Option<EntityWhitelist>,
    pub blacklist: Option<EntityWhitelist>,
}

fn ten() -> f32 {
    10.0
}
fn timer() -> String {
    "timer".into()
}

/// Заряд-паук (`SpiderChargeComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpiderCharge {
    #[serde(default = "ten")]
    pub range: f32,
    #[serde(skip)]
    pub planter: Option<Entity>,
    #[serde(default = "timer")]
    pub trigger_key: String,
}

/// Цели разума существа с компонентом (`EnumerateObjectives<T>`).
fn objectives_with<T: Component>(world: &World, mob: Entity) -> Vec<Entity> {
    let Some(mind) = crate::mind::mind_of(world, mob) else {
        return Vec::new();
    };
    world
        .get::<crate::mind::Mind>(mind)
        .map(|m| {
            m.objectives
                .iter()
                .copied()
                .filter(|o| world.get::<T>(*o).is_some())
                .collect()
        })
        .unwrap_or_default()
}

/// Доля скачанного (`StealResearchProgress`).
pub fn steal_research_progress(downloaded: usize, target: i32) -> f32 {
    if target == 0 {
        return 1.0;
    }
    (downloaded as f32 / target as f32).min(1.0)
}

/// Скачать технологии в цель (`Download`): сколько новых.
fn download(world: &mut World, uid: Entity, techs: &[String]) -> usize {
    let Some(objective) = objectives_with::<StealResearchCondition>(world, uid)
        .first()
        .copied()
    else {
        return 0;
    };
    let Some(mut comp) = world.get_mut::<StealResearchCondition>(objective) else {
        return 0;
    };
    let before = comp.downloaded_nodes.len();
    comp.downloaded_nodes.extend(techs.iter().cloned());
    comp.downloaded_nodes.len() - before
}

/// Ниндзя взорвал заряд-паук (`DetonatedSpiderCharge`).
pub fn detonated_spider_charge(world: &mut World, ninja: Entity) {
    let Some(proto) = world
        .get::<SpaceNinja>(ninja)
        .map(|n| n.spider_charge_objective.clone())
    else {
        return;
    };
    set_code_completed_for(world, ninja, &proto, true);
}

/// Выбор места подрыва (`OnSpiderChargeRequirementCheck`).
fn on_spider_requirement(world: &mut World, objective: Entity, event: &mut RequirementCheck) {
    if event.cancelled || mind_has_role::<NinjaRole>(world, event.mind).is_none() {
        return;
    }
    let Some(comp) = world.get::<SpiderChargeCondition>(objective).cloned() else {
        return;
    };
    let mut warps: Vec<Entity> = world
        .query::<(Entity, &crate::ghost::WarpPoint)>()
        .iter(world)
        .filter(|(_, w)| w.location.as_deref().is_some_and(|l| !l.trim().is_empty()))
        .map(|(e, _)| e)
        .collect();
    warps.sort();
    warps.retain(|w| {
        comp.whitelist
            .as_ref()
            .is_none_or(|l| l.is_valid(world, *w))
            && comp
                .blacklist
                .as_ref()
                .is_none_or(|l| !l.is_valid(world, *w))
    });
    if warps.is_empty() {
        event.cancelled = true;
        return;
    }
    let index = crate::random::random(world).range(0, warps.len() as i32) as usize;
    if let Some(mut c) = world.get_mut::<SpiderChargeCondition>(objective) {
        c.target = Some(warps[index]);
    }
}

/// Название цели заряда с местом (`OnSpiderChargeAfterAssign`).
fn on_spider_after_assign(world: &mut World, objective: Entity) {
    let location = world
        .get::<SpiderChargeCondition>(objective)
        .and_then(|c| c.target)
        .and_then(|t| world.get::<crate::ghost::WarpPoint>(t))
        .and_then(|w| w.location.clone());
    let title = match location {
        None => loc(
            world,
            "objective-condition-spider-charge-title-no-target",
            &[],
        ),
        Some(location) => {
            let place = loc(world, &location, &[]);
            loc(
                world,
                "objective-condition-spider-charge-title",
                &[("location", LocArg::from(place))],
            )
        }
    };
    crate::stations::set_name(world, objective, &title);
}

/// Прилепить заряд можно только ниндзя и только у цели (`OnAttemptStick`).
fn on_attempt_stick(world: &mut World, charge: Entity, event: &mut AttemptEntityStick) {
    if event.cancelled {
        return;
    }
    let user = event.user;
    let Some(mind) = crate::mind::mind_of(world, user) else {
        return;
    };
    if mind_has_role::<NinjaRole>(world, mind).is_none() {
        let text = loc(world, "spider-charge-not-ninja", &[]);
        world.popup_entity_for(&text, user, user, PopupType::Small);
        event.cancelled = true;
        return;
    }
    let Some(target) = objectives_with::<SpiderChargeCondition>(world, user)
        .first()
        .and_then(|o| world.get::<SpiderChargeCondition>(*o))
        .and_then(|c| c.target)
    else {
        return;
    };
    let range = world.get::<SpiderCharge>(charge).map_or(10.0, |c| c.range);
    let too_far = match (
        world.map_coordinates(event.target),
        world.map_coordinates(target),
    ) {
        (Some(here), Some(there)) => {
            here.map != there.map
                || (here.position - there.position).length_squared() > range * range
        }
        _ => true,
    };
    if too_far {
        let text = loc(world, "spider-charge-too-far", &[]);
        world.popup_entity_for(&text, user, user, PopupType::Small);
        event.cancelled = true;
    }
}

pub(super) fn register(world: &mut World) {
    world.register_data_component::<StealResearchCondition>();
    world.register_data_component::<DoorjackCondition>();
    world.register_data_component::<SpiderChargeCondition>();
    world.register_data_component::<SpiderCharge>();
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<SpiderChargeCondition, RequirementCheck>(on_spider_requirement);
    world.subscribe::<SpiderChargeCondition, ObjectiveAfterAssign>(|world, objective, _| {
        on_spider_after_assign(world, objective);
    });
    world.subscribe::<StealResearchCondition, ObjectiveGetProgress>(|world, objective, event| {
        let downloaded = world
            .get::<StealResearchCondition>(objective)
            .map_or(0, |c| c.downloaded_nodes.len());
        let target = number_target(world, objective);
        event.progress = Some(steal_research_progress(downloaded, target));
    });
    world.subscribe::<SpaceNinja, ResearchStolen>(|world, uid, event| {
        let gained = download(world, uid, &event.techs);
        let text = if gained == 0 {
            loc(world, "ninja-research-steal-fail", &[])
        } else {
            let server = LocArg::from(world.entity_name(event.target));
            loc(
                world,
                "ninja-research-steal-success",
                &[("count", LocArg::from(gained as f64)), ("server", server)],
            )
        };
        world.popup_entity_for(&text, uid, uid, PopupType::Medium);
    });
    world.subscribe::<SpaceNinja, ThreatCalledIn>(|world, uid, _| {
        if let Some(proto) = world
            .get::<SpaceNinja>(uid)
            .map(|n| n.terror_objective.clone())
        {
            set_code_completed_for(world, uid, &proto, true);
        }
    });
    world.subscribe::<SpaceNinja, CriminalRecordsHacked>(|world, uid, _| {
        if let Some(proto) = world
            .get::<SpaceNinja>(uid)
            .map(|n| n.mass_arrest_objective.clone())
        {
            set_code_completed_for(world, uid, &proto, true);
        }
    });
    // Взлом двери засчитывается (`DoorJackObjectiveConditionSystem.OnDoorjack`).
    world.subscribe::<SpaceNinja, EmaggedSomething>(|world, uid, event| {
        if world.get::<crate::doors::Door>(event.target).is_none() {
            return;
        }
        if crate::mind::mind_of(world, uid).is_none() {
            return;
        }
        let target = LocArg::from(world.entity_name(event.target));
        let text = loc(world, "ninja-doorjack-success", &[("target", target)]);
        world.popup_entity_for(&text, uid, uid, PopupType::Medium);
        for objective in objectives_with::<DoorjackCondition>(world, uid) {
            if world.get::<CounterCondition>(objective).is_some() {
                increase_count(world, objective);
            }
        }
    });
    world.subscribe::<SpiderCharge, AttemptEntityStick>(on_attempt_stick);
    world.subscribe::<SpiderCharge, EntityStuck>(|world, charge, event| {
        if let Some(mut c) = world.get_mut::<SpiderCharge>(charge) {
            c.planter = Some(event.user);
        }
    });
    world.subscribe::<SpiderCharge, Trigger>(|world, charge, event| {
        let Some(comp) = world.get::<SpiderCharge>(charge).cloned() else {
            return;
        };
        if event.key.as_deref() != Some(comp.trigger_key.as_str()) {
            return;
        }
        if let Some(planter) = comp
            .planter
            .filter(|p| world.get::<SpaceNinja>(*p).is_some())
        {
            detonated_spider_charge(world, planter);
        }
    });
}
