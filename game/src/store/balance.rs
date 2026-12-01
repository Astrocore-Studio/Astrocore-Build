//! Баланс магазина: вложить валюту в магазин, найти магазин сущности (свой или удалённый),
//! пополнить баланс, открыть встроенный магазин действием. Образец — `SharedStoreSystem`
//! SS14 @ 2f4a2aad.
//!
//! Как в SS14: валюта вкладывается взаимодействием предметом с магазином; цена стопки —
//! цена штуки на число штук; пополнение отклоняется целиком, если хоть одной валюты нет
//! в белом списке; вложенная валюта обнуляется и удаляется. Нет пока: имплантов
//! (`ImplantRelayEvent`: аплинк-имплант).

use astrocore_ecs::{EventWorldExt, LifecycleWorldExt};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{Currency, CurrencyInsertAttempt, GetStore, RemoteStore, Store};
use super::data::Currencies;
use super::ui::update_user_interface;
use crate::examine::loc;
use crate::interaction::AfterInteract;
use crate::popups::{PopupType, PopupWorldExt};
use crate::stack::{Stack, StackWorldExt};

/// Магазин сущности (`GetStore`): свой или через `GetStore`.
pub fn get_store(world: &mut World, entity: Entity) -> Option<Entity> {
    if world.get::<Store>(entity).is_some() {
        return Some(entity);
    }
    let mut event = GetStore::default();
    world.raise(entity, &mut event);
    event.store
}

/// Магазин удалённого доступа (`GetRemoteStore`).
pub fn get_remote_store(world: &World, entity: Entity) -> Option<Entity> {
    let store = world.get::<RemoteStore>(entity)?.store?;
    world.get::<Store>(store).is_some().then_some(store)
}

/// Задать магазин удалённого доступа (`SetRemoteStore`).
pub fn set_remote_store(world: &mut World, entity: Entity, store: Option<Entity>) {
    if let Some(mut remote) = world.get_mut::<RemoteStore>(entity) {
        remote.store = store;
    }
}

fn stack_count(world: &World, entity: Entity) -> Option<i32> {
    world.get::<Stack>(entity).map(|s| s.count)
}

/// Стоимость валюты с учётом стопки (`GetCurrencyValue`).
pub fn currency_value(world: &World, entity: Entity) -> Currencies {
    let Some(currency) = world.get::<Currency>(entity) else {
        return Currencies::new();
    };
    let amount = stack_count(world, entity).unwrap_or(1);
    currency
        .price
        .iter()
        .map(|(k, v)| (k.clone(), *v * amount))
        .collect()
}

/// Вложить сущность-валюту в магазин (`TryAddCurrency(currency, store)`).
pub fn try_add_currency_entity(world: &mut World, currency: Entity, store: Entity) -> bool {
    let Some(price) = world.get::<Currency>(currency).map(|c| c.price.clone()) else {
        return false;
    };
    if world.get::<Store>(store).is_none() {
        return false;
    }
    let stack = stack_count(world, currency);
    let value = match stack {
        Some(count) if count != 1 => price.iter().map(|(k, v)| (k.clone(), *v * count)).collect(),
        _ => price,
    };
    if !try_add_currency(world, &value, store) {
        return false;
    }
    // Чтобы валюту не вложили дважды за тик.
    if let Some(mut c) = world.get_mut::<Currency>(currency) {
        c.price.clear();
    }
    if stack.is_some() {
        world.set_stack_count(currency, 0);
    }
    world.queue_delete(currency);
    true
}

/// Пополнить баланс (`TryAddCurrency(dictionary, store)`).
pub fn try_add_currency(world: &mut World, currency: &Currencies, store: Entity) -> bool {
    let Some(mut comp) = world.get_mut::<Store>(store) else {
        return false;
    };
    if currency
        .keys()
        .any(|k| !comp.currency_whitelist.contains(k))
    {
        return false;
    }
    for (kind, amount) in currency {
        let entry = comp.balance.entry(kind.clone()).or_default();
        *entry += *amount;
    }
    update_user_interface(world, None, store);
    true
}

/// Вложить валюту взаимодействием (`OnAfterInteract`).
fn on_after_interact(world: &mut World, currency: Entity, event: &mut AfterInteract) {
    if event.handled || !event.can_reach {
        return;
    }
    let Some(target) = event.target else {
        return;
    };
    let Some(store) = get_store(world, target) else {
        return;
    };
    let mut attempt = CurrencyInsertAttempt {
        user: event.user,
        target,
        used: event.used,
        store,
        target_override: None,
        cancelled: false,
    };
    world.raise(target, &mut attempt);
    if attempt.cancelled {
        return;
    }
    if !try_add_currency_entity(world, currency, store) {
        return;
    }
    event.handled = true;
    let used = LocArg::from(world.entity_arg(event.used));
    let shown = LocArg::from(world.entity_arg(attempt.target_override.unwrap_or(target)));
    let text = loc(
        world,
        "store-currency-inserted",
        &[("used", used), ("target", shown)],
    );
    world.popup_entity_for(&text, target, event.user, PopupType::Small);
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<Currency, AfterInteract>(on_after_interact);
    // Магазин на другой сущности (`OnGetStore`).
    world.subscribe::<RemoteStore, GetStore>(|world, entity, event| {
        if event.store.is_some() {
            return;
        }
        if let Some(store) = get_remote_store(world, entity) {
            event.store = Some(store);
        }
    });
    // Встроенный магазин открывается действием (`OnIntrinsicStoreAction`).
    world.subscribe::<Store, crate::actions::ActionEvent>(|world, store, event| {
        if event.kind == "IntrinsicStoreActionEvent" {
            super::ui::toggle_ui(world, event.performer, store, None);
        }
    });
}
