//! Цели генокрада: счётчик поглощённых тел и полученных личностей на разуме; «набрать N
//! личностей», «больше всех личностей» среди генокрадов, «сбежать в облике человека с
//! его картой», «сбежать в облике и с картой отдела». Образец — `ChangelingObjectiveSystem`,
//! `ChangelingEscapeIdentityConditionSystem`, `ChangelingEscapeDepartmentConditionSystem`,
//! `ChangelingMindIdentityTrackerComponent` и компоненты условий SS14 @ 2f4a2aad.
//!
//! Как в SS14: поглощение считается, только если дало ДНК; своя стартовая личность не
//! считается; «больше всех» — строго больше любого другого, при нуле — провал; побег
//! без нужного облика — 0, в облике, но не на шаттле или скованным — 0,5, без нужной
//! карты — 0,75; отдел цели — случайный из неосновных отделов должности человека (у глав —
//! командование), иначе основной.

use astrocore_ecs::{EventWorldExt, LifecycleWorldExt};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{
    ChangelingDevouredEvent, ChangelingEscapeDepartmentCondition,
    ChangelingEscapeIdentityCondition, ChangelingGainedOrUpdatedIdentity,
    ChangelingMindIdentityTracker, ChangelingMostIdentitiesCondition,
    ChangelingUniqueIdentityCondition,
};
use super::identity::current_identity_data;
use crate::access::IdCard;
use crate::mind::Mind;
use crate::objectives::{ObjectiveAfterAssign, ObjectiveGetProgress, number_target, target_of};

fn tracker_mut(
    world: &mut World,
    mind: Entity,
) -> bevy_ecs::world::Mut<'_, ChangelingMindIdentityTracker> {
    world.ensure_comp::<ChangelingMindIdentityTracker>(mind);
    world
        .get_mut::<ChangelingMindIdentityTracker>(mind)
        .expect("счётчик только что добавлен")
}

fn count(tracker: &ChangelingMindIdentityTracker, require_devour: bool) -> i32 {
    if require_devour {
        tracker.devoured
    } else {
        tracker.gained
    }
}

/// Прогресс «набрать N личностей» (`GetUniqueIdentitiesProgress`).
pub fn unique_identities_progress(
    world: &World,
    mind: Entity,
    target: i32,
    require_devour: bool,
) -> f32 {
    let Some(tracker) = world.get::<ChangelingMindIdentityTracker>(mind) else {
        return 0.0;
    };
    if target == 0 {
        return 1.0;
    }
    let unique = count(tracker, require_devour);
    if unique >= target {
        return 1.0;
    }
    unique as f32 / target as f32
}

/// Прогресс «больше всех личностей» (`GetMostIdentitiesProgress`).
pub fn most_identities_progress(world: &mut World, mind: Entity, require_devour: bool) -> f32 {
    let Some(own) = world
        .get::<ChangelingMindIdentityTracker>(mind)
        .map(|t| count(t, require_devour))
    else {
        return 0.0;
    };
    if own < 1 {
        return 0.0;
    }
    let highest = world
        .query::<(Entity, &ChangelingMindIdentityTracker)>()
        .iter(world)
        .filter(|(uid, _)| *uid != mind)
        .map(|(_, t)| count(t, require_devour))
        .max()
        .unwrap_or(0)
        .max(0);
    if own > highest {
        return 1.0;
    }
    own as f32 / (highest + 1) as f32
}

/// Тело разума, если персонаж жив (общая часть условий побега).
fn living_body(world: &mut World, mind: Entity) -> Option<Entity> {
    let body = world.get::<Mind>(mind)?.owned_entity?;
    (!crate::mind::is_character_dead_ic(world, mind)).then_some(body)
}

/// Второй и третий шаги побега: на шаттле и не скован — 0,75, иначе 0,5; с подходящей
/// картой — 1.
fn escape_progress(world: &World, body: Entity, card_fits: impl Fn(&IdCard) -> bool) -> f32 {
    if !crate::emergency_shuttle::is_target_escaping(world, body)
        || crate::cuffs::is_cuffed(world, body, true)
    {
        return 0.5;
    }
    let card = crate::access::find_id_card(world, body).and_then(|c| world.get::<IdCard>(c));
    match card {
        Some(card) if card_fits(card) => 1.0,
        _ => 0.75,
    }
}

/// Прогресс «сбежать в облике человека» (`ChangelingEscapeIdentityConditionSystem.GetProgress`).
pub fn escape_identity_progress(world: &mut World, objective: Entity, mind: Entity) -> f32 {
    let Some(body) = living_body(world, mind) else {
        return 0.0;
    };
    let target_name = world
        .get::<ChangelingEscapeIdentityCondition>(objective)
        .and_then(|c| c.target_name.clone());
    let Some(data) = current_identity_data(world, body) else {
        return 0.0;
    };
    if Some(&data.original_name) != target_name.as_ref() {
        return 0.0;
    }
    escape_progress(world, body, |card| card.full_name == target_name)
}

/// Прогресс «сбежать в облике отдела» (`ChangelingEscapeDepartmentConditionSystem.GetProgress`).
pub fn escape_department_progress(world: &mut World, objective: Entity, mind: Entity) -> f32 {
    let Some(body) = living_body(world, mind) else {
        return 0.0;
    };
    let Some(data) = current_identity_data(world, body) else {
        return 0.0;
    };
    let Some(job) = data.original_job else {
        return 0.0;
    };
    let Some(department) = world
        .get::<ChangelingEscapeDepartmentCondition>(objective)
        .and_then(|c| c.department.clone())
    else {
        return 0.0;
    };
    if !crate::roles::job_is_in_department(world, &job, &department) {
        return 0.0;
    }
    escape_progress(world, body, |card| {
        card.job_departments.contains(&department)
    })
}

/// Цель назначена: запомнить имя человека (`ChangelingEscapeIdentityConditionSystem.OnAfterAssign`).
fn on_identity_assigned(world: &mut World, objective: Entity) {
    let Some(target) = target_of(world, objective) else {
        return;
    };
    let Some(name) = world.get::<Mind>(target).map(|m| m.character_name.clone()) else {
        return;
    };
    if let Some(mut c) = world.get_mut::<ChangelingEscapeIdentityCondition>(objective) {
        c.target_name = name;
    }
}

/// Цель назначена: случайный отдел должности человека
/// (`ChangelingEscapeDepartmentConditionSystem.OnAfterAssign`).
fn on_department_assigned(world: &mut World, objective: Entity) {
    let Some(target) = target_of(world, objective) else {
        return;
    };
    let Some(job) = crate::roles::mind_try_get_job_id(world, Some(target)) else {
        return;
    };
    let departments = crate::roles::secondary_departments_or_fallback(world, &job);
    if departments.is_empty() {
        return;
    }
    let len = i32::try_from(departments.len()).unwrap_or(i32::MAX);
    let index = crate::random::random(world).range(0, len);
    let department = departments
        .get(usize::try_from(index).unwrap_or(0))
        .cloned();
    if let Some(mut c) = world.get_mut::<ChangelingEscapeDepartmentCondition>(objective) {
        c.department = department;
    }
}

pub(super) fn install(world: &mut World) {
    world.subscribe_broadcast::<ChangelingDevouredEvent>(|world, event| {
        if !event.granted_dna {
            return;
        }
        let Some(mind) = crate::mind::mind_of(world, event.changeling) else {
            return;
        };
        tracker_mut(world, mind).devoured += 1;
    });
    world.subscribe_broadcast::<ChangelingGainedOrUpdatedIdentity>(|world, event| {
        let Some(mind) = crate::mind::mind_of(world, event.changeling) else {
            return;
        };
        let mut tracker = tracker_mut(world, mind);
        if event.new_identity && !event.identity.starting {
            tracker.gained += 1;
        }
    });
    world.subscribe::<ChangelingUniqueIdentityCondition, ObjectiveGetProgress>(
        |world, objective, event| {
            let require = world
                .get::<ChangelingUniqueIdentityCondition>(objective)
                .is_some_and(|c| c.require_devour);
            let target = number_target(world, objective);
            event.progress = Some(unique_identities_progress(
                world, event.mind, target, require,
            ));
        },
    );
    world.subscribe::<ChangelingMostIdentitiesCondition, ObjectiveGetProgress>(
        |world, objective, event| {
            let require = world
                .get::<ChangelingMostIdentitiesCondition>(objective)
                .is_some_and(|c| c.require_devour);
            event.progress = Some(most_identities_progress(world, event.mind, require));
        },
    );
    world.subscribe::<ChangelingEscapeIdentityCondition, ObjectiveAfterAssign>(
        |world, objective, _| on_identity_assigned(world, objective),
    );
    world.subscribe::<ChangelingEscapeIdentityCondition, ObjectiveGetProgress>(
        |world, objective, event| {
            event.progress = Some(escape_identity_progress(world, objective, event.mind));
        },
    );
    world.subscribe::<ChangelingEscapeDepartmentCondition, ObjectiveAfterAssign>(
        |world, objective, _| on_department_assigned(world, objective),
    );
    world.subscribe::<ChangelingEscapeDepartmentCondition, ObjectiveGetProgress>(
        |world, objective, event| {
            event.progress = Some(escape_department_progress(world, objective, event.mind));
        },
    );
}
