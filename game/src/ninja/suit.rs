//! Костюм ниндзя: даёт ниндзя действия отзыва катаны и импульса, невидимость и звёзды
//! только ниндзя; после раскрытия силы костюма выключены на время; батарейку можно
//! только улучшить. Образец — `SharedNinjaSuitSystem`, `NinjaSuitSystem` сервера
//! SS14 @ 2f4a2aad.
//!
//! Как в SS14: раскрытие с выключением (звук, сообщение, задержка сил) срабатывает, только
//! если выключить невидимость не удалось; удачное выключение раскрывает без задержки.

use std::time::Duration;

use astrocore_audio::AudioWorldExt;
use astrocore_ecs::{EventWorldExt, MapInit};
use astrocore_map::{ContainerIsInsertingAttempt, TransformWorldExt};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{
    CheckItemCreator, CreateItemAttempt, NINJA_EMP_EVENT, NinjaBatteryChanged, NinjaSuit,
    RECALL_KATANA_EVENT, SpaceNinja,
};
use super::space_ninja::{
    assign_suit, is_ninja, ninja_battery, set_suit_power_alert, try_use_charge,
};
use crate::actions::{ActionEvent, GetItemActions, ensure_action};
use crate::examine::loc;
use crate::hands::HandsWorldExt;
use crate::inventory::{Equipped, Unequipped};
use crate::item_toggle::{ItemToggleActivateAttempt, try_deactivate};
use crate::popups::{PopupType, PopupWorldExt};
use crate::toggle_clothing::ToggleClothingCheck;

/// Прибавка к оценке самозаряжающейся батарейки за 1 Дж/с (`AutoRechargeValue`).
const AUTO_RECHARGE_VALUE: f32 = 100.0;

fn popup(world: &mut World, user: Entity, key: &str, kind: PopupType) {
    let text = loc(world, key, &[]);
    world.popup_entity_for(&text, user, user, kind);
}

/// Силы костюма выключены (`IsDisabled`).
pub fn is_disabled(world: &World, suit: Entity) -> bool {
    world
        .get::<NinjaSuit>(suit)
        .is_some_and(|s| crate::use_delay::is_delayed(world, suit, &s.disable_delay_id))
}

/// Выключены — с сообщением (`CheckDisabled`).
pub fn check_disabled(world: &mut World, suit: Entity, user: Entity) -> bool {
    if is_disabled(world, suit) {
        popup(world, user, "ninja-suit-cooldown", PopupType::Medium);
        return true;
    }
    false
}

/// Раскрыть ниндзя (`RevealNinja`).
pub fn reveal_ninja(world: &mut World, suit: Entity, user: Entity, disable: bool) {
    let Some(comp) = world.get::<NinjaSuit>(suit).cloned() else {
        return;
    };
    if try_deactivate(world, suit, Some(user), true) || !disable {
        return;
    }
    world.play_entity(&comp.reveal_sound, suit, None);
    popup(world, user, "ninja-revealed", PopupType::MediumCaution);
    crate::use_delay::try_reset_delay(world, suit, false, &comp.disable_delay_id);
}

/// Сообщить о батарейке костюму и ниндзя.
fn battery_changed(world: &mut World, suit: Entity, user: Entity, battery: Entity) {
    let mut event = NinjaBatteryChanged {
        battery,
        battery_holder: suit,
    };
    world.raise(suit, &mut event);
    world.raise(user, &mut event);
}

/// Ниндзя надел костюм (`NinjaEquipped`).
fn ninja_equipped(world: &mut World, suit: Entity, user: Entity) {
    assign_suit(world, user, Some(suit));
    set_suit_power_alert(world, user);
    if let Some(battery) = ninja_battery(world, user) {
        battery_changed(world, suit, user, battery);
    }
}

/// Ниндзя снял костюм (`UserUnequippedSuit`): перчатки выключаются.
fn user_unequipped(world: &mut World, user: Entity) {
    assign_suit(world, user, None);
    if let Some(gloves) = world.get::<SpaceNinja>(user).and_then(|n| n.gloves) {
        try_deactivate(world, gloves, Some(user), true);
    }
    set_suit_power_alert(world, user);
}

/// Оценка батарейки (`GetCellScore`).
fn cell_score(world: &World, cell: Entity) -> f32 {
    let max = world
        .get::<crate::power::Battery>(cell)
        .map_or(0.0, |b| b.max_charge);
    match world.get::<crate::battery::BatterySelfRecharger>(cell) {
        Some(recharger) => max + recharger.auto_recharge_rate * AUTO_RECHARGE_VALUE,
        None => max,
    }
}

/// Вставка батарейки: только лучше прежней (`OnSuitInsertAttempt`).
fn on_insert_attempt(world: &mut World, suit: Entity, event: &mut ContainerIsInsertingAttempt) {
    if let Some(slot) = world.get::<crate::power_cell::PowerCellSlot>(suit)
        && *event.container != *slot.cell_slot_id
    {
        return;
    }
    let Some(current) = crate::power_cell::battery_in_slot(world, suit) else {
        return;
    };
    if world.get::<crate::power::Battery>(event.entity).is_none() {
        event.cancelled = true;
        return;
    }
    let Some(user) = world.parent(suit) else {
        return;
    };
    if cell_score(world, event.entity) <= cell_score(world, current) {
        event.cancelled = true;
        popup(world, user, "ninja-cell-downgrade", PopupType::Small);
        return;
    }
    if !is_ninja(world, user) {
        return;
    }
    battery_changed(world, suit, user, event.entity);
}

/// Отозвать катану в руку (`OnRecallKatana`): заряд по расстоянию.
fn on_recall_katana(world: &mut World, suit: Entity, user: Entity) {
    let Some(comp) = world.get::<NinjaSuit>(suit).cloned() else {
        return;
    };
    let Some(katana) = world.get::<SpaceNinja>(user).and_then(|n| n.katana) else {
        return;
    };
    let distance = match (world.map_coordinates(katana), world.map_coordinates(user)) {
        (Some(a), Some(b)) => (a.position - b.position).length(),
        _ => 0.0,
    };
    if !try_use_charge(world, user, distance * comp.recall_charge) {
        popup(world, user, "ninja-no-power", PopupType::Small);
        return;
    }
    if check_disabled(world, suit, user) {
        return;
    }
    let key = if world.try_pickup_any_hand(user, katana, true) {
        "ninja-katana-recalled"
    } else {
        "ninja-hands-full"
    };
    popup(world, user, key, PopupType::Small);
}

/// Импульс вокруг ниндзя (`OnEmp`).
fn on_emp(world: &mut World, suit: Entity, user: Entity) {
    let Some(comp) = world.get::<NinjaSuit>(suit).cloned() else {
        return;
    };
    if !try_use_charge(world, user, comp.emp_charge) {
        popup(world, user, "ninja-no-power", PopupType::Small);
        return;
    }
    if check_disabled(world, suit, user) {
        return;
    }
    let Some(at) = world.map_coordinates(user) else {
        return;
    };
    crate::emp::emp_pulse(
        world,
        at,
        comp.emp_range,
        comp.emp_consumption,
        Duration::from_secs_f32(comp.emp_duration),
        Some(user),
    );
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<NinjaSuit, MapInit>(|world, suit, _| {
        let Some(comp) = world.get::<NinjaSuit>(suit).cloned() else {
            return;
        };
        let recall = ensure_action(world, suit, None, &comp.recall_katana_action);
        let emp = ensure_action(world, suit, None, &comp.emp_action);
        if let Some(mut c) = world.get_mut::<NinjaSuit>(suit) {
            c.recall_katana_action_entity = recall;
            c.emp_action_entity = emp;
        }
    });
    world.subscribe::<NinjaSuit, Equipped>(|world, suit, event| {
        if is_ninja(world, event.wearer) {
            ninja_equipped(world, suit, event.wearer);
        }
    });
    world.subscribe::<NinjaSuit, Unequipped>(|world, _, event| {
        if is_ninja(world, event.wearer) {
            user_unequipped(world, event.wearer);
        }
    });
    world.subscribe::<NinjaSuit, GetItemActions>(|world, suit, event| {
        if !is_ninja(world, event.user) {
            return;
        }
        let Some(comp) = world.get::<NinjaSuit>(suit) else {
            return;
        };
        event.actions.extend(comp.recall_katana_action_entity);
        event.actions.extend(comp.emp_action_entity);
    });
    world.subscribe::<NinjaSuit, ToggleClothingCheck>(|world, _, event| {
        if !is_ninja(world, event.user) {
            event.cancelled = true;
        }
    });
    world.subscribe::<NinjaSuit, CheckItemCreator>(|world, _, event| {
        if !is_ninja(world, event.user) {
            event.cancelled = true;
        }
    });
    world.subscribe::<NinjaSuit, CreateItemAttempt>(|world, suit, event| {
        if check_disabled(world, suit, event.user) {
            event.cancelled = true;
        }
    });
    world.subscribe::<NinjaSuit, ItemToggleActivateAttempt>(|world, suit, event| {
        if event.user.is_none_or(|u| !is_ninja(world, u)) {
            event.cancelled = true;
            return;
        }
        if is_disabled(world, suit) {
            event.cancelled = true;
            event.popup = Some(loc(world, "ninja-suit-cooldown", &[]));
        }
    });
    world.subscribe::<NinjaSuit, ContainerIsInsertingAttempt>(on_insert_attempt);
    world.subscribe::<NinjaSuit, ActionEvent>(|world, suit, event| {
        if event.handled {
            return;
        }
        match event.kind.as_str() {
            RECALL_KATANA_EVENT => {
                let user = event.performer;
                if world
                    .get::<SpaceNinja>(user)
                    .is_some_and(|n| n.katana.is_some())
                {
                    event.handled = true;
                    on_recall_katana(world, suit, user);
                }
            }
            NINJA_EMP_EVENT => {
                event.handled = true;
                on_emp(world, suit, event.performer);
            }
            _ => {}
        }
    });
}
