//! Окно магазина на сервере: открыть и закрыть, собрать состояние (доступные товары,
//! баланс по всем валютам белого списка), разослать его удалённым окнам; жизненный
//! цикл магазина (каталог при появлении на карте, ключ окна, «только владелец»);
//! пересылка сообщений окна с удалённого доступа. Образец — `SharedStoreSystem.UI`,
//! `StoreSystem` (`OnMapInit`, `OnStartup`, `OnStoreOpenAttempt`, `RemoteStoreRelay`,
//! `OnRequestUpdate`) SS14 @ 2f4a2aad.
//!
//! Как в SS14: товары фильтруются для владельца счёта, а без него — для открывшего;
//! без покупателя (пополнение баланса) список товаров не пересчитывается; подвал окна
//! показывается, если аплинк можно запереть (`RingerUplink`); просьба обновить окно с
//! удалённого доступа ищет магазин на самом удалённом доступе и ничего не делает.
//! Отличие: сообщение «вы не владелец» показывается всегда (у нас нет тихой попытки
//! открыть).

use astrocore_ecs::{
    ComponentShutdown, ComponentStartup, EventWorldExt, LifeStage, LifecycleWorldExt, MapInit,
    MetaData,
};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::MapWorldExt;
use astrocore_net::Actor;
use astrocore_ui::{BoundUiMessage, InterfaceData, UiWorldExt, UserInterface};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{
    RefundEntityDeleted, RemoteStore, STORE_UI_KEY, STORE_UI_KIND, Store, StoreAdded,
    StoreBuyListingMessage, StoreRemoved, StoreRequestRefundMessage,
    StoreRequestUpdateInterfaceMessage, StoreRequestWithdrawMessage, StoreUpdateState,
};
use super::data::Currencies;
use super::listings::{get_available_listings, refresh_all_listings};
use crate::activatable_ui::{ActivatableUiOpenAttempt, BeforeActivatableUiOpen};
use crate::examine::loc;
use crate::popups::{PopupType, PopupWorldExt};

/// Открыть или закрыть окно (`ToggleUi`); `remote` — окно на удалённом доступе.
pub fn toggle_ui(world: &mut World, user: Entity, store: Entity, remote: Option<Entity>) {
    if world.get::<Store>(store).is_none() {
        return;
    }
    if remote.is_some_and(|r| world.get::<RemoteStore>(r).is_none()) {
        return;
    }
    if world.get::<Actor>(user).is_none() {
        return;
    }
    let target = remote.unwrap_or(store);
    if world.get::<UserInterface>(target).is_none() {
        return;
    }
    if world.ui_open_for(target, STORE_UI_KEY, user) {
        world.close_ui(target, STORE_UI_KEY, user);
    } else {
        world.open_ui(target, STORE_UI_KEY, user);
    }
    update_user_interface(world, Some(user), store);
}

/// Закрыть окно у всех (`CloseUi`).
pub fn close_ui(world: &mut World, store: Entity) {
    if world.get::<Store>(store).is_some() {
        world.close_ui_for_all(store, STORE_UI_KEY);
    }
}

/// Собрать и разослать состояние окна (`UpdateUserInterface`).
pub fn update_user_interface(world: &mut World, user: Option<Entity>, store: Entity) {
    let Some(owner) = world.get::<Store>(store).map(|s| s.account_owner) else {
        return;
    };
    if let Some(user) = user {
        let listings = get_available_listings(world, owner.unwrap_or(user), store);
        if let Some(mut comp) = world.get_mut::<Store>(store) {
            comp.last_available_listings = listings;
        }
    }
    let Some(comp) = world.get::<Store>(store) else {
        return;
    };
    let balance: Currencies = comp
        .currency_whitelist
        .iter()
        .map(|c| (c.clone(), comp.balance.get(c).copied().unwrap_or_default()))
        .collect();
    let state = StoreUpdateState {
        listings: comp.last_available_listings.clone(),
        balance,
        show_footer: crate::whitelist::has_component_named(world, store, "RingerUplink"),
        allow_refund: comp.refund_allowed,
    };
    update_remote_stores(world, store, &state);
    world.set_ui_state(store, STORE_UI_KEY, &state);
}

/// Разослать состояние окнам удалённого доступа (`UpdateRemoteStores`).
pub fn update_remote_stores(world: &mut World, store: Entity, state: &StoreUpdateState) {
    let remotes: Vec<Entity> = world
        .query::<(Entity, &RemoteStore, &UserInterface)>()
        .iter(world)
        .filter(|(_, remote, _)| remote.store == Some(store))
        .map(|(e, _, _)| e)
        .collect();
    for remote in remotes {
        world.set_ui_state(remote, STORE_UI_KEY, state);
    }
}

/// Каталог, карта появления и ключ окна (`OnMapInit`).
fn on_map_init(world: &mut World, store: Entity) {
    refresh_all_listings(world, store);
    let map = world.map_id_of(store);
    if let Some(mut comp) = world.get_mut::<Store>(store) {
        comp.starting_map = map;
    }
    world.ensure_comp::<UserInterface>(store);
    if let Some(mut ui) = world.get_mut::<UserInterface>(store) {
        ui.interfaces
            .entry(STORE_UI_KEY.to_owned())
            .or_insert_with(|| InterfaceData {
                kind: STORE_UI_KIND.to_owned(),
                interaction_range: 2.0,
            });
    }
}

/// Открыть может только владелец счёта (`OnStoreOpenAttempt`): первый открывший
/// разум становится владельцем.
fn on_open_attempt(world: &mut World, store: Entity, event: &mut ActivatableUiOpenAttempt) {
    if !world.get::<Store>(store).is_some_and(|s| s.owner_only) {
        return;
    }
    let Some(mind) = crate::mind::mind_of(world, event.user) else {
        return;
    };
    let owner = {
        let Some(mut comp) = world.get_mut::<Store>(store) else {
            return;
        };
        *comp.account_owner.get_or_insert(mind)
    };
    if owner == mind {
        return;
    }
    let name = LocArg::from(world.entity_arg(store));
    let text = loc(world, "store-not-account-owner", &[("store", name)]);
    world.popup_entity_for(&text, store, event.user, PopupType::Small);
    event.cancelled = true;
}

/// Переслать сообщение окна удалённого доступа магазину (`RemoteStoreRelay`).
fn relay<M: Clone + Send + Sync + 'static>(
    world: &mut World,
    remote: Entity,
    event: &BoundUiMessage<M>,
) {
    let Some(store) = world.get::<RemoteStore>(remote).and_then(|r| r.store) else {
        return;
    };
    if world.get::<Store>(store).is_none() {
        return;
    }
    let mut relayed = BoundUiMessage {
        entity: event.entity,
        key: event.key.clone(),
        actor: event.actor,
        message: event.message.clone(),
    };
    world.raise(store, &mut relayed);
}

fn subscribe_relay<M: Clone + Send + Sync + 'static>(world: &mut World) {
    world.subscribe::<RemoteStore, BoundUiMessage<M>>(|world, remote, event| {
        relay(world, remote, event);
    });
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<Store, MapInit>(|world, store, _| on_map_init(world, store));
    // Магазин может появиться на уже готовой сущности: КПК предателя (`OnStartup`).
    world.subscribe::<Store, ComponentStartup>(|world, store, _| {
        let stage = world.get::<MetaData>(store).map(|m| m.stage);
        if stage == Some(LifeStage::MapInitialized) {
            refresh_all_listings(world, store);
        }
        world.raise_and_broadcast(store, &mut StoreAdded);
    });
    world.subscribe::<Store, ComponentShutdown>(|world, store, _| {
        world.raise_and_broadcast(store, &mut StoreRemoved);
    });
    world.subscribe::<Store, ActivatableUiOpenAttempt>(on_open_attempt);
    world.subscribe::<Store, BeforeActivatableUiOpen>(|world, store, event| {
        update_user_interface(world, Some(event.user), store);
    });
    world.subscribe::<Store, BoundUiMessage<StoreRequestUpdateInterfaceMessage>>(
        |world, _, event| update_user_interface(world, Some(event.actor), event.entity),
    );
    subscribe_relay::<StoreRequestUpdateInterfaceMessage>(world);
    subscribe_relay::<StoreBuyListingMessage>(world);
    subscribe_relay::<StoreRequestWithdrawMessage>(world);
    subscribe_relay::<StoreRequestRefundMessage>(world);
    world.subscribe::<RemoteStore, RefundEntityDeleted>(|world, remote, event| {
        let Some(store) = world.get::<RemoteStore>(remote).and_then(|r| r.store) else {
            return;
        };
        if world.get::<Store>(store).is_some() {
            let mut relayed = *event;
            world.raise(store, &mut relayed);
        }
    });
}
