//! Возврат покупок: купленное помнит магазин и время покупки; возврат запрещается, если
//! покупку использовали после срока или магазин покинул карту появления. Образец —
//! `StoreSystem.Refund`, `StoreRefundComponent`, `StoreSystem.Ui` (`HandleRefundComp`,
//! `IsOnStartingMap`, `DisableRefund`) SS14 @ 2f4a2aad.
//!
//! Как в SS14: использованием считаются вложение и извлечение из контейнера самой
//! покупки (как владельца контейнера), выполнение действия, использование в руке и
//! выстрел; при удалении покупки магазин забывает её; при удалении магазина покупки
//! забывают магазин.

use astrocore_ecs::{EntityTerminating, EventWorldExt, GameTime, LifecycleWorldExt};
use astrocore_map::{EntInsertedIntoContainer, EntRemovedFromContainer, MapWorldExt};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{RefundEntityDeleted, Store, StoreRefund};
use crate::actions::ActionPerformed;
use crate::guns::AttemptShoot;
use crate::interaction::UseInHand;

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

/// Запомнить покупку (`HandleRefundComp`).
pub fn handle_refund_comp(world: &mut World, store: Entity, purchase: Entity) {
    if let Some(mut comp) = world.get_mut::<Store>(store) {
        comp.bought_entities.push(purchase);
    }
    world.ensure_comp::<StoreRefund>(purchase);
    let time = now(world);
    if let Some(mut refund) = world.get_mut::<StoreRefund>(purchase) {
        refund.store_entity = Some(store);
        refund.bought_time = Some(time);
    }
}

/// Магазин на карте появления (`IsOnStartingMap`).
pub fn is_on_starting_map(world: &World, store: Entity) -> bool {
    world.get::<Store>(store).map(|s| s.starting_map) == Some(world.map_id_of(store))
}

/// Запретить возврат (`DisableRefund`).
pub fn disable_refund(world: &mut World, store: Entity) {
    if let Some(mut comp) = world.get_mut::<Store>(store) {
        comp.refund_allowed = false;
    }
}

/// Покупку использовали: после срока или вне карты появления возврат запрещается
/// (`CheckDisableRefund`).
fn check_disable_refund(world: &mut World, purchase: Entity) {
    let Some(refund) = world.get::<StoreRefund>(purchase).cloned() else {
        return;
    };
    let Some(store) = refund.store_entity else {
        return;
    };
    if !world.get::<Store>(store).is_some_and(|s| s.refund_allowed) {
        return;
    }
    // Без времени покупки срок не наступил (`null + TimeSpan` в SS14 — `null`).
    let in_time = refund
        .bought_time
        .is_some_and(|t| now(world) < t + refund.disable_time);
    if is_on_starting_map(world, store) && in_time {
        return;
    }
    disable_refund(world, store);
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<StoreRefund, EntRemovedFromContainer>(|world, e, _| {
        check_disable_refund(world, e);
    });
    world.subscribe::<StoreRefund, EntInsertedIntoContainer>(|world, e, _| {
        check_disable_refund(world, e);
    });
    world.subscribe::<StoreRefund, ActionPerformed>(|world, e, _| check_disable_refund(world, e));
    world.subscribe::<StoreRefund, UseInHand>(|world, e, _| check_disable_refund(world, e));
    world.subscribe::<StoreRefund, AttemptShoot>(|world, e, event| {
        if !event.cancelled {
            check_disable_refund(world, e);
        }
    });
    // Магазин удаляется: покупки его забывают (`OnStoreTerminating`).
    world.subscribe::<Store, EntityTerminating>(|world, store, _| {
        let bought = world
            .get::<Store>(store)
            .map(|s| s.bought_entities.clone())
            .unwrap_or_default();
        for purchase in bought {
            if let Some(mut refund) = world.get_mut::<StoreRefund>(purchase) {
                refund.store_entity = None;
            }
        }
    });
    // Покупка удаляется: магазин её забывает (`OnRefundTerminating`).
    world.subscribe::<StoreRefund, EntityTerminating>(|world, purchase, _| {
        let Some(store) = world
            .get::<StoreRefund>(purchase)
            .and_then(|r| r.store_entity)
        else {
            return;
        };
        world.raise(store, &mut RefundEntityDeleted { uid: purchase });
    });
    world.subscribe::<Store, RefundEntityDeleted>(|world, store, event| {
        if let Some(mut comp) = world.get_mut::<Store>(store) {
            comp.bought_entities.retain(|e| *e != event.uid);
        }
    });
}
