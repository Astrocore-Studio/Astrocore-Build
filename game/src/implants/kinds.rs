//! Виды имплантов и их действия: автоимплант при появлении, имплант-хранилище (открыть
//! действием, при извлечении содержимое падает рядом), заменяющий имплант, спуск
//! действием импланта, имплант-аплинк (открыть магазин действием, при вживлении найти
//! аплинк владельца или создать пустой). Образец — `AutoImplantSystem`,
//! `StorageImplantSystem`, `ReplacementImplantSystem`, `TriggerOnActivateImplantSystem`,
//! `UplinkSystem.OnRemoteStoreImplanted`, `StoreSystem.OnImplantActivate`,
//! `SharedStorageSystem.OnImplantActivate` SS14 @ 2f4a2aad.

use astrocore_ecs::{EventWorldExt, LifecycleWorldExt, MapInit, RegistryWorldExt};
use astrocore_map::ContainerWorldExt;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use super::subdermal::{IMPLANT_SLOT, ImplantImplanted, ImplantRemoved, add_implants};
use crate::actions::ActionEvent;
use crate::pda::ringer::RingerAccessUplink;
use crate::storage::StorageWorldExt;
use crate::store::{RemoteStore, Store};
use crate::trigger::TriggerOnActivateImplant;
use crate::whitelist::EntityWhitelist;

/// Импланты при появлении (`AutoImplantComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoImplant {
    pub implants: Vec<String>,
}

/// Имплант-хранилище (`StorageImplantComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct StorageImplant {}

/// Заменяет импланты из списка (`ReplacementImplantComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReplacementImplant {
    pub whitelist: EntityWhitelist,
}

/// Содержимое имплант-хранилища — рядом с имплантом (`OnImplantRemoved`).
fn drop_storage(world: &mut World, implant: Entity) {
    let contained = world
        .container(implant, crate::storage::STORAGE_CONTAINER)
        .map(|c| c.entities().to_vec())
        .unwrap_or_default();
    for item in contained {
        let _ = world.remove_from_container(item, None);
    }
}

/// Имплант-аплинк вживлён: аплинк владельца, иначе пустой (`OnRemoteStoreImplanted`).
fn on_remote_store_implanted(world: &mut World, implant: Entity, implanted: Entity) {
    let Some(mind) = crate::mind::mind_of(world, implanted) else {
        return;
    };
    let mut stores: Vec<(Entity, Option<Entity>)> = world
        .query::<(Entity, &RingerAccessUplink, &Store)>()
        .iter(world)
        .map(|(e, _, s)| (e, s.account_owner))
        .collect();
    stores.sort_by_key(|(e, _)| *e);
    if let Some((store, _)) = stores.into_iter().find(|(_, owner)| *owner == Some(mind)) {
        crate::store::balance::set_remote_store(world, implant, Some(store));
        return;
    }
    let Ok(store) = astrocore_prototypes::PrototypeWorldExt::spawn_prototype(
        world,
        crate::uplink::system::TRAITOR_UPLINK_STORE,
    ) else {
        return;
    };
    world.initialize_and_start(store, true);
    crate::store::balance::set_remote_store(world, implant, Some(store));
    crate::uplink::system::set_uplink(
        world,
        implanted,
        store,
        crate::fixed_point::FixedPoint2::ZERO,
        false,
    );
    eprintln!("имплант-аплинк: у носителя не было аплинка");
}

pub(super) fn register(world: &mut World) {
    world.register_data_component::<AutoImplant>();
    world.register_data_component::<StorageImplant>();
    world.register_data_component::<ReplacementImplant>();
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<AutoImplant, MapInit>(|world, entity, _| {
        let implants = world
            .get::<AutoImplant>(entity)
            .map(|a| a.implants.clone())
            .unwrap_or_default();
        add_implants(world, entity, &implants);
    });
    world.subscribe::<StorageImplant, ImplantRemoved>(|world, implant, _| {
        drop_storage(world, implant);
    });
    // Заменяющий имплант удаляет подходящие прежние (`OnImplantImplanted`).
    world.subscribe::<ReplacementImplant, ImplantImplanted>(|world, implant, event| {
        let Some(whitelist) = world
            .get::<ReplacementImplant>(implant)
            .map(|r| r.whitelist.clone())
        else {
            return;
        };
        let others = world
            .container(event.implanted, IMPLANT_SLOT)
            .map(|c| c.entities().to_vec())
            .unwrap_or_default();
        for other in others {
            if other != implant && whitelist.is_valid(world, other) {
                world.queue_delete(other);
            }
        }
    });
    world.subscribe::<RemoteStore, ImplantImplanted>(|world, implant, event| {
        on_remote_store_implanted(world, implant, event.implanted);
    });
    // Действия имплантов поднимаются на самом импланте.
    world.subscribe::<TriggerOnActivateImplant, ActionEvent>(|world, implant, event| {
        if event.kind != "ActivateImplantEvent" {
            return;
        }
        let key = world
            .get::<TriggerOnActivateImplant>(implant)
            .and_then(|t| t.key_out.clone());
        crate::trigger::trigger(world, implant, Some(event.performer), key.as_deref());
        event.handled = true;
    });
    world.subscribe::<crate::storage::Storage, ActionEvent>(|world, implant, event| {
        if event.handled || event.kind != "OpenStorageImplantEvent" {
            return;
        }
        world.open_storage_ui(implant, event.performer, false);
        event.handled = true;
    });
    world.subscribe::<RemoteStore, ActionEvent>(|world, implant, event| {
        if event.kind != "OpenUplinkImplantEvent" {
            return;
        }
        if let Some(store) = crate::store::balance::get_remote_store(world, implant) {
            crate::store::toggle_ui(world, event.performer, store, Some(implant));
        }
    });
}
