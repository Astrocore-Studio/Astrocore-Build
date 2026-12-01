//! Выдача аплинка: магазин-аплинк создаётся вне карты, получает код-мелодию и баланс
//! телекристаллов, владельцем счёта становится разум; открывается с КПК, найденного в
//! инвентаре или руках. Образец — `UplinkSystem` SS14 @ 2f4a2aad.
//!
//! Как в SS14: при выдаче магазина разыгрываются скидки по доступным владельцу товарам;
//! без КПК вживляется имплант-аплинк за цену его товара; если нельзя и это, магазин
//! удаляется.

use astrocore_ecs::{EventWorldExt, LifecycleWorldExt};
use astrocore_prototypes::PrototypeWorldExt;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use crate::access::Pda;
use crate::fixed_point::FixedPoint2;
use crate::hands::HandsWorldExt;
use crate::inventory::{Inventory, InventoryWorldExt};
use crate::pda::ringer::{GenerateUplinkCode, Note, RingerAccessUplink};
use crate::store::{
    RemoteStore, Store, StoreInitialized, get_available_listings, try_add_currency,
};

/// Прототип магазина-аплинка (`TraitorUplinkStore`).
pub const TRAITOR_UPLINK_STORE: &str = "StorePresetRemoteUplink";
/// Валюта аплинка (`TelecrystalCurrencyPrototype`).
pub const TELECRYSTAL: &str = "Telecrystal";

/// Чем кончилась выдача (`AddUplinkResult`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddUplinkResult {
    Pda,
    Implant,
    Failure,
}

/// Код для людей: «C-D-E#».
pub fn code_text(code: &[Note]) -> String {
    code.iter()
        .map(|n| n.name())
        .collect::<Vec<_>>()
        .join("-")
        .replace("sharp", "#")
}

/// Магазин вне карты.
fn spawn_store(world: &mut World) -> Option<Entity> {
    let store = world.spawn_prototype(TRAITOR_UPLINK_STORE).ok()?;
    world.initialize_and_start(store, true);
    Some(store)
}

/// Выдать аплинк (`AddUplink`).
pub fn add_uplink(
    world: &mut World,
    user: Entity,
    balance: FixedPoint2,
    uplink_entity: Option<Entity>,
    give_discounts: bool,
    bind_to_pda: bool,
) -> (AddUplinkResult, Option<Vec<Note>>) {
    let Some(store) = spawn_store(world) else {
        eprintln!("аплинк: нет прототипа {TRAITOR_UPLINK_STORE}");
        return (AddUplinkResult::Failure, None);
    };
    if let Some(code) = try_add_entity_uplink(
        world,
        user,
        balance,
        uplink_entity,
        store,
        give_discounts,
        bind_to_pda,
    ) {
        return (AddUplinkResult::Pda, Some(code));
    }
    if try_implant_uplink(world, user, store, balance, give_discounts) {
        return (AddUplinkResult::Implant, None);
    }
    world.delete_entity(store);
    (AddUplinkResult::Failure, None)
}

/// Аплинк в КПК (`TryAddEntityUplink`): код на звонке.
pub fn try_add_entity_uplink(
    world: &mut World,
    user: Entity,
    balance: FixedPoint2,
    uplink_entity: Option<Entity>,
    store: Entity,
    give_discounts: bool,
    bind_to_pda: bool,
) -> Option<Vec<Note>> {
    let target = uplink_entity.or_else(|| find_uplink_target(world, user))?;
    let mut event = GenerateUplinkCode::default();
    world.raise(store, &mut event);
    let Some(code) = event.code else {
        world.queue_delete(store);
        return None;
    };
    if bind_to_pda {
        world.ensure_comp::<RingerAccessUplink>(store);
        if let Some(mut access) = world.get_mut::<RingerAccessUplink>(store) {
            access.bound_entity = Some(target);
        }
    }
    set_uplink(world, user, store, balance, give_discounts);
    Some(code)
}

/// Владелец, баланс и скидки (`SetUplink`).
pub fn set_uplink(
    world: &mut World,
    user: Entity,
    store: Entity,
    balance: FixedPoint2,
    give_discounts: bool,
) {
    let Some(mind) = crate::mind::mind_of(world, user) else {
        return;
    };
    world.ensure_comp::<Store>(store);
    if let Some(mut comp) = world.get_mut::<Store>(store) {
        comp.account_owner = Some(mind);
        comp.balance.clear();
    }
    let currency = [(TELECRYSTAL.to_owned(), balance)].into_iter().collect();
    try_add_currency(world, &currency, store);
    let listings = get_available_listings(world, mind, store)
        .into_iter()
        .map(|l| l.id)
        .collect();
    world.raise_broadcast(&mut StoreInitialized {
        target_user: mind,
        store,
        use_discounts: give_discounts,
        listings,
    });
}

/// Запасной имплант (`FallbackUplinkImplant`).
pub const FALLBACK_UPLINK_IMPLANT: &str = "UplinkImplant";
/// Товар, цена которого вычитается за имплант (`FallbackUplinkCatalog`).
pub const FALLBACK_UPLINK_CATALOG: &str = "UplinkUplinkImplanter";

/// Имплант-аплинк (`TryImplantUplink`): баланс за вычетом цены импланта.
pub fn try_implant_uplink(
    world: &mut World,
    user: Entity,
    store: Entity,
    balance: FixedPoint2,
    give_discounts: bool,
) -> bool {
    let Some(catalog) = crate::store::data::listing_prototype(world, FALLBACK_UPLINK_CATALOG)
    else {
        return false;
    };
    let Some(cost) = catalog.original_cost.get(TELECRYSTAL).copied() else {
        return false;
    };
    let balance = if balance < cost {
        FixedPoint2::ZERO
    } else {
        balance - cost
    };
    set_uplink(world, user, store, balance, give_discounts);
    let Some(implant) = crate::implants::add_implant(world, user, FALLBACK_UPLINK_IMPLANT) else {
        return false;
    };
    if world.get::<RemoteStore>(implant).is_none() {
        eprintln!("имплант {implant:?} без магазина");
        return false;
    }
    true
}

fn is_uplink_pda(world: &World, entity: Entity) -> bool {
    world.get::<Pda>(entity).is_some() && world.get::<RemoteStore>(entity).is_some()
}

/// КПК для аплинка (`FindUplinkTarget`): слоты инвентаря по порядку, затем руки.
pub fn find_uplink_target(world: &World, user: Entity) -> Option<Entity> {
    let slots: Vec<String> = world
        .get::<Inventory>(user)
        .map(|i| i.slots.iter().map(|s| s.name.clone()).collect())
        .unwrap_or_default();
    slots
        .iter()
        .filter_map(|slot| world.slot_entity(user, slot))
        .find(|item| is_uplink_pda(world, *item))
        .or_else(|| {
            world
                .held_items(user)
                .into_iter()
                .find(|item| is_uplink_pda(world, *item))
        })
}
