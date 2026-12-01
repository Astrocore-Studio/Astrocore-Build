//! Пристегнуть и отстегнуть: проверки (белый и чёрный списки ремня, досягаемость без
//! препятствий, один контейнер, руки у пристёгивающего, место на ремне, ремень не внутри
//! пристёгиваемого, события-запреты), пристёгнутый становится дочерним ремню с его отступом,
//! встаёт или ложится по ремню, получает значок; сдвинулся, сменил родителя, попал в
//! контейнер — отстёгивается; при отстёгивании встаёт рядом с ремнём. Образец —
//! `SharedBuckleSystem.Buckle`, `SharedBuckleSystem.Strap` SS14 @ 2f4a2aad.
//!
//! Как в SS14: отстегнуться можно не раньше `delay` после пристёгивания; закованного или
//! недееспособного другой пристёгивает сразу, не дожидаясь задержки.
//! Нет пока: поворота пристёгнутого лёжа (`RotationVisuals`), передачи тяги сочленений
//! (`SetRelay`), сброса скоростей тела (`ResetDynamics` — тело и так встаёт на ремень).

use astrocore_audio::AudioWorldExt;
use astrocore_ecs::{EventWorldExt, GameTime};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::{ContainerWorldExt, EntityCoordinates, Transform, TransformWorldExt};
use astrocore_math::{Angle, Vec2};
use astrocore_net::AppearanceWorldExt;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{
    BUCKLE_BUCKLED, BUCKLED_ALERT_CATEGORY, Buckle, BuckleAttempt, BuckleChanged, STRAP_STATE,
    Strap, StrapPosition,
};
use crate::action_blocker::ActionBlockerWorldExt;
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::examine::loc;
use crate::interaction::InteractionWorldExt;
use crate::mobs::MobStateWorldExt;
use crate::popups::{PopupType, PopupWorldExt};
use crate::standing::StandingWorldExt;

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

/// Пристёгнут ли (`IsBuckled`).
pub fn is_buckled(world: &World, uid: Entity) -> bool {
    world.get::<Buckle>(uid).is_some_and(Buckle::buckled)
}

/// Привязать к ремню или отвязать (`SetBuckledTo`).
fn set_buckled_to(world: &mut World, buckle: Entity, strap: Option<Entity>) {
    if let Some(old) = world.get::<Buckle>(buckle).and_then(|b| b.buckled_to)
        && let Some(mut s) = world.get_mut::<Strap>(old)
    {
        s.buckled_entities.remove(&buckle);
    }
    let alert = strap.and_then(|s| {
        let mut comp = world.get_mut::<Strap>(s)?;
        comp.buckled_entities.insert(buckle);
        Some(comp.buckled_alert_type.clone())
    });
    match alert {
        Some(alert) => crate::alerts::show_alert(world, buckle, &alert, None),
        None => crate::alerts::clear_alert_category(world, buckle, BUCKLED_ALERT_CATEGORY),
    }
    let time = now(world);
    if let Some(mut b) = world.get_mut::<Buckle>(buckle) {
        b.buckled_to = strap;
        b.buckle_time = Some(time);
    }
    crate::action_blocker::update_can_move(world, buckle);
    world.set_appearance(buckle, STRAP_STATE, strap.is_some());
}

fn popup_to_user(world: &mut World, user: Option<Entity>, key: &str, owner: Entity) {
    let Some(user) = user else {
        return;
    };
    let text = loc(
        world,
        key,
        &[("owner", LocArg::from(world.entity_name(owner)))],
    );
    world.popup_entity_for(&text, user, user, PopupType::Small);
}

/// В одном контейнере или оба вне контейнеров (`IsInSameOrNoContainer`).
fn same_or_no_container(world: &World, a: Entity, b: Entity) -> bool {
    let owner = |e| {
        world
            .containing_container(e)
            .map(|c| (c.owner, c.id.clone()))
    };
    owner(a) == owner(b)
}

/// Свободно ли место на ремне (`StrapHasSpace`).
pub fn strap_has_space(world: &World, strap: Entity, buckle_size: i32) -> bool {
    let Some(comp) = world.get::<Strap>(strap) else {
        return false;
    };
    let used: i32 = comp
        .buckled_entities
        .iter()
        .map(|b| world.get::<Buckle>(*b).map_or(0, |b| b.size))
        .sum();
    comp.size - used >= buckle_size
}

/// Можно ли пристегнуть (`CanBuckle`).
pub fn can_buckle(
    world: &mut World,
    buckle: Entity,
    user: Option<Entity>,
    strap: Entity,
    popup: bool,
) -> bool {
    let (Some(strap_comp), Some(buckle_comp)) = (
        world.get::<Strap>(strap).cloned(),
        world.get::<Buckle>(buckle).cloned(),
    ) else {
        return false;
    };
    let fail = strap_comp
        .whitelist
        .as_ref()
        .is_some_and(|w| !w.is_valid(world, buckle))
        || strap_comp
            .blacklist
            .as_ref()
            .is_some_and(|w| w.is_valid(world, buckle));
    if fail {
        if popup && let Some(user) = user {
            let text = loc(world, "buckle-component-cannot-fit-message", &[]);
            world.popup_entity_for(&text, user, user, PopupType::Medium);
        }
        return false;
    }
    if !world.in_range_unobstructed(buckle, strap, buckle_comp.range) {
        return false;
    }
    if !same_or_no_container(world, buckle, strap) {
        return false;
    }
    if let Some(u) = user
        && world.get::<crate::hands::Hands>(u).is_none()
        && strap != u
    {
        if popup {
            popup_to_user(world, user, "buckle-component-no-hands-message", buckle);
        }
        return false;
    }
    let self_key = |own: &str, other: &str| {
        if Some(buckle) == user {
            own.to_owned()
        } else {
            other.to_owned()
        }
    };
    if buckle_comp.buckled() && !try_unbuckle(world, buckle, user, true) {
        if popup {
            let key = self_key(
                "buckle-component-already-buckled-message",
                "buckle-component-other-already-buckled-message",
            );
            popup_to_user(world, user, &key, buckle);
        }
        return false;
    }
    // Ремень внутри пристёгиваемого.
    let mut parent = world.parent(strap);
    while let Some(p) = parent {
        if p == buckle {
            if popup {
                let key = self_key(
                    "buckle-component-cannot-buckle-message",
                    "buckle-component-other-cannot-buckle-message",
                );
                popup_to_user(world, user, &key, buckle);
            }
            return false;
        }
        parent = world.parent(p);
    }
    if !strap_has_space(world, strap, buckle_comp.size) {
        if popup {
            let key = self_key(
                "buckle-component-cannot-buckle-message",
                "buckle-component-other-cannot-buckle-message",
            );
            popup_to_user(world, user, &key, buckle);
        }
        return false;
    }
    let mut attempt = BuckleAttempt {
        strap,
        buckle,
        user,
        popup,
        unbuckle: false,
        cancelled: false,
    };
    world.raise(buckle, &mut attempt);
    if attempt.cancelled {
        return false;
    }
    world.raise(strap, &mut attempt);
    !attempt.cancelled
}

/// Пристегнуть (`TryBuckle`).
pub fn try_buckle(
    world: &mut World,
    buckle: Entity,
    user: Option<Entity>,
    strap: Entity,
    popup: bool,
) -> bool {
    if world.get::<Buckle>(buckle).is_none() || !can_buckle(world, buckle, user, strap, popup) {
        return false;
    }
    do_buckle(world, buckle, strap, user);
    true
}

fn log(world: &mut World, user: Option<Entity>, buckle: Entity, strap: Entity, verb: &str) {
    let Some(user) = user else {
        return;
    };
    let text = if user == buckle {
        format!(
            "{} {verb} themselves {} {}",
            world.entity_name(user),
            if verb == "buckled" { "to" } else { "from" },
            world.entity_name(strap)
        )
    } else {
        format!(
            "{} {verb} {} {} {}",
            world.entity_name(user),
            world.entity_name(buckle),
            if verb == "buckled" { "to" } else { "from" },
            world.entity_name(strap)
        )
    };
    add_admin_log(world, LogType::Action, LogImpact::Low, &text, &[], &[]);
}

/// Пристегнуть без проверок (`Buckle`).
fn do_buckle(world: &mut World, buckle: Entity, strap: Entity, user: Option<Entity>) {
    let Some(comp) = world.get::<Strap>(strap).cloned() else {
        return;
    };
    log(world, user, buckle, strap, "buckled");
    world.play_entity(&comp.buckle_sound, strap, user);
    set_buckled_to(world, buckle, Some(strap));
    world.set_appearance(strap, STRAP_STATE, true);
    world.set_appearance(buckle, BUCKLE_BUCKLED, true);
    let _ = world.set_coordinates(
        buckle,
        EntityCoordinates::new(strap, comp.buckle_offset),
        Some(Angle::ZERO),
    );
    match comp.position {
        StrapPosition::Stand => {
            world.stand(buckle, true);
        }
        StrapPosition::Down => {
            world.down(buckle, false, true);
        }
        StrapPosition::None => {}
    }
    let mut event = BuckleChanged {
        strap,
        buckle,
        buckled: true,
    };
    world.raise(strap, &mut event);
    world.raise(buckle, &mut event);
}

/// Можно ли отстегнуть (`CanUnbuckle`).
pub fn can_unbuckle(world: &mut World, buckle: Entity, user: Option<Entity>, popup: bool) -> bool {
    let Some(comp) = world.get::<Buckle>(buckle).cloned() else {
        return false;
    };
    let Some(strap) = comp.buckled_to else {
        return false;
    };
    if world.get::<Strap>(strap).is_none() {
        set_buckled_to(world, buckle, None);
        return false;
    }
    if comp
        .buckle_time
        .is_some_and(|t| now(world) < t + comp.delay)
    {
        return false;
    }
    if let Some(user) = user {
        if !world.in_range_unobstructed(user, strap, comp.range) {
            return false;
        }
        if user != buckle && !world.can_complex_interact(user) && user != strap {
            return false;
        }
    }
    let mut attempt = BuckleAttempt {
        strap,
        buckle,
        user,
        popup,
        unbuckle: true,
        cancelled: false,
    };
    world.raise(buckle, &mut attempt);
    if attempt.cancelled {
        return false;
    }
    world.raise(strap, &mut attempt);
    !attempt.cancelled
}

/// Отстегнуть с проверками (`TryUnbuckle`).
pub fn try_unbuckle(world: &mut World, buckle: Entity, user: Option<Entity>, popup: bool) -> bool {
    if !can_unbuckle(world, buckle, user, popup) {
        return false;
    }
    unbuckle(world, buckle, user);
    true
}

/// Отстегнуть без проверок (`Unbuckle`).
pub fn unbuckle(world: &mut World, buckle: Entity, user: Option<Entity>) {
    let Some(strap) = world.get::<Buckle>(buckle).and_then(|b| b.buckled_to) else {
        return;
    };
    let Some(comp) = world.get::<Strap>(strap).cloned() else {
        set_buckled_to(world, buckle, None);
        return;
    };
    log(world, user, buckle, strap, "unbuckled");
    world.play_entity(&comp.unbuckle_sound, strap, user);
    set_buckled_to(world, buckle, None);
    // Встать рядом с ремнём (`PlaceNextTo`) с его поворотом и отступом.
    if world.parent(buckle) == Some(strap)
        && let Some(transform) = world.get::<Transform>(strap).cloned()
        && let Some(parent) = world.parent(strap)
    {
        let rotation = world
            .world_transform(strap)
            .map_or(Angle::ZERO, |t| t.rotation);
        let parent_rotation = world
            .world_transform(parent)
            .map_or(Angle::ZERO, |t| t.rotation);
        let position = transform.local_position() + comp.buckle_offset;
        let _ = world.set_coordinates(
            buckle,
            EntityCoordinates::on_level(parent, position, transform.level()),
            Some(rotation - parent_rotation),
        );
    }
    let occupied = world
        .get::<Strap>(strap)
        .is_some_and(|s| !s.buckled_entities.is_empty());
    world.set_appearance(strap, STRAP_STATE, occupied);
    world.set_appearance(buckle, BUCKLE_BUCKLED, false);
    if world.get::<crate::stun::KnockedDown>(buckle).is_some() || world.is_incapacitated(buckle) {
        world.down(buckle, false, false);
    } else {
        world.stand(buckle, false);
    }
    let mut event = BuckleChanged {
        strap,
        buckle,
        buckled: false,
    };
    world.raise(buckle, &mut event);
    world.raise(strap, &mut event);
}

/// Отстегнуть всех с ремня (`StrapRemoveAll`).
pub fn strap_remove_all(world: &mut World, strap: Entity) {
    let buckled: Vec<Entity> = world
        .get::<Strap>(strap)
        .map(|s| s.buckled_entities.iter().copied().collect())
        .unwrap_or_default();
    for buckle in buckled {
        unbuckle(world, buckle, Some(buckle));
    }
}

/// Включить или выключить ремень (`StrapSetEnabled`).
pub fn strap_set_enabled(world: &mut World, strap: Entity, enabled: bool) {
    let changed = world.get_mut::<Strap>(strap).is_some_and(|mut s| {
        let changed = s.enabled != enabled;
        s.enabled = enabled;
        changed
    });
    if changed && !enabled {
        strap_remove_all(world, strap);
    }
}

/// Пристёгнутый сдвинулся, сменил родителя или попал в контейнер (`BuckleTransformCheck`).
pub fn buckle_transform_check(world: &mut World, buckle: Entity) {
    let Some(strap) = world.get::<Buckle>(buckle).and_then(|b| b.buckled_to) else {
        return;
    };
    let Some(offset) = world.get::<Strap>(strap).map(|s| s.buckle_offset) else {
        set_buckled_to(world, buckle, None);
        return;
    };
    if world.parent(buckle) != Some(strap) || world.is_in_container_or_nested(buckle) {
        unbuckle(world, buckle, None);
        return;
    }
    let local = world
        .get::<Transform>(buckle)
        .map_or(Vec2::ZERO, Transform::local_position);
    if (local - offset).length_squared() > 1e-5 {
        unbuckle(world, buckle, None);
    }
}
