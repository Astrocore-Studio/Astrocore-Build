//! Ограниченные заряды предметов и действий: сколько осталось, трата, восполнение со
//! временем (`AutoRecharge`), сброс при полном исцелении, отказ действия без зарядов, строка
//! осмотра. Образец — `SharedChargesSystem`, `LimitedChargesComponent`,
//! `AutoRechargeComponent`, `LimitedChargesState` SS14 @ 2f4a2aad.
//!
//! Как в SS14: текущие заряды не хранятся, а выводятся из `last_charges` и времени с
//! `last_update` (каждые `recharge_duration` секунд — заряд), с ограничением `[0,
//! max_charges]`. Компонент без заряда при запуске карты (`last_charges: 0`) получает
//! максимум, `-1` — ноль. Добавленный позже (`add_charges` без компонента) начинает с нуля
//! зарядов. Отличие: время — секунды `f64` от начала раунда, а не `TimeSpan`. Нет пока:
//! клиентского предсказания (всё считает сервер).

use astrocore_ecs::{EventWorldExt, GameTime, MapInit, RegistryWorldExt};
use astrocore_loc::LocArg;
use astrocore_net::{Appearance, AppearanceWorldExt, NetRegistryWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::actions::{ActionAttempt, ActionPerformed};
use crate::damage::Rejuvenate;
use crate::examine::{Examined, loc};

/// Ключ вида «есть заряды» (`LimitedChargesState.HasCharges`).
pub const HAS_CHARGES: &str = "enum.LimitedChargesState.HasCharges";

fn three() -> i32 {
    3
}

/// Ограниченные заряды (`LimitedChargesComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitedCharges {
    /// Сообщение при отказе действия без зарядов.
    #[serde(default)]
    pub on_fail_popup: Option<String>,
    /// Заряды на момент `last_update`.
    #[serde(default)]
    pub last_charges: i32,
    #[serde(default = "three")]
    pub max_charges: i32,
    /// Когда заряды последний раз менялись, с от начала раунда.
    #[serde(default)]
    pub last_update: f64,
}

impl Default for LimitedCharges {
    fn default() -> Self {
        Self {
            on_fail_popup: None,
            last_charges: 0,
            max_charges: 3,
            last_update: 0.0,
        }
    }
}

fn ninety() -> f64 {
    90.0
}

/// Восполнение зарядов со временем (`AutoRechargeComponent`), с на заряд.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoRecharge {
    #[serde(default = "ninety")]
    pub recharge_duration: f64,
}

impl Default for AutoRecharge {
    fn default() -> Self {
        Self {
            recharge_duration: ninety(),
        }
    }
}

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

/// Текущие заряды (`GetCurrentCharges`). Без компонента — `-1`.
pub fn current_charges(world: &World, entity: Entity) -> i32 {
    let Some(charges) = world.get::<LimitedCharges>(entity) else {
        return -1;
    };
    let mut calculated = 0;
    if let Some(recharge) = world.get::<AutoRecharge>(entity)
        && recharge.recharge_duration != 0.0
    {
        calculated = ((now(world) - charges.last_update) / recharge.recharge_duration) as i32;
    }
    (charges.last_charges + calculated).clamp(0, charges.max_charges)
}

/// Хватает ли зарядов (`HasCharges`). Без компонента — нет.
pub fn has_charges(world: &World, entity: Entity, charges: i32) -> bool {
    current_charges(world, entity) >= charges
}

/// Зарядов не осталось (`IsEmpty`). Без компонента — не пуст (`-1 != 0`).
pub fn is_empty(world: &World, entity: Entity) -> bool {
    current_charges(world, entity) == 0
}

fn update_visuals(world: &mut World, entity: Entity) {
    if world.get::<Appearance>(entity).is_none() {
        return;
    }
    let has = current_charges(world, entity) != 0;
    world.set_appearance(entity, HAS_CHARGES, has);
}

/// Добавить заряды, можно отрицательные (`AddCharges`). Нет компонента — добавится.
pub fn add_charges(world: &mut World, entity: Entity, add: i32) {
    if add == 0 {
        return;
    }
    if world.get::<LimitedCharges>(entity).is_none() {
        world.entity_mut(entity).insert(LimitedCharges::default());
    }
    let last = current_charges(world, entity);
    let charges = last + add;
    if last == charges {
        return;
    }
    let time = now(world);
    let recharge = world
        .get::<AutoRecharge>(entity)
        .map(|r| r.recharge_duration);
    {
        let mut comp = world.get_mut::<LimitedCharges>(entity).unwrap();
        if charges == comp.max_charges || last == comp.max_charges {
            // С полного запаса отсчёт восполнения начинается заново.
            comp.last_update = time;
            comp.last_charges = comp.max_charges;
        } else if let Some(duration) = recharge {
            let remainder = ((time - comp.last_update) / duration) as i32;
            comp.last_charges += remainder;
            comp.last_update += f64::from(remainder) * duration;
        }
        comp.last_charges = (comp.last_charges + add).clamp(0, comp.max_charges);
    }
    update_visuals(world, entity);
}

/// Потратить заряд (`TryUseCharge`).
pub fn try_use_charge(world: &mut World, entity: Entity) -> bool {
    try_use_charges(world, entity, 1)
}

/// Потратить заряды (`TryUseCharges`). Без компонента (`-1`) — нельзя.
pub fn try_use_charges(world: &mut World, entity: Entity, amount: i32) -> bool {
    if current_charges(world, entity) < amount {
        return false;
    }
    add_charges(world, entity, -amount);
    true
}

/// Полный запас (`ResetCharges`).
pub fn reset_charges(world: &mut World, entity: Entity) {
    if world.get::<LimitedCharges>(entity).is_none() {
        return;
    }
    let charges = current_charges(world, entity);
    let time = now(world);
    let mut comp = world.get_mut::<LimitedCharges>(entity).unwrap();
    if charges == comp.max_charges {
        return;
    }
    comp.last_charges = comp.max_charges;
    comp.last_update = time;
}

/// Задать заряды (`SetCharges`), с ограничением `[0, max]`. Компонент не добавляет.
pub fn set_charges(world: &mut World, entity: Entity, value: i32) {
    let time = now(world);
    {
        let Some(mut comp) = world.get_mut::<LimitedCharges>(entity) else {
            return;
        };
        let adjusted = value.clamp(0, comp.max_charges);
        if comp.last_charges == adjusted {
            return;
        }
        comp.last_charges = adjusted;
        comp.last_update = time;
    }
    update_visuals(world, entity);
}

/// Задать наибольший запас (`SetMaxCharges`), не меньше нуля.
pub fn set_max_charges(world: &mut World, entity: Entity, value: i32) {
    if let Some(mut comp) = world.get_mut::<LimitedCharges>(entity) {
        comp.max_charges = value.max(0);
    }
}

/// Через сколько секунд следующий заряд (`GetNextRechargeTime`). Без восполнения — 0.
pub fn next_recharge_time(world: &World, entity: Entity) -> f64 {
    let (Some(charges), Some(recharge)) = (
        world.get::<LimitedCharges>(entity),
        world.get::<AutoRecharge>(entity),
    ) else {
        return 0.0;
    };
    let full = f64::from(charges.max_charges - charges.last_charges) * recharge.recharge_duration
        + charges.last_update;
    let remaining = full - now(world);
    if remaining < 0.0 {
        return 0.0;
    }
    remaining % recharge.recharge_duration
}

fn on_map_init(world: &mut World, entity: Entity) {
    let time = now(world);
    if let Some(mut comp) = world.get_mut::<LimitedCharges>(entity) {
        if comp.last_charges == 0 {
            comp.last_charges = comp.max_charges;
        } else if comp.last_charges < 0 {
            comp.last_charges = 0;
        }
        comp.last_update = time;
    }
    update_visuals(world, entity);
}

fn on_examined(world: &mut World, entity: Entity, event: &mut Examined) {
    if !event.is_in_details_range {
        return;
    }
    let charges = current_charges(world, entity);
    let Some(max) = world.get::<LimitedCharges>(entity).map(|c| c.max_charges) else {
        return;
    };
    event.push_markup(
        loc(
            world,
            "limited-charges-charges-remaining",
            &[("charges", LocArg::from(i64::from(charges)))],
        ),
        0,
    );
    if charges == max {
        event.push_markup(loc(world, "limited-charges-max-charges", &[]), 0);
    }
    if charges == max || world.get::<AutoRecharge>(entity).is_none() {
        return;
    }
    let seconds = format!("{:.1}", next_recharge_time(world, entity));
    event.push_markup(
        loc(
            world,
            "limited-charges-recharging",
            &[("seconds", LocArg::from(seconds))],
        ),
        0,
    );
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<LimitedCharges>();
    world.register_net_serde::<LimitedCharges>();
    world.register_data_component::<AutoRecharge>();
    world.register_net_serde::<AutoRecharge>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<LimitedCharges, MapInit>(|world, entity, _| on_map_init(world, entity));
    world.subscribe::<LimitedCharges, Examined>(on_examined);
    world.subscribe::<LimitedCharges, Rejuvenate>(|world, entity, _| reset_charges(world, entity));
    world.subscribe::<LimitedCharges, ActionAttempt>(|world, action, event| {
        if event.cancelled || has_charges(world, action, 1) {
            return;
        }
        event.cancelled = true;
        if let Some(popup) = world
            .get::<LimitedCharges>(action)
            .and_then(|c| c.on_fail_popup.clone())
        {
            event.reason = Some(loc(world, &popup, &[]));
        }
    });
    world.subscribe::<LimitedCharges, ActionPerformed>(|world, action, _| {
        add_charges(world, action, -1);
    });
}

#[cfg(test)]
mod tests;
