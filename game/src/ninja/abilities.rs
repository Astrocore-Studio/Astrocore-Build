//! Способности перчаток рукой: высасывание батарей сети в батарею костюма, оглушение
//! током за заряд, взлом доступа дверей; создание предмета (звёзд) за заряд костюма.
//! Образец — `SharedBatteryDrainerSystem`, `BatteryDrainerSystem`, `StunProviderSystem`,
//! `EmagProviderSystem`, `SharedItemCreatorSystem`, `ItemCreatorSystem` SS14 @ 2f4a2aad.
//!
//! Как в SS14: высасывание повторяется, пока батарея костюма не полна; за раз — не больше
//! отдачи сетевой батареи за время высасывания; взлом рукой не ставит отметку взлома.

use std::time::Duration;

use astrocore_audio::AudioWorldExt;
use astrocore_ecs::{EventWorldExt, MapInit};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::{SpawnWorldExt, TransformWorldExt};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{
    BatteryDrainer, CREATE_ITEM_EVENT, CheckItemCreator, CreateItemAttempt, EmagProvider,
    EmaggedSomething, ItemCreator, NinjaBatteryChanged, StunProvider,
};
use super::gloves::ability_check;
use crate::actions::{ActionEvent, GetItemActions, ensure_action};
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::damage::DamageableWorldExt;
use crate::do_after::{
    AttemptFrequency, DoAfterArgs, DoAfterAttempt, DoAfterDone, DoAfterWorldExt,
};
use crate::emag::{EmagType, GotEmagged};
use crate::examine::loc;
use crate::hands::HandsWorldExt;
use crate::interaction::BeforeInteractHand;
use crate::popups::{PopupType, PopupWorldExt};
use crate::power::{Battery, PowerNetworkBattery};

/// Высасывание с задержкой (`DrainDoAfterEvent`).
#[derive(Debug, Clone, Copy)]
pub struct DrainDoAfter;

fn popup(world: &mut World, uid: Entity, key: &str, args: &[(&str, LocArg)], kind: PopupType) {
    let text = loc(world, key, args);
    world.popup_entity_for(&text, uid, uid, kind);
}

fn is_full(world: &World, battery: Entity) -> bool {
    world
        .get::<Battery>(battery)
        .is_some_and(|b| crate::battery::charge(world, battery) >= b.max_charge)
}

// Высасывание батарей.

fn on_drain_interact(world: &mut World, uid: Entity, event: &mut BeforeInteractHand) {
    let target = event.target;
    let Some(comp) = world.get::<BatteryDrainer>(uid).cloned() else {
        return;
    };
    let Some(battery) = comp.battery_uid else {
        return;
    };
    if event.handled || world.get::<PowerNetworkBattery>(target).is_none() {
        return;
    }
    event.handled = true;
    if is_full(world, battery) {
        popup(world, uid, "battery-drainer-full", &[], PopupType::Medium);
        return;
    }
    let mut args = DoAfterArgs::new(
        uid,
        f64::from(comp.drain_time),
        Some(target),
        None,
        Some(uid),
    );
    args.movement_threshold = 0.5;
    args.break_on_move = true;
    args.cancel_duplicate = false;
    args.attempt_frequency = AttemptFrequency::StartAndEnd;
    world.try_start_do_after(args, DrainDoAfter);
}

/// Перелить заряд (`TryDrainPower`): `true` — продолжать.
pub fn try_drain_power(world: &mut World, uid: Entity, target: Entity) -> bool {
    let Some(comp) = world.get::<BatteryDrainer>(uid).cloned() else {
        return false;
    };
    let Some(battery) = comp.battery_uid else {
        return false;
    };
    let Some(max) = world.get::<Battery>(battery).map(|b| b.max_charge) else {
        return false;
    };
    let (Some(_), Some(max_supply)) = (
        world.get::<Battery>(target),
        world
            .get::<PowerNetworkBattery>(target)
            .map(|p| p.max_supply),
    ) else {
        return false;
    };
    let available = crate::battery::charge(world, target);
    let name = LocArg::from(world.entity_name(target));
    if available.abs() < 1e-5 {
        popup(
            world,
            uid,
            "battery-drainer-empty",
            &[("battery", name)],
            PopupType::Medium,
        );
        return false;
    }
    let required = max - crate::battery::charge(world, battery);
    let max_drained = max_supply * comp.drain_time;
    let input = available
        .min(required / comp.drain_efficiency)
        .min(max_drained);
    if !crate::battery::try_use_charge(world, target, input) {
        return false;
    }
    crate::battery::change_charge(world, battery, input * comp.drain_efficiency);
    if let Some(at) = world.coordinates(target) {
        let _ = world.spawn_attached("EffectSparks", at);
    }
    world.play_entity(&comp.spark_sound, target, None);
    popup(
        world,
        uid,
        "battery-drainer-success",
        &[("battery", name)],
        PopupType::Small,
    );
    !is_full(world, battery)
}

// Оглушение.

fn on_stun_interact(world: &mut World, uid: Entity, event: &mut BeforeInteractHand) {
    let target = event.target;
    let Some(comp) = world.get::<StunProvider>(uid).cloned() else {
        return;
    };
    let Some(battery) = comp.battery_uid else {
        return;
    };
    if event.handled || !ability_check(world, uid, target) {
        return;
    }
    if target == uid || !comp.whitelist.is_valid(world, target) {
        return;
    }
    // `EnsureComp<UseDelayComponent>`: паузу заводит `set_length` ниже.
    if crate::use_delay::is_delayed(world, uid, &comp.delay_id) {
        return;
    }
    if !crate::battery::try_use_charge(world, battery, comp.stun_charge) {
        popup(world, uid, &comp.no_power_popup, &[], PopupType::Small);
        return;
    }
    world.play_entity(&comp.sound, target, None);
    world.change_damage(target, &comp.stun_damage, false, true, Some(uid));
    crate::stun::try_add_paralyze_duration(
        world,
        target,
        Some(Duration::from_secs_f64(comp.stun_time)),
        true,
    );
    let cooldown = Duration::from_secs_f64(comp.cooldown);
    crate::use_delay::set_length(world, uid, cooldown, &comp.delay_id);
    crate::use_delay::try_reset_delay(world, uid, false, &comp.delay_id);
    event.handled = true;
}

// Взлом дверей.

fn on_emag_interact(world: &mut World, uid: Entity, event: &mut BeforeInteractHand) {
    let target = event.target;
    let Some(comp) = world.get::<EmagProvider>(uid).cloned() else {
        return;
    };
    if event.handled || !ability_check(world, uid, target) {
        return;
    }
    // Как в SS14: без белого списка — отказ (`IsWhitelistFail`).
    if !comp
        .whitelist
        .as_ref()
        .is_some_and(|w| w.is_valid(world, target))
    {
        return;
    }
    if crate::tag::TagWorldExt::has_tag(world, target, &comp.access_breaker_immune_tag) {
        return;
    }
    let mut emag = GotEmagged::new(uid, EmagType::ACCESS);
    world.raise(target, &mut emag);
    if !emag.handled {
        return;
    }
    world.play_entity(&comp.emag_sound, uid, None);
    let text = format!(
        "{} emagged {} with flag(s): Access",
        world.entity_name(uid),
        world.entity_name(target)
    );
    add_admin_log(world, LogType::Emag, LogImpact::High, &text, &[], &[]);
    world.raise(uid, &mut EmaggedSomething { target });
    event.handled = true;
}

// Создание предметов.

/// Можно ли дать действие (`CheckItemCreator`).
pub fn check_item_creator(world: &mut World, uid: Entity, user: Entity) -> bool {
    let mut event = CheckItemCreator {
        user,
        cancelled: false,
    };
    world.raise(uid, &mut event);
    !event.cancelled
}

fn on_create_item(world: &mut World, uid: Entity, user: Entity) {
    let Some(comp) = world.get::<ItemCreator>(uid).cloned() else {
        return;
    };
    let Some(battery) = comp.battery else {
        return;
    };
    if !crate::battery::try_use_charge(world, battery, comp.charge) {
        popup(world, user, &comp.no_power_popup, &[], PopupType::Small);
        return;
    }
    let mut attempt = CreateItemAttempt {
        user,
        cancelled: false,
    };
    world.raise(uid, &mut attempt);
    if attempt.cancelled {
        return;
    }
    let Some(at) = world.coordinates(user) else {
        return;
    };
    if let Ok(item) = world.spawn_attached(&comp.spawned_prototype, at) {
        world.try_pickup_any_hand(user, item, true);
    }
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<BatteryDrainer, BeforeInteractHand>(on_drain_interact);
    world.subscribe::<BatteryDrainer, DoAfterAttempt<DrainDoAfter>>(|world, uid, event| {
        let battery = world.get::<BatteryDrainer>(uid).and_then(|d| d.battery_uid);
        if battery.is_none_or(|b| is_full(world, b)) {
            event.cancelled = true;
        }
    });
    world.subscribe::<BatteryDrainer, DoAfterDone<DrainDoAfter>>(|world, uid, event| {
        if event.cancelled || event.handled {
            return;
        }
        let Some(target) = event.target else {
            return;
        };
        event.repeat = try_drain_power(world, uid, target);
    });
    world.subscribe::<BatteryDrainer, NinjaBatteryChanged>(|world, uid, event| {
        if let Some(mut c) = world.get_mut::<BatteryDrainer>(uid) {
            c.battery_uid = Some(event.battery);
        }
    });
    world.subscribe::<StunProvider, BeforeInteractHand>(on_stun_interact);
    world.subscribe::<StunProvider, NinjaBatteryChanged>(|world, uid, event| {
        if let Some(mut c) = world.get_mut::<StunProvider>(uid) {
            c.battery_uid = Some(event.battery);
        }
    });
    world.subscribe::<EmagProvider, BeforeInteractHand>(on_emag_interact);
    world.subscribe::<ItemCreator, MapInit>(|world, uid, _| {
        let Some(proto) = world
            .get::<ItemCreator>(uid)
            .map(|c| c.action.clone())
            .filter(|a| !a.is_empty())
        else {
            return;
        };
        let action = ensure_action(world, uid, None, &proto);
        if let Some(mut c) = world.get_mut::<ItemCreator>(uid) {
            c.action_entity = action;
        }
    });
    world.subscribe::<ItemCreator, GetItemActions>(|world, uid, event| {
        if check_item_creator(world, uid, event.user)
            && let Some(action) = world.get::<ItemCreator>(uid).and_then(|c| c.action_entity)
        {
            event.actions.push(action);
        }
    });
    world.subscribe::<ItemCreator, ActionEvent>(|world, uid, event| {
        if event.kind != CREATE_ITEM_EVENT {
            return;
        }
        if world
            .get::<ItemCreator>(uid)
            .is_none_or(|c| c.battery.is_none())
        {
            return;
        }
        event.handled = true;
        on_create_item(world, uid, event.performer);
    });
    world.subscribe::<ItemCreator, NinjaBatteryChanged>(|world, uid, event| {
        if let Some(mut c) = world.get_mut::<ItemCreator>(uid) {
            c.battery = Some(event.battery);
        }
    });
}
