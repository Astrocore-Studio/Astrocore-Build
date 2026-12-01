//! Покупка, снятие наличных и возврат покупок. Образец — `StoreSystem.Ui`
//! (`OnBuyRequest`, `OnRequestWithdraw`, `OnRequestRefund`) SS14 @ 2f4a2aad.
//!
//! Как в SS14: перед покупкой снова проверяются категория, условия (для владельца
//! счёта или разума покупателя) и баланс; покупка вне карты появления магазина
//! запрещает возврат; товар даёт компоненты, сущность в руки (с её содержимым в списке
//! покупок), действие и событие; при неудаче улучшения действия деньги уже списаны.
//! Наличные выдаются от крупного номинала к мелкому, в руки — первая стопка каждого
//! номинала. Возврат удаляет все покупки и возвращает потраченное.
//! Отличие: купленное действие кладётся в контейнер тела покупателя — у разума нет
//! положения в мире (ADR-0022), поэтому при переселении разума действие не переходит;
//! звук покупки — без положения, только покупателю; событие товара — общее
//! [`ListingProductEvent`] с видом из данных.
//! Покупатель не из ожидаемой фракции NPC пишется в журнал строже (со щитом разума —
//! ещё строже).
//! Нет пока: улучшений действий (`ActionUpgradeSystem`: улучшение не проходит).

use astrocore_audio::AudioWorldExt;
use astrocore_data::DataNode;
use astrocore_ecs::{EventWorldExt, LifecycleWorldExt};
use astrocore_loc::EntityNameWorldExt;
use astrocore_map::{SpawnWorldExt, TransformWorldExt};
use astrocore_net::{Actor, NetEntities, NetTarget};
use astrocore_ui::BoundUiMessage;
use bevy_ecs::entity::Entity;
use bevy_ecs::hierarchy::Children;
use bevy_ecs::world::World;

use super::components::{
    Store, StoreBuyFinished, StoreBuyListingMessage, StoreRequestRefundMessage,
    StoreRequestWithdrawMessage,
};
use super::conditions::ConditionArgs;
use super::data::{currency_prototype, listing_name};
use super::listings::{buyer_mind, listing_has_category, refresh_all_listings};
use super::refund::{disable_refund, handle_refund_comp, is_on_starting_map};
use super::ui::update_user_interface;
use crate::actions::{Action, ActionsWorldExt};
use crate::admin_logs::{LogImpact, LogType, add_admin_log, player_of};
use crate::fixed_point::FixedPoint2;
use crate::hands::HandsWorldExt;

/// Событие купленного товара (`ListingData.ProductEvent`): вид — имя типа из данных.
/// Поднимается широковещательно или на покупателе (`RaiseProductEventOnUser`).
#[derive(Debug, Clone)]
pub struct ListingProductEvent {
    pub kind: String,
    pub data: DataNode,
    pub buyer: Entity,
    pub store: Entity,
}

/// Купить товар (`OnBuyRequest`).
pub fn buy(world: &mut World, store: Entity, buyer: Entity, message: &StoreBuyListingMessage) {
    let Some(comp) = world.get::<Store>(store) else {
        return;
    };
    let Some(index) = comp
        .full_listings_catalog
        .iter()
        .position(|l| l.id == message.listing)
    else {
        eprintln!("магазин: товара {} нет", message.listing);
        return;
    };
    let mut listing = comp.full_listings_catalog[index].clone();
    let owner = comp.account_owner;
    let balance = comp.balance.clone();
    if !listing_has_category(&listing, &comp.categories) {
        return;
    }
    if let Some(conditions) = &listing.conditions {
        let args = ConditionArgs {
            buyer: owner.unwrap_or_else(|| buyer_mind(world, buyer)),
            store: Some(store),
            listing: &listing,
        };
        if !conditions.iter().all(|c| c.check(world, &args)) {
            return;
        }
    }
    let cost = listing.cost();
    if cost
        .iter()
        .any(|(currency, amount)| balance.get(currency).is_none_or(|b| b < amount))
    {
        return;
    }
    if !is_on_starting_map(world, store) {
        disable_refund(world, store);
    }
    if let Some(mut comp) = world.get_mut::<Store>(store) {
        for (currency, amount) in &cost {
            let left = comp.balance.entry(currency.clone()).or_default();
            *left -= *amount;
            let spent = comp.balance_spent.entry(currency.clone()).or_default();
            *spent += *amount;
        }
    }
    if let Some(components) = &listing.product_components {
        crate::job_specials::add_prototype_components(world, buyer, components, true);
    }
    if let Some(entity) = &listing.product_entity {
        give_entity(world, store, buyer, entity);
    }
    if let Some(action) = listing
        .product_action
        .clone()
        .filter(|a| !a.trim().is_empty())
        && let Some(action) = world.add_action(buyer, &action, None)
    {
        handle_refund_comp(world, store, action);
        if let Some(upgrade) = &listing.product_upgrade_id
            && let Some(mut comp) = world.get_mut::<Store>(store)
            && let Some(target) = comp
                .full_listings_catalog
                .iter_mut()
                .find(|l| &l.id == upgrade)
        {
            target.product_action_entity = Some(action);
            if target.id == listing.id {
                listing.product_action_entity = Some(action);
            }
        }
    }
    if listing.product_upgrade_id.is_some()
        && let Some(action) = listing.product_action_entity
    {
        if let Some(mut comp) = world.get_mut::<Store>(store) {
            comp.bought_entities.retain(|e| *e != action);
        }
        // Улучшений действий пока нет: как неудача `TryUpgradeAction`.
        handle_refund_comp(world, store, action);
        return;
    }
    if let Some(node) = listing.product_event.clone() {
        let mut event = ListingProductEvent {
            kind: crate::entity_effects::tag(&node).to_owned(),
            data: node,
            buyer,
            store,
        };
        if listing.raise_product_event_on_user {
            world.raise(buyer, &mut event);
        } else {
            world.raise_broadcast(&mut event);
        }
    }
    if listing.disable_refund {
        disable_refund(world, store);
    }
    // Покупатель не из ожидаемой фракции — запись строже, со щитом разума — ещё строже.
    let mut impact = LogImpact::Low;
    let mut extra = String::new();
    let expected = world
        .get::<Store>(store)
        .and_then(|s| s.expected_faction.clone())
        .unwrap_or_default();
    if !expected.is_empty() && !crate::npc_faction::is_member_of_any(world, buyer, &expected) {
        impact = LogImpact::High;
        extra = ", but was not from an expected faction".into();
        if crate::mindshield::mindshield_status(world, buyer).0 {
            impact = LogImpact::Extreme;
            extra += " while also possessing a mindshield";
        }
    }
    let name = listing_name(world, &listing);
    let text = format!(
        "{} purchased listing \"{name}\" from {}{extra}.",
        world.entity_name(buyer),
        world.entity_name(store)
    );
    let players: Vec<_> = player_of(world, buyer).into_iter().collect();
    add_admin_log(world, LogType::StorePurchase, impact, &text, &[], &players);
    let sound = world.get_mut::<Store>(store).map(|mut comp| {
        if let Some(stored) = comp.full_listings_catalog.get_mut(index) {
            stored.purchase_amount += 1;
        }
        comp.buy_success_sound.clone()
    });
    let source = message
        .sound_source
        .and_then(|n| world.resource::<NetEntities>().entity(n));
    if let (Some(sound), Some(_)) = (sound, source)
        && let Some(session) = world.get::<Actor>(buyer).map(|a| a.session)
    {
        world.play_global(&sound, NetTarget::Session(session));
    }
    world.raise_broadcast(&mut StoreBuyFinished {
        store,
        listing: listing.id.clone(),
    });
    update_user_interface(world, Some(buyer), store);
}

/// Сущность товара в руки покупателя, с содержимым в списке покупок.
fn give_entity(world: &mut World, store: Entity, buyer: Entity, prototype: &str) {
    let Some(at) = world.coordinates(buyer) else {
        return;
    };
    let Ok(product) = world.spawn_attached(prototype, at) else {
        eprintln!("магазин: не создать {prototype}");
        return;
    };
    world.pickup_or_drop(Some(buyer), product);
    handle_refund_comp(world, store, product);
    let children: Vec<Entity> = world
        .get::<Children>(product)
        .map(|c| c.iter().copied().collect())
        .unwrap_or_default();
    if let Some(mut comp) = world.get_mut::<Store>(store) {
        comp.bought_entities.extend(children);
    }
}

/// Снять валюту наличными (`OnRequestWithdraw`).
pub fn withdraw(
    world: &mut World,
    store: Entity,
    buyer: Entity,
    message: &StoreRequestWithdrawMessage,
) {
    if message.amount <= 0 {
        return;
    }
    let amount = FixedPoint2::new(message.amount);
    let enough = world.get::<Store>(store).is_some_and(|s| {
        s.balance
            .get(&message.currency)
            .is_some_and(|b| *b >= amount)
    });
    if !enough {
        return;
    }
    let Some(proto) = currency_prototype(world, &message.currency) else {
        return;
    };
    let Some(mut cash) = proto.cash.filter(|_| proto.can_withdraw) else {
        return;
    };
    let Some(at) = world.coordinates(buyer) else {
        return;
    };
    cash.sort_by_key(|a| std::cmp::Reverse(a.0));
    let mut remaining = amount;
    for (value, prototype) in cash {
        let count = (remaining / value).float().floor() as i32;
        let spawned = crate::stack::spawn_multiple_at_position(world, &prototype, count, at);
        if let Some(first) = spawned.first() {
            world.pickup_or_drop(Some(buyer), *first);
        }
        remaining -= value * count;
    }
    if let Some(mut comp) = world.get_mut::<Store>(store) {
        let left = comp.balance.entry(message.currency.clone()).or_default();
        *left -= amount;
    }
    update_user_interface(world, Some(buyer), store);
}

/// Вернуть все покупки (`OnRequestRefund`).
pub fn refund(world: &mut World, store: Entity, buyer: Entity) {
    if !is_on_starting_map(world, store) {
        disable_refund(world, store);
        update_user_interface(world, Some(buyer), store);
    }
    let allowed = world
        .get::<Store>(store)
        .is_some_and(|s| s.refund_allowed && !s.bought_entities.is_empty());
    if !allowed {
        return;
    }
    let text = format!(
        "{} has refunded their purchases from {}",
        world.entity_name(buyer),
        world.entity_name(store)
    );
    let players: Vec<_> = player_of(world, buyer).into_iter().collect();
    add_admin_log(
        world,
        LogType::StoreRefund,
        LogImpact::Low,
        &text,
        &[],
        &players,
    );
    let count = world
        .get::<Store>(store)
        .map_or(0, |s| s.bought_entities.len());
    for i in (0..count).rev() {
        let Some(purchase) = world
            .get::<Store>(store)
            .and_then(|s| s.bought_entities.get(i).copied())
        else {
            continue;
        };
        if world.get_entity(purchase).is_err() {
            continue;
        }
        if let Some(mut comp) = world.get_mut::<Store>(store) {
            comp.bought_entities.remove(i);
        }
        if let Some(owner) = world
            .get::<Action>(purchase)
            .and_then(|a| a.attached_entity)
        {
            world.remove_action(owner, purchase);
        }
        world.delete_entity(purchase);
    }
    if let Some(mut comp) = world.get_mut::<Store>(store) {
        comp.bought_entities.clear();
        let spent = std::mem::take(&mut comp.balance_spent);
        for (currency, value) in spent {
            let entry = comp.balance.entry(currency).or_default();
            *entry += value;
        }
    }
    refresh_all_listings(world, store);
    update_user_interface(world, Some(buyer), store);
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<Store, BoundUiMessage<StoreBuyListingMessage>>(|world, store, event| {
        let message = event.message.clone();
        buy(world, store, event.actor, &message);
    });
    world.subscribe::<Store, BoundUiMessage<StoreRequestWithdrawMessage>>(|world, store, event| {
        let message = event.message.clone();
        withdraw(world, store, event.actor, &message);
    });
    world.subscribe::<Store, BoundUiMessage<StoreRequestRefundMessage>>(|world, store, event| {
        refund(world, store, event.actor);
    });
}
