//! Видимость невидимого: со временем меняется поправками (стоя — тает), при движении
//! растёт, мёртвый — по настройке; почти невидимого нельзя осмотреть, при осмотре
//! видно мерцание. Образец — `SharedStealthSystem`, `StealthSystem` сервера SS14 @ 2f4a2aad.
//!
//! Как в SS14: при движении внутри того же родителя видимость растёт на длину шага,
//! умноженную на скорость проявления; себя и то, внутри чего сидишь, осмотреть можно.
//! Нет пока: заморозки видимости на паузе карты (`EntityPausedEvent`).

use astrocore_ecs::{ComponentInit, EventWorldExt, GameTime};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::{MoveEvent, TransformWorldExt};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{GetVisibilityModifiers, Stealth, StealthOnMove};
use crate::examine::{ExamineAttempt, Examined, loc};
use crate::mobs::{MobState, MobStateChanged};

fn now(world: &World) -> f64 {
    world
        .get_resource::<GameTime>()
        .map_or(0.0, |t| t.cur_time().as_secs_f64())
}

/// Видимость сейчас (`GetVisibility`): выключенная невидимость — 1.
pub fn get_visibility(world: &mut World, uid: Entity) -> f32 {
    let Some(comp) = world.get::<Stealth>(uid).cloned() else {
        return 1.0;
    };
    if !comp.enabled {
        return 1.0;
    }
    let Some(last_updated) = comp.last_updated else {
        return comp.last_visibility;
    };
    let mut event = GetVisibilityModifiers {
        seconds_since_update: (now(world) - last_updated) as f32,
        flat_modifier: 0.0,
    };
    world.raise(uid, &mut event);
    (comp.last_visibility + event.flat_modifier).clamp(comp.min_visibility, comp.max_visibility)
}

/// Изменить видимость на величину (`ModifyVisibility`).
pub fn modify_visibility(world: &mut World, uid: Entity, delta: f32) {
    if delta == 0.0 || world.get::<Stealth>(uid).is_none() {
        return;
    }
    let paused = world
        .get::<Stealth>(uid)
        .is_some_and(|s| s.last_updated.is_none());
    let current = (!paused).then(|| get_visibility(world, uid));
    let time = now(world);
    let Some(mut comp) = world.get_mut::<Stealth>(uid) else {
        return;
    };
    if let Some(current) = current {
        comp.last_visibility = current;
        comp.last_updated = Some(time);
    }
    comp.last_visibility =
        (comp.last_visibility + delta).clamp(comp.min_visibility, comp.max_visibility);
}

/// Задать видимость (`SetVisibility`).
pub fn set_visibility(world: &mut World, uid: Entity, value: f32) {
    let time = now(world);
    let Some(mut comp) = world.get_mut::<Stealth>(uid) else {
        return;
    };
    comp.last_visibility = value.clamp(comp.min_visibility, comp.max_visibility);
    if comp.last_updated.is_some() {
        comp.last_updated = Some(time);
    }
}

/// Включить или выключить (`SetEnabled`).
pub fn set_enabled(world: &mut World, uid: Entity, value: bool) {
    if let Some(mut comp) = world.get_mut::<Stealth>(uid)
        && comp.enabled != value
    {
        comp.enabled = value;
    }
}

/// Почти невидимого осмотреть нельзя (`OnExamineAttempt`).
fn on_examine_attempt(world: &mut World, uid: Entity, event: &mut ExamineAttempt) {
    let Some((enabled, threshold)) = world
        .get::<Stealth>(uid)
        .map(|s| (s.enabled, s.examine_threshold))
    else {
        return;
    };
    if !enabled || get_visibility(world, uid) > threshold {
        return;
    }
    // Себя и то, внутри чего находишься, — можно.
    let mut source = Some(event.examiner);
    while let Some(current) = source {
        if current == uid {
            return;
        }
        source = world.parent(current);
    }
    event.cancelled = true;
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<Stealth, ComponentInit>(|world, uid, _| {
        let time = now(world);
        if let Some(mut comp) = world.get_mut::<Stealth>(uid)
            && comp.last_updated.is_none()
        {
            comp.last_updated = Some(time);
        }
    });
    world.subscribe::<Stealth, ExamineAttempt>(on_examine_attempt);
    world.subscribe::<Stealth, Examined>(|world, uid, event| {
        let Some(desc) = world
            .get::<Stealth>(uid)
            .filter(|s| s.enabled)
            .map(|s| s.examined_desc.clone())
        else {
            return;
        };
        let text = loc(
            world,
            &desc,
            &[("target", LocArg::from(world.entity_name(uid)))],
        );
        event.push_markup(text, 0);
    });
    world.subscribe::<Stealth, MobStateChanged>(|world, uid, event| {
        let dead = event.new_state == MobState::Dead;
        if let Some(mut comp) = world.get_mut::<Stealth>(uid) {
            comp.enabled = if dead { comp.enabled_on_death } else { true };
        }
    });
    world.subscribe::<StealthOnMove, MoveEvent>(|world, uid, event| {
        if event.new_parent != event.old_parent {
            return;
        }
        let Some(rate) = world
            .get::<StealthOnMove>(uid)
            .map(|s| s.movement_visibility_rate)
        else {
            return;
        };
        let delta = rate * (event.new_position - event.old_position).length();
        modify_visibility(world, uid, delta);
    });
    world.subscribe::<StealthOnMove, GetVisibilityModifiers>(|world, uid, event| {
        if let Some(rate) = world
            .get::<StealthOnMove>(uid)
            .map(|s| s.passive_visibility_rate)
        {
            event.flat_modifier += event.seconds_since_update * rate;
        }
    });
}
