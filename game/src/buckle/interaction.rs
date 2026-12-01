//! Как пристёгиваются: клик рукой по ремню пристёгивает себя или отстёгивает себя и других,
//! клик по пристёгнутому отстёгивает его; глаголы ремня «пристегнуть себя», «пристегнуть
//! этого» (предмет в руке) и «отстегнуть» каждого; перетаскивание себя на ремень
//! пристёгивает сразу, другого — с задержкой; значок «пристёгнут» отстёгивает. Образец —
//! `SharedBuckleSystem.Interaction`, обработчики событий `SharedBuckleSystem.Buckle` и
//! `SharedBuckleSystem.Strap` SS14 @ 2f4a2aad.
//!
//! Нет пока: отстёгивания при разборке машины (`MachineDeconstructedEvent`), исключения
//! для управляющих чужим движением (`RelayInputMover` — вместе с ним).

use astrocore_ecs::{ComponentRemove, ComponentShutdown, EntityTerminating, EventWorldExt};
use astrocore_loc::EntityNameWorldExt;
use astrocore_map::{
    ContainerGettingInsertedAttempt, EntGotInsertedIntoContainer, EntParentChanged, MoveEvent,
};
use astrocore_physics::PreventCollide;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{Buckle, BuckleDoAfter, Strap, UNBUCKLE_ALERT_EVENT};
use super::system::{
    buckle_transform_check, can_buckle, can_unbuckle, strap_has_space, strap_remove_all,
    try_buckle, try_unbuckle, unbuckle,
};
use crate::action_blocker::UpdateCanMove;
use crate::alerts::AlertClicked;
use crate::do_after::{
    AttemptFrequency, DoAfterArgs, DoAfterAttempt, DoAfterDone, DoAfterWorldExt,
};
use crate::drag_drop::{CanDropTarget, DragDropTarget};
use crate::examine::loc;
use crate::interaction::{GetInteractingEntities, InteractHand, InteractionWorldExt};
use crate::mobs::MobStateWorldExt;
use crate::pulling::{BeingPulledAttempt, PullStarted, StartPullAttempt};
use crate::standing::{DownAttempt, StandAttempt};
use crate::verbs::{GetVerbs, Verb, VerbKind};

/// Клик рукой по ремню (`OnStrapInteractHand`).
fn on_strap_hand(world: &mut World, strap: Entity, event: &mut InteractHand) {
    if event.handled {
        return;
    }
    let Some(comp) = world.get::<Strap>(strap).cloned() else {
        return;
    };
    if !comp.enabled {
        return;
    }
    let user = event.user;
    let Some(buckle) = world.get::<Buckle>(user).cloned() else {
        return;
    };
    if buckle.buckled_to.is_none()
        && comp.buckle_on_interact_hand
        && strap_has_space(world, strap, buckle.size)
    {
        try_buckle(world, user, Some(user), strap, true);
        event.handled = true;
        return;
    }
    if buckle.buckled_to == Some(strap) && try_unbuckle(world, user, Some(user), true) {
        event.handled = true;
        return;
    }
    if let Some(first) = comp.buckled_entities.iter().next().copied()
        && try_unbuckle(world, first, Some(user), true)
    {
        event.handled = true;
    }
}

/// Глаголы ремня (`AddStrapVerbs`).
fn strap_verbs(world: &mut World, strap: Entity, event: &mut GetVerbs) {
    if event.kind != VerbKind::Interaction
        || world.get::<crate::hands::Hands>(event.user).is_none()
        || !event.can_access
        || !event.can_interact
    {
        return;
    }
    let Some(comp) = world.get::<Strap>(strap).cloned() else {
        return;
    };
    if !comp.enabled {
        return;
    }
    let user = event.user;
    let unbuckle_category = loc(world, "verb-categories-unbuckle", &[]);
    let buckle_category = loc(world, "verb-categories-buckle", &[]);
    for entity in comp.buckled_entities.iter().copied() {
        let range = world.get::<Buckle>(entity).map_or(0.0, |b| b.range);
        if !world.in_range_unobstructed(user, strap, range) {
            continue;
        }
        let text = if entity == user {
            loc(world, "verb-self-target-pronoun", &[])
        } else {
            world.entity_name(entity)
        };
        let mut verb = Verb::new(VerbKind::Interaction, text, move |world| {
            try_unbuckle(world, entity, Some(user), true);
        });
        verb.category = Some(unbuckle_category.clone());
        event.verbs.push(verb);
    }
    if let Some(own) = world.get::<Buckle>(user).cloned()
        && own.buckled_to != Some(strap)
        && user != strap
        && strap_has_space(world, strap, own.size)
        && world.in_range_unobstructed(user, strap, own.range)
    {
        let text = loc(world, "verb-self-target-pronoun", &[]);
        let mut verb = Verb::new(VerbKind::Interaction, text, move |world| {
            try_buckle(world, user, Some(user), strap, true);
        });
        verb.category = Some(buckle_category.clone());
        event.verbs.push(verb);
    }
    if let Some(using) = event.using
        && let Some(other) = world.get::<Buckle>(using).cloned()
        && strap_has_space(world, strap, other.size)
        && world.in_range_unobstructed(using, strap, other.range)
    {
        let player = world.get::<astrocore_net::Actor>(using).is_some();
        let mut verb = Verb::new(
            VerbKind::Interaction,
            world.entity_name(using),
            move |world| {
                try_buckle(world, using, Some(user), strap, true);
            },
        );
        verb.category = Some(buckle_category);
        verb.priority = if player { 1 } else { -1 };
        event.verbs.push(verb);
    }
}

/// Глагол «отстегнуть» у пристёгнутого (`AddUnbuckleVerb`).
fn unbuckle_verb(world: &mut World, uid: Entity, event: &mut GetVerbs) {
    if event.kind != VerbKind::Interaction || !event.can_access || !event.can_interact {
        return;
    }
    if !world.get::<Buckle>(uid).is_some_and(Buckle::buckled) {
        return;
    }
    let user = event.user;
    if !can_unbuckle(world, uid, Some(user), false) {
        return;
    }
    let text = loc(world, "verb-categories-unbuckle", &[]);
    let mut verb = Verb::new(VerbKind::Interaction, text, move |world| {
        try_unbuckle(world, uid, Some(user), true);
    });
    verb.icon = Some("/Textures/Interface/VerbIcons/unbuckle.svg.192dpi.png".into());
    if event.target == user && event.using.is_none() {
        verb.priority = 1;
    }
    event.verbs.push(verb);
}

/// Можно ли бросить на ремень (`StrapCanDragDropOn`).
fn can_drag_drop_on(world: &mut World, strap: Entity, user: Entity, buckle: Entity) -> bool {
    let (Some(_), Some(comp)) = (
        world.get::<Strap>(strap),
        world.get::<Buckle>(buckle).cloned(),
    ) else {
        return false;
    };
    let _ = user;
    world.in_range_unobstructed(strap, buckle, comp.range)
}

/// Бросили на ремень (`OnStrapDragDropTarget`).
fn on_drag_drop(world: &mut World, strap: Entity, event: &mut DragDropTarget) {
    if !can_drag_drop_on(world, strap, event.user, event.dragged) {
        return;
    }
    if event.dragged == event.user {
        if world.get::<Buckle>(event.user).is_some() {
            event.handled = try_buckle(world, event.user, Some(event.user), strap, true);
        }
        return;
    }
    if world.get::<Buckle>(event.dragged).is_none()
        || !can_buckle(world, event.dragged, Some(event.user), strap, true)
    {
        return;
    }
    let time = world
        .get::<Strap>(strap)
        .map_or(2.0, |s| s.buckle_doafter_time);
    let mut args = DoAfterArgs::new(
        event.user,
        time,
        Some(event.dragged),
        Some(strap),
        Some(event.dragged),
    );
    args.break_on_move = true;
    args.break_on_damage = true;
    args.attempt_frequency = AttemptFrequency::EveryTick;
    world.try_start_do_after(args, BuckleDoAfter { strap });
}

/// Другого пристёгивают с задержкой: закованного или недееспособного — сразу
/// (`BuckleDoafterEarly`).
fn on_do_after_attempt(world: &mut World, _: Entity, event: &mut DoAfterAttempt<BuckleDoAfter>) {
    let Some(target) = event.target else {
        return;
    };
    let strap = event.event.strap;
    let cuffed = crate::cuffs::is_cuffed(world, target, false);
    if cuffed || world.is_incapacitated(target) {
        event.cancelled = true;
        try_buckle(world, target, Some(event.user), strap, false);
    }
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<Buckle, ComponentShutdown>(|world, uid, _| unbuckle(world, uid, None));
    world.subscribe::<Buckle, MoveEvent>(|world, uid, _| buckle_transform_check(world, uid));
    world.subscribe::<Buckle, EntParentChanged>(|world, uid, _| {
        buckle_transform_check(world, uid);
    });
    world.subscribe::<Buckle, EntGotInsertedIntoContainer>(|world, uid, _| {
        buckle_transform_check(world, uid);
    });
    world.subscribe::<Buckle, StartPullAttempt>(|world, uid, event| {
        let Some(comp) = world.get::<Buckle>(uid) else {
            return;
        };
        if comp.buckled_to == Some(event.pulled) && !comp.pull_strap {
            event.cancelled = true;
        }
    });
    world.subscribe::<Buckle, BeingPulledAttempt>(|world, uid, event| {
        if event.cancelled || !world.get::<Buckle>(uid).is_some_and(Buckle::buckled) {
            return;
        }
        if !can_unbuckle(world, uid, Some(event.puller), false) {
            event.cancelled = true;
        }
    });
    world.subscribe::<Buckle, PullStarted>(|world, uid, event| {
        if event.pulled == uid {
            unbuckle(world, uid, Some(event.puller));
        }
    });
    world.subscribe::<Buckle, AlertClicked>(|world, uid, event| {
        if event.handled || event.event != UNBUCKLE_ALERT_EVENT {
            return;
        }
        event.handled = try_unbuckle(world, uid, Some(uid), true);
    });
    world.subscribe::<Buckle, crate::entity_storage::InsertIntoEntityStorageAttempt>(
        |world, uid, event| {
            if world.get::<Buckle>(uid).is_some_and(Buckle::buckled) {
                event.cancelled = true;
            }
        },
    );
    world.subscribe::<Buckle, PreventCollide>(|world, uid, event| {
        if let Some(comp) = world.get::<Buckle>(uid)
            && comp.buckled_to == Some(event.other_entity)
            && comp.dont_collide
        {
            event.cancelled = true;
        }
    });
    world.subscribe::<Buckle, DownAttempt>(|world, uid, event| {
        if world.get::<Buckle>(uid).is_some_and(Buckle::buckled) {
            event.cancelled = true;
        }
    });
    world.subscribe::<Buckle, StandAttempt>(|world, uid, event| {
        if world.get::<Buckle>(uid).is_some_and(Buckle::buckled) {
            event.cancelled = true;
        }
    });
    world.subscribe::<Buckle, crate::throwing::ThrowPushbackAttempt>(|world, uid, event| {
        if world.get::<Buckle>(uid).is_some_and(Buckle::buckled) {
            event.cancelled = true;
        }
    });
    world.subscribe::<Buckle, UpdateCanMove>(|world, uid, event| {
        if world.get::<Buckle>(uid).is_some_and(Buckle::buckled) {
            event.cancelled = true;
        }
    });
    world.subscribe::<Buckle, DoAfterDone<BuckleDoAfter>>(|world, _, event| {
        if event.cancelled || event.handled {
            return;
        }
        let (Some(target), Some(strap)) = (event.target, event.used) else {
            return;
        };
        event.handled = try_buckle(world, target, Some(event.user), strap, false);
    });
    world.subscribe::<Buckle, DoAfterAttempt<BuckleDoAfter>>(on_do_after_attempt);
    world.subscribe::<Buckle, InteractHand>(|world, uid, event| {
        if event.handled {
            return;
        }
        if world.get::<Buckle>(uid).is_some_and(Buckle::buckled) {
            event.handled = try_unbuckle(world, uid, Some(event.user), true);
        }
    });
    world.subscribe::<Buckle, GetVerbs>(unbuckle_verb);
    world.subscribe::<Buckle, GetInteractingEntities>(|world, uid, event| {
        if let Some(strap) = world.get::<Buckle>(uid).and_then(|b| b.buckled_to) {
            event.interacting.insert(strap);
        }
    });
    // Ремень.
    world.subscribe::<Strap, ComponentRemove>(|world, uid, _| strap_remove_all(world, uid));
    world.subscribe::<Strap, crate::destructible::Destroyed>(|world, uid, _| {
        strap_remove_all(world, uid);
    });
    world.subscribe::<Strap, crate::destructible::Broken>(|world, uid, _| {
        strap_remove_all(world, uid);
    });
    world.subscribe::<Strap, EntityTerminating>(|world, uid, _| strap_remove_all(world, uid));
    world.subscribe::<Strap, ContainerGettingInsertedAttempt>(|world, uid, event| {
        if &*event.container == crate::storage::STORAGE_CONTAINER
            && world
                .get::<Strap>(uid)
                .is_some_and(|s| !s.buckled_entities.is_empty())
        {
            event.cancelled = true;
        }
    });
    world.subscribe::<Strap, crate::foldable::FoldAttempt>(|world, uid, event| {
        if event.cancelled {
            return;
        }
        event.cancelled = world
            .get::<Strap>(uid)
            .is_some_and(|s| !s.buckled_entities.is_empty());
    });
    world.subscribe::<Strap, InteractHand>(on_strap_hand);
    world.subscribe::<Strap, GetVerbs>(strap_verbs);
    world.subscribe::<Strap, CanDropTarget>(|world, strap, event| {
        event.can_drop = can_drag_drop_on(world, strap, event.user, event.dragged);
        event.handled = true;
    });
    world.subscribe::<Strap, DragDropTarget>(on_drag_drop);
    world.subscribe::<Strap, GetInteractingEntities>(|world, uid, event| {
        if let Some(s) = world.get::<Strap>(uid) {
            event.interacting.extend(s.buckled_entities.iter().copied());
        }
    });
}
