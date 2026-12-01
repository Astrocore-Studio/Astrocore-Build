//! Пересылка событий носителя в импланты: имплант-аплинк отвечает на поиск магазина и
//! вложение валюты (только если носитель вкладывает себе), смена состояния тела доходит
//! до имплантов. Образец — `SharedSubdermalImplantSystem.Relays`,
//! `SharedStoreSystem.OnImplantInsertAttempt` SS14 @ 2f4a2aad.
//!
//! Как в SS14: пересылка идёт по имплантам по порядку, изменённое событие возвращается
//! носителю. Нет пока: пересылки речи, имени говорящего, опознания, маски голоса, щита
//! разума, хамелеона и самоубийства — их систем ещё нет.

use astrocore_ecs::EventWorldExt;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::subdermal::{Implanted, implants_of};
use crate::mobs::MobStateChanged;
use crate::store::RemoteStore;
use crate::store::components::{CurrencyInsertAttempt, GetStore};

/// Событие носителя, пересланное импланту (`ImplantRelayEvent<T>`).
#[derive(Debug, Clone)]
pub struct ImplantRelay<T> {
    pub args: T,
    pub implanted_entity: Entity,
}

/// Переслать импланты носителя и вернуть изменённое событие (`RefRelayToImplantEvent`).
pub fn relay_to_implants<T: Clone + Send + Sync + 'static>(
    world: &mut World,
    implanted: Entity,
    args: &mut T,
) {
    let mut relay = ImplantRelay {
        args: args.clone(),
        implanted_entity: implanted,
    };
    for implant in implants_of(world, implanted) {
        world.raise(implant, &mut relay);
    }
    *args = relay.args;
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<Implanted, MobStateChanged>(|world, entity, event| {
        let mut args = *event;
        relay_to_implants(world, entity, &mut args);
    });
    world.subscribe::<Implanted, CurrencyInsertAttempt>(|world, entity, event| {
        relay_to_implants(world, entity, event);
    });
    world.subscribe::<Implanted, GetStore>(|world, entity, event| {
        if event.store.is_none() {
            relay_to_implants(world, entity, event);
        }
    });
    // Магазин импланта-аплинка (`OnGetStore` через пересылку).
    world.subscribe::<RemoteStore, ImplantRelay<GetStore>>(|world, implant, event| {
        if event.args.store.is_some() {
            return;
        }
        if let Some(store) = crate::store::balance::get_remote_store(world, implant) {
            event.args.store = Some(store);
        }
    });
    // Вложить в имплант может только сам носитель (`OnImplantInsertAttempt`).
    world.subscribe::<RemoteStore, ImplantRelay<CurrencyInsertAttempt>>(|_, implant, event| {
        if event.args.user == event.args.target {
            event.args.target_override = Some(implant);
        } else {
            event.args.cancelled = true;
        }
    });
}
