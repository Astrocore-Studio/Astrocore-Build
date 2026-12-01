//! Действия от компонента: сущность получает действия при появлении (и теряет при снятии
//! компонента), предмет отдаёт их взявшему или надевшему. Привязка предмета при
//! надевании. Образец — `ActionGrantSystem`, `ActionGrantComponent`,
//! `ItemActionGrantComponent`, `BindItemOnEquipSystem`, `BindItemOnEquipComponent`
//! SS14 @ 2f4a2aad.
//!
//! Нет пока: белого списка пользователей действия (`ActionUserWhitelistComponent`).

use astrocore_ecs::{ComponentRemove, EventWorldExt, MapInit, RegistryWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::actions::{ActionsWorldExt, GetItemActions};
use crate::inventory::{Equipped, SlotFlags};

fn yes() -> bool {
    true
}

/// Действия при появлении (`ActionGrantComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionGrant {
    pub actions: Vec<String>,
    #[serde(skip)]
    pub action_entities: Vec<Entity>,
    #[serde(default = "yes")]
    pub remove_on_shutdown: bool,
}

/// Предмет отдаёт свои действия (`ItemActionGrantComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ItemActionGrant {
    /// Только надетым (не в руке и не в кармане).
    pub active_if_worn: bool,
}

/// Привязать предмет к надевшему (`BindItemOnEquipComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct BindItemOnEquip {}

/// Предмет привязан (`BindItemEvent`). На надевшем.
#[derive(Debug, Clone, Copy)]
pub struct BindItem {
    pub item: Entity,
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<ActionGrant>();
    world.register_data_component::<ItemActionGrant>();
    world.register_data_component::<BindItemOnEquip>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<ActionGrant, MapInit>(|world, uid, _| {
        let Some(actions) = world.get::<ActionGrant>(uid).map(|g| g.actions.clone()) else {
            return;
        };
        for proto in actions {
            if let Some(action) = world.add_action(uid, &proto, None)
                && let Some(mut grant) = world.get_mut::<ActionGrant>(uid)
            {
                grant.action_entities.push(action);
            }
        }
    });
    world.subscribe::<ActionGrant, ComponentRemove>(|world, uid, _| {
        let Some(grant) = world.get::<ActionGrant>(uid).cloned() else {
            return;
        };
        if !grant.remove_on_shutdown {
            return;
        }
        for action in grant.action_entities {
            world.remove_action(uid, action);
        }
    });
    world.subscribe::<ItemActionGrant, GetItemActions>(|world, uid, event| {
        let Some(grant) = world.get::<ActionGrant>(uid).cloned() else {
            return;
        };
        let worn_only = world
            .get::<ItemActionGrant>(uid)
            .is_some_and(|g| g.active_if_worn);
        if worn_only && event.slot_flags.is_none_or(|f| f == SlotFlags::POCKET) {
            return;
        }
        event.actions.extend(grant.action_entities);
    });
    world.subscribe::<BindItemOnEquip, Equipped>(|world, uid, event| {
        world.raise(event.wearer, &mut BindItem { item: uid });
    });
}
