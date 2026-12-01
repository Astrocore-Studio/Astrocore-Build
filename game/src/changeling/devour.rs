//! Поглощение генокрадом: замах (рана), потом само поглощение (тяжёлая рана, кислота,
//! лужа живой ткани); жертва — мёртвый гуманоид без защиты, не гниющий и не зомби;
//! поглощение даёт личность и ДНК в магазин. Образец — `ChangelingDevourSystem`
//! SS14 @ 2f4a2aad.
//!
//! Как в SS14: условия проверяются при начале и снова в конце; урон поглощения наносится
//! и тогда, когда второе условие не выполнено.
//! Отличие: в сообщениях — имя, а не опознанная личность; гниения у нас нет — проверка
//! только на зомби.

use astrocore_audio::AudioWorldExt;
use astrocore_ecs::{ComponentRemove, EventWorldExt, LifecycleWorldExt, MapInit};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{
    ChangelingDevour, ChangelingDevouredEvent, ChangelingGotDevoured, DEVOUR_EVENT,
    DevourConsumeDoAfter, DevourWindupDoAfter, RecentlyDevoured,
};
use super::identity::{data_from_original, has_free_disguise_slot, has_identity};
use crate::actions::{ActionEvent, ActionsWorldExt};
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::body::HumanoidProfile;
use crate::damage::DamageableWorldExt;
use crate::do_after::{DoAfterArgs, DoAfterDone, DoAfterWorldExt};
use crate::examine::loc;
use crate::inventory::SlotFlags;
use crate::mobs::MobStateWorldExt;
use crate::popups::{PopupType, PopupWorldExt};

fn popup_self(world: &mut World, uid: Entity, key: &str, kind: PopupType) {
    let text = loc(world, key, &[]);
    world.popup_entity_for(&text, uid, uid, kind);
}

/// Сообщения себе и окружающим (`PopupEntity(self, others, …)`).
fn popup_both(world: &mut World, uid: Entity, prefix: &str, kind: PopupType) {
    let user = [("user", LocArg::from(world.entity_name(uid)))];
    let own = loc(world, &format!("{prefix}-self"), &user);
    let others = loc(world, &format!("{prefix}-others"), &user);
    world.popup_entity_split(&own, &others, uid, uid, kind);
}

/// Цель защищена одеждой (`IsTargetProtected`): верхняя одежда снижает урон из списка
/// больше порога.
pub fn is_target_protected(world: &World, target: Entity, comp: &ChangelingDevour) -> bool {
    let items = crate::inventory::worn_items(world, target, SlotFlags::OUTERCLOTHING);
    let coefficients = crate::melee::armor_coefficients(world, &items);
    comp.protective_damage_types.iter().any(|kind| {
        coefficients
            .get(kind)
            .is_some_and(|c| *c < 1.0 - comp.devour_prevention_percentage_threshold)
    })
}

/// Можно ли поглотить (`CanDevour`).
pub fn can_devour(world: &mut World, ling: Entity, victim: Entity, popup: bool) -> bool {
    can_devour_with(world, ling, victim, true, true, popup)
}

/// Можно ли поглотить с выбором проверок (`CanDevour(checkDead, checkProtected)`).
pub fn can_devour_with(
    world: &mut World,
    ling: Entity,
    victim: Entity,
    check_dead: bool,
    check_protected: bool,
    popup: bool,
) -> bool {
    let Some(comp) = world.get::<ChangelingDevour>(ling).cloned() else {
        return false;
    };
    if ling == victim {
        return false;
    }
    let fail = |world: &mut World, key: &str| {
        if popup {
            popup_self(world, ling, key, PopupType::Medium);
        }
        false
    };
    if world.get::<HumanoidProfile>(victim).is_none()
        || world
            .get::<super::components::ChangelingHorror>(victim)
            .is_some()
    {
        return fail(world, "changeling-devour-attempt-failed-cannot-devour");
    }
    if world.get::<RecentlyDevoured>(victim).is_some() {
        return fail(world, "changeling-devour-attempt-failed-devoured-recently");
    }
    if check_dead && !world.is_mob_dead(victim) {
        return fail(world, "changeling-devour-attempt-failed-not-dead");
    }
    if world.get::<crate::zombies::Zombie>(victim).is_some() {
        return fail(world, "changeling-devour-attempt-failed-rotting");
    }
    if check_protected && is_target_protected(world, victim, &comp) {
        return fail(world, "changeling-devour-attempt-failed-protected");
    }
    if !has_identity(world, ling, victim) && !has_free_disguise_slot(world, ling) {
        return fail(world, "changeling-devour-attempt-failed-no-space");
    }
    true
}

/// Поглощение даёт новую личность (`IsUniqueDevour`).
pub fn is_unique_devour(world: &World, ling: Entity, devoured: Entity) -> bool {
    data_from_original(world, ling, devoured).is_none()
}

/// Поглощение даст ДНК (`WillDevourGrantDna`).
pub fn will_devour_grant_dna(world: &World, ling: Entity, devoured: Entity) -> bool {
    data_from_original(world, ling, devoured).is_none_or(|d| !d.granted_dna)
}

fn start(world: &mut World, ling: Entity, target: Entity, delay: f64, windup: bool) {
    let mut args = DoAfterArgs::new(ling, delay, Some(target), Some(ling), Some(ling));
    args.break_on_move = true;
    args.cancel_duplicate = true;
    if windup {
        world.try_start_do_after(args, DevourWindupDoAfter);
    } else {
        world.try_start_do_after(args, DevourConsumeDoAfter);
    }
}

fn log(world: &mut World, text: &str) {
    add_admin_log(world, LogType::Action, LogImpact::Medium, text, &[], &[]);
}

/// Начать (`OnDevourAction`).
fn on_devour_action(world: &mut World, ling: Entity, event: &mut ActionEvent) {
    if event.kind != DEVOUR_EVENT || event.handled {
        return;
    }
    let Some(comp) = world.get::<ChangelingDevour>(ling).cloned() else {
        return;
    };
    let Some(target) = event.target else {
        return;
    };
    // Как в SS14: без белого списка — отказ (`IsWhitelistFailOrNull`).
    if !comp
        .whitelist
        .as_ref()
        .is_some_and(|w| w.is_valid(world, target))
    {
        return;
    }
    event.handled = true;
    if !can_devour(world, ling, target, true) {
        return;
    }
    if let Some(sound) = &comp.devour_windup_noise {
        world.play_entity(sound, ling, None);
    }
    let text = format!(
        "{} started changeling devour windup against {}",
        world.entity_name(ling),
        world.entity_name(target)
    );
    log(world, &text);
    start(world, ling, target, comp.devour_windup_time, true);
    popup_both(
        world,
        event.performer,
        "changeling-devour-begin-windup",
        PopupType::MediumCaution,
    );
}

/// Замах закончен (`OnDevourWindup`).
fn on_windup(world: &mut World, ling: Entity, event: &mut DoAfterDone<DevourWindupDoAfter>) {
    event.handled = true;
    if event.cancelled {
        return;
    }
    let Some(target) = event.target else {
        return;
    };
    let Some(comp) = world.get::<ChangelingDevour>(ling).cloned() else {
        return;
    };
    world.change_damage(target, &comp.windup_damage, true, true, Some(ling));
    popup_both(
        world,
        ling,
        "changeling-devour-begin-consume",
        PopupType::LargeCaution,
    );
    if let Some(sound) = &comp.consume_noise {
        world.play_entity(sound, ling, None);
    }
    let text = format!(
        "{} began to devour {}'s identity",
        world.entity_name(ling),
        world.entity_name(target)
    );
    log(world, &text);
    start(world, ling, target, comp.devour_consume_time, false);
}

/// Поглощение закончено (`OnDevourConsume`).
fn on_consume(world: &mut World, ling: Entity, event: &mut DoAfterDone<DevourConsumeDoAfter>) {
    event.handled = true;
    if event.cancelled {
        return;
    }
    let Some(target) = event.target else {
        return;
    };
    let Some(comp) = world.get::<ChangelingDevour>(ling).cloned() else {
        return;
    };
    world.change_damage(target, &comp.devour_damage, true, true, Some(ling));
    if !can_devour(world, ling, target, true) {
        return;
    }
    popup_both(
        world,
        ling,
        "changeling-devour-consume-complete",
        PopupType::LargeCaution,
    );
    let text = format!(
        "{} successfully devoured {}'s identity",
        world.entity_name(ling),
        world.entity_name(target)
    );
    log(world, &text);
    let unique = is_unique_devour(world, ling, target);
    let granted_dna = will_devour_grant_dna(world, ling, target);
    let obtained_identity = !has_identity(world, ling, target);
    world.raise_and_broadcast(
        ling,
        &mut ChangelingDevouredEvent {
            changeling: ling,
            devoured: target,
            obtained_identity,
            unique,
            granted_dna,
        },
    );
    world.raise(
        target,
        &mut ChangelingGotDevoured {
            changeling: ling,
            devoured: target,
            obtained_identity,
            unique,
            granted_dna,
        },
    );
    world.ensure_comp::<RecentlyDevoured>(target);
    if let Some(spill) = &comp.devour_spill {
        let mut spill = spill.clone();
        let data = crate::bloodstream::entity_blood_data(world, ling);
        spill.set_reagent_data(data);
        crate::puddle::try_spill_at_entity(world, target, &spill, false);
    }
    if granted_dna && let Some(store) = crate::store::get_store(world, ling) {
        crate::store::balance::try_add_currency(world, &comp.devour_dna_reward, store);
    }
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<ChangelingDevour, MapInit>(|world, ling, _| {
        let Some(proto) = world
            .get::<ChangelingDevour>(ling)
            .and_then(|c| c.changeling_devour_action.clone())
        else {
            return;
        };
        let action = world.add_action(ling, &proto, None);
        if let Some(mut c) = world.get_mut::<ChangelingDevour>(ling) {
            c.changeling_devour_action_entity = action;
        }
    });
    world.subscribe::<ChangelingDevour, ComponentRemove>(|world, ling, _| {
        if let Some(action) = world
            .get::<ChangelingDevour>(ling)
            .and_then(|c| c.changeling_devour_action_entity)
        {
            world.remove_action(ling, action);
        }
    });
    world.subscribe::<ChangelingDevour, ActionEvent>(on_devour_action);
    world.subscribe::<ChangelingDevour, DoAfterDone<DevourWindupDoAfter>>(on_windup);
    world.subscribe::<ChangelingDevour, DoAfterDone<DevourConsumeDoAfter>>(on_consume);
}
