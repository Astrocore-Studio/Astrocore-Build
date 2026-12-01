//! Команда `addcurrency <сущность> <валюта> <количество>`: пополнить магазин. Образец —
//! `StoreSystem.Command` SS14 @ 2f4a2aad.
//!
//! Как в SS14: право — «веселье» (`Fun`); неверное число или сущность без магазина —
//! молча ничего; неизвестная валюта — ошибка; валюта вне белого списка не добавляется.

use astrocore_console::{ConsoleCommand, ConsoleShell, ConsoleWorldExt};
use astrocore_net::{NetEntities, NetEntity};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::balance::try_add_currency;
use super::components::Store;
use super::data::{Currencies, has_currency};
use crate::fixed_point::FixedPoint2;

fn entity_of(world: &World, text: &str) -> Option<Entity> {
    let number = text.parse::<u32>().ok()?;
    world.resource::<NetEntities>().entity(NetEntity(number))
}

fn add_currency_command(world: &mut World, shell: &mut ConsoleShell, args: &[String]) {
    if args.len() != 3 {
        shell.write_error("Argument length must be 3");
        return;
    }
    let (Some(store), Ok(amount)) = (entity_of(world, &args[0]), args[2].parse::<f32>()) else {
        return;
    };
    let currency = &args[1];
    if !has_currency(world, currency) {
        shell.write_error(format!("Unknown currency {currency}"));
        return;
    }
    if world.get::<Store>(store).is_none() {
        return;
    }
    let value: Currencies = [(currency.clone(), FixedPoint2::from_f32(amount))]
        .into_iter()
        .collect();
    try_add_currency(world, &value, store);
}

fn add_currency_complete(world: &World, _: &ConsoleShell, args: &[String]) -> Vec<String> {
    match args.len() {
        1 => {
            let mut stores: Vec<String> = world
                .try_query::<(&NetEntity, &Store)>()
                .map(|mut q| q.iter(world).map(|(n, _)| n.0.to_string()).collect())
                .unwrap_or_default();
            stores.sort();
            stores
        }
        2 => entity_of(world, &args[0])
            .and_then(|e| world.get::<Store>(e))
            .map(|s| s.currency_whitelist.clone())
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

pub(super) fn install(world: &mut World) {
    world.register_command(ConsoleCommand {
        name: "addcurrency",
        description: "Adds currency to the specified store",
        help: "addcurrency <uid> <currency prototype> <amount>",
        execute: add_currency_command,
        complete: Some(add_currency_complete),
    });
}
