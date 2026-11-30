//! Деньги станции: счета отделов (карго 2000, остальные по 1000), доход каждые 50 с
//! (2 кредита в секунду) по долям отделов, выручка — основной счёт получает свою долю, остаток
//! делится по долям; ценовой сканер — цена при щелчке и глаголом. Образец —
//! `SharedCargoSystem` (`GetBalanceFromAccount`, `CreateAccountDistribution`,
//! `TryAdjustBankAccount`, `TrySetBankAccount`, `UpdateBankAccount`), `CargoSystem.UpdateConsole`
//! (доход), `StationBankAccountComponent`, `BankBalanceUpdatedEvent`, `CargoAccountPrototype`,
//! `SharedPriceGunSystem`, `PriceGunSystem`, `PriceGunComponent` SS14 @ 2f4a2aad.
//!
//! Нет пока: штрафа за угон (`HijackBeaconSuccessEvent`) — вместе с маяком угона; у сканера —
//! проверки работ утилизаторов — вместе с утилем.

use std::collections::BTreeMap;

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{EventWorldExt, GameTime, GameWorldExt, MapInit, RegistryWorldExt, Update};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::examine::loc;
use crate::interaction::AfterInteract;
use crate::popups::{PopupType, PopupWorldExt};
use crate::verbs::{GetVerbs, Verb, VerbKind};

fn cargo() -> String {
    "Cargo".into()
}

fn half() -> f64 {
    0.5
}

fn three_quarters() -> f64 {
    0.75
}

fn default_accounts() -> BTreeMap<String, i32> {
    [
        ("Cargo", 2000),
        ("Engineering", 1000),
        ("Medical", 1000),
        ("Science", 1000),
        ("Security", 1000),
        ("Service", 1000),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect()
}

fn default_distribution() -> BTreeMap<String, f64> {
    [
        ("Cargo", 0.0),
        ("Engineering", 0.2),
        ("Medical", 0.2),
        ("Science", 0.2),
        ("Security", 0.2),
        ("Service", 0.2),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect()
}

fn two() -> i32 {
    2
}

fn fifty() -> f64 {
    50.0
}

/// Счета станции (`StationBankAccountComponent`). Времена — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StationBankAccount {
    #[serde(default = "cargo")]
    pub primary_account: String,
    #[serde(default = "half")]
    pub primary_cut: f64,
    #[serde(default = "three_quarters")]
    pub lockbox_cut: f64,
    #[serde(default = "default_accounts")]
    pub accounts: BTreeMap<String, i32>,
    #[serde(default = "default_distribution")]
    pub revenue_distribution: BTreeMap<String, f64>,
    #[serde(default = "two")]
    pub increase_per_second: i32,
    #[serde(default)]
    pub next_income_time: f64,
    #[serde(default = "fifty", deserialize_with = "crate::signal_timer::seconds")]
    pub income_delay: f64,
}

/// Баланс изменился (`BankBalanceUpdatedEvent`). На станции и широковещательно.
#[derive(Debug, Clone)]
pub struct BankBalanceUpdated {
    pub station: Entity,
    pub balance: BTreeMap<String, i32>,
}

/// Счёт отдела (`CargoAccountPrototype`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CargoAccount {
    pub id: String,
    pub name: String,
    pub code: String,
    pub color: Option<astrocore_math::Color>,
    pub radio_channel: String,
    pub acquisition_slip: String,
}

/// Счёт по прототипу `cargoAccount`.
pub fn cargo_account(world: &World, id: &str) -> Option<CargoAccount> {
    let node = world
        .get_resource::<astrocore_prototypes::Prototypes>()?
        .resolved_node("cargoAccount", id)?;
    let text = |key: &str| {
        node.get(key)
            .and_then(astrocore_data::DataNode::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    Some(CargoAccount {
        id: id.to_owned(),
        name: text("name"),
        code: text("code"),
        color: astrocore_math::Color::from_hex(&text("color")),
        radio_channel: text("radioChannel"),
        acquisition_slip: text("acquisitionSlip"),
    })
}

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

fn raise_updated(world: &mut World, station: Entity) {
    let Some(balance) = world
        .get::<StationBankAccount>(station)
        .map(|b| b.accounts.clone())
    else {
        return;
    };
    let mut event = BankBalanceUpdated { station, balance };
    world.raise(station, &mut event);
    world.raise_broadcast(&mut event);
}

/// Баланс счёта (`GetBalanceFromAccount`).
pub fn balance(world: &World, station: Entity, account: &str) -> i32 {
    world
        .get::<StationBankAccount>(station)
        .and_then(|b| b.accounts.get(account).copied())
        .unwrap_or(0)
}

/// Доли выручки (`CreateAccountDistribution`): основному — его доля, остальное по долям.
pub fn create_account_distribution(bank: &StationBankAccount) -> BTreeMap<String, f64> {
    let mut distribution = BTreeMap::new();
    distribution.insert(bank.primary_account.clone(), bank.primary_cut);
    let remaining = 1.0 - bank.primary_cut;
    for (account, percentage) in &bank.revenue_distribution {
        *distribution.entry(account.clone()).or_insert(0.0) += remaining * percentage;
    }
    distribution
}

/// Прибавить к счёту (`TryAdjustBankAccount`); нет счёта и не создавать — `false`.
pub fn try_adjust_bank_account(
    world: &mut World,
    station: Entity,
    account: &str,
    money: i32,
    create: bool,
) -> bool {
    {
        let Some(mut bank) = world.get_mut::<StationBankAccount>(station) else {
            return false;
        };
        if !bank.accounts.contains_key(account) && !create {
            return false;
        }
        *bank.accounts.entry(account.to_owned()).or_insert(0) += money;
    }
    raise_updated(world, station);
    true
}

/// Задать счёт (`TrySetBankAccount`).
pub fn try_set_bank_account(
    world: &mut World,
    station: Entity,
    account: &str,
    money: i32,
    create: bool,
) -> bool {
    {
        let Some(mut bank) = world.get_mut::<StationBankAccount>(station) else {
            return false;
        };
        if !bank.accounts.contains_key(account) && !create {
            return false;
        }
        bank.accounts.insert(account.to_owned(), money);
    }
    raise_updated(world, station);
    true
}

/// Разнести деньги по долям (`UpdateBankAccount`): доля каждого округляется.
pub fn update_bank_account(
    world: &mut World,
    station: Entity,
    balance_added: i32,
    distribution: &BTreeMap<String, f64>,
) {
    {
        let Some(mut bank) = world.get_mut::<StationBankAccount>(station) else {
            return;
        };
        for (account, percent) in distribution {
            let added = (percent * f64::from(balance_added)).round_ties_even() as i32;
            *bank.accounts.entry(account.clone()).or_insert(0) += added;
        }
    }
    raise_updated(world, station);
}

/// Деньги на один счёт.
pub fn update_bank_account_single(
    world: &mut World,
    station: Entity,
    balance_added: i32,
    account: &str,
) {
    let distribution = BTreeMap::from([(account.to_owned(), 1.0)]);
    update_bank_account(world, station, balance_added, &distribution);
}

/// Доход станций (`UpdateConsole`).
fn update(world: &mut World) {
    let time = now(world);
    let due: Vec<(Entity, StationBankAccount)> = world
        .query::<(Entity, &StationBankAccount)>()
        .iter(world)
        .filter(|(_, b)| time >= b.next_income_time)
        .map(|(e, b)| (e, b.clone()))
        .collect();
    for (station, bank) in due {
        if let Some(mut stored) = world.get_mut::<StationBankAccount>(station) {
            stored.next_income_time += stored.income_delay;
        }
        let added =
            (f64::from(bank.increase_per_second) * bank.income_delay).round_ties_even() as i32;
        update_bank_account(world, station, added, &bank.revenue_distribution);
    }
}

fn appraiser() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Items/appraiser.ogg")
}

/// Ценовой сканер (`PriceGunComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PriceGun {
    #[serde(default = "appraiser")]
    pub appraisal_sound: SoundSpecifier,
}

/// Оценить (`GetPriceOrBounty`); на перезарядке — `false`.
pub fn appraise(world: &mut World, gun: Entity, target: Entity, user: Entity) -> bool {
    if world.get::<crate::use_delay::UseDelay>(gun).is_none()
        || crate::use_delay::is_delayed(world, gun, crate::use_delay::DEFAULT_ID)
    {
        return false;
    }
    // Ящик выполненной награды — не цена, а подтверждение.
    let text = if crate::cargo_bounty::is_bounty_complete(world, target).0 {
        loc(world, "price-gun-bounty-complete", &[])
    } else {
        let price = crate::pricing::get_price(world, target, true);
        let object = LocArg::from(world.entity_arg(target));
        loc(
            world,
            "price-gun-pricing-result",
            &[
                ("object", object),
                ("price", LocArg::from(format!("{price:.2}"))),
            ],
        )
    };
    world.popup_entity_for(&text, user, user, PopupType::Small);
    if let Some(sound) = world
        .get::<PriceGun>(gun)
        .map(|g| g.appraisal_sound.clone())
    {
        world.play_entity(&sound, gun, None);
    }
    crate::use_delay::try_reset_delay(world, gun, false, crate::use_delay::DEFAULT_ID);
    true
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<StationBankAccount>();
    world.register_data_component::<PriceGun>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<StationBankAccount, MapInit>(|world, station, _| {
        let time = now(world);
        if let Some(mut bank) = world.get_mut::<StationBankAccount>(station) {
            bank.next_income_time = time + bank.income_delay;
        }
    });
    world.subscribe::<PriceGun, GetVerbs>(|world, gun, event| {
        if event.kind != VerbKind::Utility
            || !event.can_access
            || !event.can_interact
            || event.using.is_none()
        {
            return;
        }
        let (user, target) = (event.user, event.target);
        let object = LocArg::from(world.entity_arg(target));
        let text = loc(world, "price-gun-verb-text", &[]);
        let message = loc(world, "price-gun-verb-message", &[("object", object)]);
        let mut verb = Verb::new(VerbKind::Utility, text, move |world| {
            appraise(world, gun, target, user);
        });
        verb.message = Some(message);
        event.verbs.push(verb);
    });
    world.subscribe::<PriceGun, AfterInteract>(|world, gun, event| {
        let Some(target) = event.target else {
            return;
        };
        if !event.can_reach || event.handled {
            return;
        }
        event.handled |= appraise(world, gun, target, event.user);
    });
    world.add_game_systems(Update, update);
}

#[cfg(test)]
mod tests;
