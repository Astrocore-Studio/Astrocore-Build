//! Переключаемая одежда: надетая вещь даёт действие «включить/выключить»; снятая может
//! выключаться. Переключатель компонентов: включённый предмет добавляет компоненты себе
//! или носящему, выключенный — убирает. Образец — `ToggleClothingSystem`,
//! `ToggleClothingComponent`, `ComponentTogglerSystem`, `ComponentTogglerComponent`
//! SS14 @ 2f4a2aad.
//!
//! Как в SS14: действие даётся только надетой вещи (если `mustEquip`), и его можно
//! запретить событием проверки на вещи.

use astrocore_data::DataNode;
use astrocore_ecs::{EventWorldExt, MapInit, RegistryWorldExt};
use astrocore_map::TransformWorldExt;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::actions::{ActionEvent, ActionsWorldExt, GetItemActions};
use crate::inventory::Unequipped;
use crate::item_toggle::{ItemToggled, is_activated, toggle, try_deactivate};

/// Переключаемая одежда (`ToggleClothingComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToggleClothing {
    pub action: String,
    #[serde(skip)]
    pub action_entity: Option<Entity>,
    #[serde(default)]
    pub disable_on_unequip: bool,
    #[serde(default = "yes")]
    pub must_equip: bool,
}

fn yes() -> bool {
    true
}

/// Можно ли дать действие (`ToggleClothingCheckEvent`). На вещи.
#[derive(Debug, Clone, Copy)]
pub struct ToggleClothingCheck {
    pub user: Entity,
    pub cancelled: bool,
}

/// Переключатель компонентов (`ComponentTogglerComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComponentToggler {
    /// Компоненты (`- type: Имя`).
    pub components: Vec<DataNode>,
    #[serde(default)]
    pub remove_components: Option<Vec<DataNode>>,
    /// Добавлять родителю (носящему), а не самой вещи.
    #[serde(default)]
    pub parent: bool,
    #[serde(skip)]
    pub target: Option<Entity>,
}

/// Включение и выключение (`ComponentTogglerSystem.OnToggled`).
fn on_toggled(world: &mut World, uid: Entity, event: &mut ItemToggled) {
    let Some(comp) = world.get::<ComponentToggler>(uid).cloned() else {
        return;
    };
    if event.activated {
        let target = if comp.parent {
            world.parent(uid)
        } else {
            Some(uid)
        };
        let Some(target) = target.filter(|t| world.get_entity(*t).is_ok()) else {
            return;
        };
        if let Some(mut c) = world.get_mut::<ComponentToggler>(uid) {
            c.target = Some(target);
        }
        crate::antag_selection::add_components(world, target, &comp.components);
    } else {
        let Some(target) = comp.target.filter(|t| world.get_entity(*t).is_ok()) else {
            return;
        };
        let remove = comp.remove_components.as_ref().unwrap_or(&comp.components);
        crate::antag_selection::remove_components(world, target, remove);
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<ToggleClothing>();
    world.register_data_component::<ComponentToggler>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<ToggleClothing, MapInit>(|world, uid, _| {
        let Some(proto) = world
            .get::<ToggleClothing>(uid)
            .map(|c| c.action.clone())
            .filter(|a| !a.is_empty())
        else {
            return;
        };
        let action = crate::actions::ensure_action(world, uid, None, &proto);
        if let Some(action) = action {
            let on = is_activated(world, uid);
            world.set_toggled(action, on);
        }
        if let Some(mut c) = world.get_mut::<ToggleClothing>(uid) {
            c.action_entity = action;
        }
    });
    world.subscribe::<ToggleClothing, GetItemActions>(|world, uid, event| {
        let Some(comp) = world.get::<ToggleClothing>(uid).cloned() else {
            return;
        };
        if event.slot_flags.is_none() && comp.must_equip {
            return;
        }
        let mut check = ToggleClothingCheck {
            user: event.user,
            cancelled: false,
        };
        world.raise(uid, &mut check);
        if !check.cancelled
            && let Some(action) = comp.action_entity
        {
            event.actions.push(action);
        }
    });
    world.subscribe::<ToggleClothing, ActionEvent>(|world, uid, event| {
        if event.handled || event.kind != "ToggleActionEvent" {
            return;
        }
        event.handled = toggle(world, uid, Some(event.performer), true);
    });
    world.subscribe::<ToggleClothing, Unequipped>(|world, uid, event| {
        if world
            .get::<ToggleClothing>(uid)
            .is_some_and(|c| c.disable_on_unequip)
        {
            try_deactivate(world, uid, Some(event.wearer), true);
        }
    });
    world.subscribe::<ComponentToggler, ItemToggled>(on_toggled);
}

#[cfg(test)]
mod tests;
