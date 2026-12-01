//! Регенеративный стазис и последний шанс генокрада. Стазис: генокрад «умирает» (с
//! предсмертным вздохом), действие переименовано и заряжается тем дольше, чем сильнее
//! раны; повторное нажатие — полное исцеление, кровь, конец кровотечения, оживление; в
//! стазисе нельзя стать призраком. Последний шанс: тело разрывается, разум переходит в
//! слизня, который может занять мёртвое тело гуманоида и сразу уйти в стазис. Образец —
//! `RegenerativeStasisSystem`, `ChangelingLastResortSystem`,
//! `ServerChangelingLastResortSystem`, компоненты `RegenerativeStasisAction`,
//! `ChangelingLastResortAbility`, `ChangelingSlug` SS14 @ 2f4a2aad.
//!
//! Как в SS14: ожившее само собой тело выходит из стазиса с задержкой нового входа.
//! Отличие: в сообщениях — имя, а не опознанная личность.
//! Нет пока: передачи наблюдателей слизню и телу (`FollowerSystem`).

use astrocore_audio::AudioWorldExt;
use astrocore_ecs::{ComponentRemove, EventWorldExt, MapInit, MetaData};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::{SpawnWorldExt, TransformWorldExt};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{
    BodyTakenByHeadslug, ChangelingHorror, ChangelingIdentity, ChangelingLastResortAbility,
    ChangelingSlug, DestructionResistance, LAST_RESORT_EVENT, RegenerativeStasisAction,
    STASIS_EVENT, TAKE_OVER_EVENT, TakeOverCorpseDoAfter,
};
use crate::action_relay::ActionRelayed;
use crate::actions::{ActionEvent, ActionsWorldExt};
use crate::body::HumanoidProfile;
use crate::damage::DamageableWorldExt;
use crate::do_after::{DoAfterArgs, DoAfterDone, DoAfterWorldExt};
use crate::examine::loc;
use crate::ghost::GhostAttempt;
use crate::mobs::{MobState, MobStateChanged, MobStateWorldExt};
use crate::popups::{PopupType, PopupWorldExt};

/// Антагонист генокрада (`ChangelingAntag`).
pub const CHANGELING_ANTAG: &str = "Changeling";

fn set_meta(world: &mut World, uid: Entity, name: Option<String>, description: Option<String>) {
    if let Some(mut meta) = world.get_mut::<MetaData>(uid) {
        if name.is_some() {
            meta.name = name;
        }
        if description.is_some() {
            meta.description = description;
        }
    }
}

/// Войти в стазис (`EnterStasis`).
pub fn enter_stasis(world: &mut World, action: Entity, target: Entity, multiplier: f32) {
    let Some(comp) = world.get::<RegenerativeStasisAction>(action).cloned() else {
        return;
    };
    if comp.is_in_stasis {
        return;
    }
    if world.is_mob_alive(target) {
        crate::crit_actions::deathgasp(world, target);
    }
    if !world.is_mob_dead(target) {
        world.change_mob_state(target, MobState::Dead, None);
    }
    let text = loc(world, "changeling-stasis-enter", &[]);
    world.popup_entity_for(&text, target, target, PopupType::MediumCaution);
    if let Some(mut c) = world.get_mut::<RegenerativeStasisAction>(action) {
        c.is_in_stasis = true;
    }
    let damage = f64::from(world.total_damage(target).float());
    let duration = (comp.min_stasis_cooldown + comp.bonus_cooldown_per_damage * damage)
        .clamp(comp.min_stasis_cooldown, comp.max_stasis_cooldown)
        * f64::from(multiplier);
    let name = loc(world, "changeling-stasis-active-name", &[]);
    let description = loc(world, "changeling-stasis-active-desc", &[]);
    set_meta(world, action, Some(name), Some(description));
    world.set_toggled(action, true);
    world.set_action_cooldown(action, duration);
}

/// Выйти из стазиса (`ExitStasis`).
pub fn exit_stasis(world: &mut World, action: Entity, target: Entity) {
    let Some(comp) = world.get::<RegenerativeStasisAction>(action).cloned() else {
        return;
    };
    if !comp.is_in_stasis {
        return;
    }
    world.clear_all_damage(target);
    if let Some(blood) = world
        .get::<crate::bloodstream::Bloodstream>(target)
        .cloned()
    {
        crate::bloodstream::regulate_blood_level(
            world,
            target,
            blood.blood_reference_solution.max_volume,
        );
        crate::bloodstream::modify_bleed_amount(world, target, -blood.bleed_amount);
    }
    world.change_mob_state(target, MobState::Alive, None);
    let own = loc(world, "changeling-stasis-exit", &[]);
    let others = loc(
        world,
        "changeling-stasis-exit-others",
        &[("user", LocArg::from(world.entity_name(target)))],
    );
    world.popup_entity_split(&own, &others, target, target, PopupType::MediumCaution);
    if let Some(sound) = &comp.exit_sound {
        world.play_entity(sound, target, None);
    }
    if let Some(mut c) = world.get_mut::<RegenerativeStasisAction>(action) {
        c.is_in_stasis = false;
    }
    set_meta(world, action, comp.initial_name, comp.initial_description);
    world.set_toggled(action, false);
}

/// Стазис прерван оживлением (`CancelStasis`).
pub fn cancel_stasis(world: &mut World, action: Entity) {
    let Some(comp) = world.get::<RegenerativeStasisAction>(action).cloned() else {
        return;
    };
    if !comp.is_in_stasis {
        return;
    }
    if let Some(mut c) = world.get_mut::<RegenerativeStasisAction>(action) {
        c.is_in_stasis = false;
    }
    set_meta(world, action, comp.initial_name, comp.initial_description);
    world.set_toggled(action, false);
    world.set_action_cooldown(action, comp.min_stasis_cooldown);
}

/// Последний шанс (`OnLastResortAction`).
fn on_last_resort(world: &mut World, uid: Entity, event: &mut ActionEvent) {
    if event.kind != LAST_RESORT_EVENT || event.handled {
        return;
    }
    let performer = event.performer;
    let Some(mind) = crate::mind::mind_of(world, performer) else {
        return;
    };
    let Some(comp) = world.get::<ChangelingLastResortAbility>(uid).cloned() else {
        return;
    };
    event.handled = true;
    world.play_entity(&comp.sound, performer, None);
    let Some(at) = world.coordinates(performer) else {
        return;
    };
    let Ok(slug) = world.spawn_attached(&comp.slug_prototype, at) else {
        return;
    };
    crate::ghost_roles::make_sentient(world, slug, true, true);
    crate::mind::transfer_to(world, mind, Some(slug), false, false);
    if let Some(mut resistance) = world.get_mut::<DestructionResistance>(performer) {
        resistance.enabled = false;
    }
    crate::gibbing::gib(world, performer, true);
}

/// Можно ли занять тело (`CanTakeOver`).
pub fn can_take_over(world: &mut World, user: Entity, target: Entity, popups: bool) -> bool {
    if world.get::<HumanoidProfile>(target).is_none()
        || world.get::<ChangelingHorror>(target).is_some()
    {
        return false;
    }
    if world.get::<ChangelingIdentity>(target).is_some()
        || world.get::<crate::zombies::Zombie>(target).is_some()
    {
        if popups {
            let text = loc(world, "changeling-takeover-is-changeling", &[]);
            world.popup_entity_for(&text, user, user, PopupType::Small);
        }
        return false;
    }
    if world.is_mob_dead(target) {
        return true;
    }
    if popups {
        let text = loc(world, "changeling-takeover-not-dead", &[]);
        world.popup_entity_for(&text, user, user, PopupType::Small);
    }
    false
}

/// Начать захват трупа (`OnTakeOverCorpseAction`).
fn on_take_over_action(world: &mut World, slug: Entity, event: &mut ActionEvent) {
    if event.kind != TAKE_OVER_EVENT || event.handled {
        return;
    }
    let Some(target) = event.target else {
        return;
    };
    if !can_take_over(world, slug, target, true) {
        return;
    }
    event.handled = true;
    let Some(comp) = world.get::<ChangelingSlug>(slug).cloned() else {
        return;
    };
    if let Some(sound) = &comp.sound {
        world.play_entity(sound, slug, None);
    }
    let text = loc(
        world,
        "changeling-takeover-start-others",
        &[("user", LocArg::from(world.entity_name(slug)))],
    );
    world.popup_entity(&text, slug, PopupType::MediumCaution);
    let mut args = DoAfterArgs::new(
        slug,
        comp.take_over_duration,
        Some(target),
        None,
        Some(slug),
    );
    args.break_on_damage = true;
    args.break_on_move = true;
    args.require_can_interact = false;
    world.try_start_do_after(args, TakeOverCorpseDoAfter);
}

/// Занять труп (`TakeOverCorpse`).
fn take_over_corpse(world: &mut World, slug: Entity, target: Entity, mind: Entity) {
    let Some(comp) = world.get::<ChangelingSlug>(slug).cloned() else {
        return;
    };
    crate::mind::transfer_to(world, mind, Some(target), false, false);
    crate::antag_selection::assign_antag_components(world, target, CHANGELING_ANTAG);
    let mut event = BodyTakenByHeadslug {
        target,
        start_stasis: comp.auto_stasis,
        stasis_duration_multiplier: comp.auto_stasis_duration_multiplier,
    };
    world.raise(target, &mut event);
    astrocore_ecs::LifecycleWorldExt::queue_delete(world, slug);
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<RegenerativeStasisAction, MapInit>(|world, action, _| {
        let (name, description) = world
            .get::<MetaData>(action)
            .map(|m| (m.name.clone(), m.description.clone()))
            .unwrap_or_default();
        let name = name.or_else(|| Some(world.entity_name(action)));
        if let Some(mut c) = world.get_mut::<RegenerativeStasisAction>(action) {
            c.initial_name = name;
            c.initial_description = description;
        }
    });
    world.subscribe::<RegenerativeStasisAction, ActionRelayed<MobStateChanged>>(
        |world, action, event| {
            let in_stasis = world
                .get::<RegenerativeStasisAction>(action)
                .is_some_and(|c| c.is_in_stasis);
            if event.args.new_state == MobState::Alive && in_stasis {
                cancel_stasis(world, action);
            }
        },
    );
    world.subscribe::<RegenerativeStasisAction, ActionRelayed<GhostAttempt>>(
        |world, action, event| {
            let Some(comp) = world.get::<RegenerativeStasisAction>(action) else {
                return;
            };
            if !comp.allow_ghosting && comp.is_in_stasis {
                event.args.cancelled = true;
            }
        },
    );
    world.subscribe::<RegenerativeStasisAction, ActionEvent>(|world, action, event| {
        if event.kind != STASIS_EVENT {
            return;
        }
        let in_stasis = world
            .get::<RegenerativeStasisAction>(action)
            .is_some_and(|c| c.is_in_stasis);
        if in_stasis {
            exit_stasis(world, action, event.performer);
            event.handled = true;
            return;
        }
        enter_stasis(world, action, event.performer, 1.0);
    });
    world.subscribe::<RegenerativeStasisAction, ActionRelayed<BodyTakenByHeadslug>>(
        |world, action, event| {
            if event.args.start_stasis {
                let multiplier = event.args.stasis_duration_multiplier;
                enter_stasis(world, action, event.args.target, multiplier);
            }
        },
    );
    world.subscribe::<crate::actions::Actions, BodyTakenByHeadslug>(|world, uid, event| {
        crate::action_relay::relay_to_actions(world, uid, event);
    });
    world.subscribe::<ChangelingLastResortAbility, ActionEvent>(on_last_resort);
    world.subscribe::<ChangelingSlug, MapInit>(|world, slug, _| {
        let Some(proto) = world
            .get::<ChangelingSlug>(slug)
            .and_then(|c| c.action.clone())
        else {
            return;
        };
        let action = world.add_action(slug, &proto, None);
        if let Some(mut c) = world.get_mut::<ChangelingSlug>(slug) {
            c.action_entity = action;
        }
    });
    world.subscribe::<ChangelingSlug, ComponentRemove>(|world, slug, _| {
        if let Some(action) = world
            .get::<ChangelingSlug>(slug)
            .and_then(|c| c.action_entity)
        {
            world.remove_action(slug, action);
        }
    });
    world.subscribe::<ChangelingSlug, ActionEvent>(on_take_over_action);
    world.subscribe::<ChangelingSlug, DoAfterDone<TakeOverCorpseDoAfter>>(|world, slug, event| {
        event.handled = true;
        let Some(target) = event.target.filter(|_| !event.cancelled) else {
            return;
        };
        if !can_take_over(world, event.user, target, false) {
            return;
        }
        if let Some(mind) = crate::mind::mind_of(world, event.user) {
            take_over_corpse(world, slug, target, mind);
        }
    });
}
