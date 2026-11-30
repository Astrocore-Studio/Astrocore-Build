//! Чертежи: чертёж (`Blueprint`) вставляют щелчком в машину-приёмник
//! (`BlueprintReceiver`, обычно фабрикатор) — подходящий по белому списку, если он даёт
//! хоть один новый рецепт; машина сообщает о вставке, чертёж уходит в её контейнер, а его
//! рецепты становятся доступны машине (событие изменения базы — для окна, объявлений и
//! белого списка материалов). Образец — `BlueprintSystem`, `BlueprintComponent`,
//! `BlueprintReceiverComponent` SS14 @ 2f4a2aad.

use std::collections::BTreeSet;

use astrocore_ecs::{ComponentStartup, EventWorldExt, RegistryWorldExt};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::{ContainerKind, ContainerWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::examine::loc;
use crate::interaction::AfterInteractUsing;
use crate::lathe::LatheGetRecipes;
use crate::popups::{PopupType, PopupWorldExt};
use crate::research::TechnologyDatabaseModified;
use crate::whitelist::EntityWhitelist;

fn blueprint_container() -> String {
    "blueprint".into()
}

/// Чертёж (`BlueprintComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Blueprint {
    pub provided_recipes: BTreeSet<String>,
}

/// Приёмник чертежей (`BlueprintReceiverComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlueprintReceiver {
    #[serde(default = "blueprint_container")]
    pub container_id: String,
    pub whitelist: EntityWhitelist,
}

/// Рецепты вставленных чертежей (`GetBlueprintRecipes`).
pub fn blueprint_recipes(world: &World, receiver: Entity) -> BTreeSet<String> {
    let Some(component) = world.get::<BlueprintReceiver>(receiver) else {
        return BTreeSet::new();
    };
    world
        .container(receiver, &component.container_id)
        .map(|c| c.entities().to_vec())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|e| world.get::<Blueprint>(e))
        .flat_map(|b| b.provided_recipes.iter().cloned())
        .collect()
}

/// Можно ли вставить (`CanInsertBlueprint`): белый список, есть рецепты, хоть один новый.
pub fn can_insert_blueprint(
    world: &mut World,
    receiver: Entity,
    blueprint: Entity,
    user: Option<Entity>,
) -> bool {
    let Some(component) = world.get::<BlueprintReceiver>(receiver).cloned() else {
        return false;
    };
    let Some(provided) = world
        .get::<Blueprint>(blueprint)
        .map(|b| b.provided_recipes.clone())
    else {
        return false;
    };
    if !component.whitelist.is_valid(world, blueprint) {
        return false;
    }
    if provided.is_empty() {
        eprintln!("чертёж без рецептов: {blueprint:?}");
        return false;
    }
    // Нет новых рецептов — не вставлять.
    let current = blueprint_recipes(world, receiver);
    if !current.is_empty() && current.is_superset(&provided) {
        let text = loc(world, "blueprint-receiver-popup-recipe-exists", &[]);
        match user {
            Some(user) => world.popup_entity_for(&text, receiver, user, PopupType::Small),
            None => world.popup_entity(&text, receiver, PopupType::Small),
        }
        return false;
    }
    world
        .can_insert(blueprint, receiver, &component.container_id)
        .is_ok()
}

/// Вставить чертёж (`TryInsertBlueprint`).
pub fn try_insert_blueprint(
    world: &mut World,
    receiver: Entity,
    blueprint: Entity,
    user: Option<Entity>,
) -> bool {
    if !can_insert_blueprint(world, receiver, blueprint, user) {
        return false;
    }
    if let Some(user) = user {
        let text = loc(
            world,
            "blueprint-receiver-popup-insert",
            &[
                ("user", LocArg::from(world.entity_arg(user))),
                ("blueprint", LocArg::from(world.entity_arg(blueprint))),
                ("receiver", LocArg::from(world.entity_arg(receiver))),
            ],
        );
        world.popup_entity(&text, receiver, PopupType::Small);
    }
    let Some(id) = world
        .get::<BlueprintReceiver>(receiver)
        .map(|r| r.container_id.clone())
    else {
        return false;
    };
    if world
        .insert_into_container(blueprint, receiver, &id)
        .is_err()
    {
        return false;
    }
    let provided: Vec<String> = world
        .get::<Blueprint>(blueprint)
        .map(|b| b.provided_recipes.iter().cloned().collect())
        .unwrap_or_default();
    world.raise(
        receiver,
        &mut TechnologyDatabaseModified {
            newly_unlocked_recipes: Some(provided),
        },
    );
    true
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Blueprint>();
    world.register_data_component::<BlueprintReceiver>();
    world.subscribe::<BlueprintReceiver, ComponentStartup>(|world, receiver, _| {
        if let Some(id) = world
            .get::<BlueprintReceiver>(receiver)
            .map(|r| r.container_id.clone())
        {
            world.ensure_container(receiver, &id, ContainerKind::List);
        }
    });
    world.subscribe::<BlueprintReceiver, LatheGetRecipes>(|world, receiver, event| {
        event.recipes.extend(blueprint_recipes(world, receiver));
    });
    if !side.is_server() {
        return;
    }
    world.subscribe::<BlueprintReceiver, AfterInteractUsing>(|world, receiver, event| {
        if event.handled || !event.can_reach || world.get::<Blueprint>(event.used).is_none() {
            return;
        }
        event.handled = try_insert_blueprint(world, receiver, event.used, Some(event.user));
    });
}

#[cfg(test)]
mod tests;
