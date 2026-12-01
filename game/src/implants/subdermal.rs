//! Подкожные импланты: имплант в контейнере `implant` носителя даёт ему компоненты и
//! действие, при извлечении забирает их; постоянный имплант не извлекается; со смертью
//! носителя (удалением компонента) импланты удаляются. Образец —
//! `SharedSubdermalImplantSystem`, `SubdermalImplantComponent`, `ImplantedComponent`,
//! `ImplantedSystem` SS14 @ 2f4a2aad.
//!
//! Как в SS14: действие импланта лежит в самом импланте; события вживления и извлечения
//! поднимаются на импланте. Нет пока: сброса содержимого имплант-хранилища при
//! разрывании тела (`GibbedBeforeDeletionEvent`).

use astrocore_data::DataNode;
use astrocore_ecs::{
    ComponentInit, ComponentShutdown, EventWorldExt, LifeStage, LifecycleWorldExt, MetaData,
    RegistryWorldExt,
};
use astrocore_map::{
    ContainerGettingRemovedAttempt, ContainerIsRemovingAttempt, ContainerKind, ContainerWorldExt,
    EntGotInsertedIntoContainer, EntGotRemovedFromContainer, SpawnWorldExt, TransformWorldExt,
};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::actions::ActionsWorldExt;
use crate::whitelist::EntityWhitelist;

/// Контейнер имплантов носителя (`ImplanterComponent.ImplantSlotId`).
pub const IMPLANT_SLOT: &str = "implant";

/// Подкожный имплант (`SubdermalImplantComponent`).
#[derive(Component, Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SubdermalImplant {
    pub implant_action: Option<String>,
    #[serde(skip)]
    pub action: Option<Entity>,
    /// Компоненты носителя: записи `{type: …}`.
    pub implant_components: Vec<DataNode>,
    #[serde(skip)]
    pub implanted_entity: Option<Entity>,
    pub permanent: bool,
    pub whitelist: Option<EntityWhitelist>,
    pub blacklist: Option<EntityWhitelist>,
    /// Под каким прототипом извлекать (`DrawableProtoIdOverride`).
    pub drawable_proto_id_override: Option<String>,
}

/// Носитель имплантов (`ImplantedComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Implanted {}

/// Имплант вживлён (`ImplantImplantedEvent`). На импланте.
#[derive(Debug, Clone, Copy)]
pub struct ImplantImplanted {
    pub implant: Entity,
    pub implanted: Entity,
}

/// Имплант извлечён (`ImplantRemovedEvent`). На импланте.
#[derive(Debug, Clone, Copy)]
pub struct ImplantRemoved {
    pub implant: Entity,
    pub implanted: Entity,
}

/// Импланты носителя.
pub fn implants_of(world: &World, target: Entity) -> Vec<Entity> {
    world
        .container(target, IMPLANT_SLOT)
        .map(|c| c.entities().to_vec())
        .unwrap_or_default()
}

/// Можно ли вынуть сущность из её контейнера (`CanRemove`).
pub fn can_remove(world: &mut World, entity: Entity) -> bool {
    let Some(marker) = world.containing_container(entity).cloned() else {
        return false;
    };
    let mut removing = ContainerIsRemovingAttempt {
        owner: marker.owner,
        container: marker.id.clone(),
        entity,
        cancelled: false,
    };
    world.raise(marker.owner, &mut removing);
    let mut getting = ContainerGettingRemovedAttempt {
        owner: marker.owner,
        container: marker.id,
        entity,
        cancelled: false,
    };
    world.raise(entity, &mut getting);
    !removing.cancelled && !getting.cancelled
}

/// Носитель с контейнером имплантов (`EnsureComp<ImplantedComponent>`).
pub fn ensure_implanted(world: &mut World, target: Entity) {
    world.ensure_comp::<Implanted>(target);
    world.ensure_container(target, IMPLANT_SLOT, ContainerKind::List);
}

/// Вживить без проверок (`ForceImplant`).
pub fn force_implant(world: &mut World, target: Entity, implant: Entity) {
    if world.get::<SubdermalImplant>(implant).is_none() {
        return;
    }
    ensure_implanted(world, target);
    if let Some(mut comp) = world.get_mut::<SubdermalImplant>(implant) {
        comp.implanted_entity = Some(target);
    }
    if let Err(error) = world.insert_into_container(implant, target, IMPLANT_SLOT) {
        eprintln!("имплант не вживлён: {error:?}");
    }
}

/// Создать и вживить имплант (`AddImplant`).
pub fn add_implant(world: &mut World, target: Entity, prototype: &str) -> Option<Entity> {
    let at = world.coordinates(target)?;
    let implant = world.spawn_attached(prototype, at).ok()?;
    if world.get::<SubdermalImplant>(implant).is_none() {
        eprintln!("{prototype} — не имплант");
        world.delete_entity(implant);
        return None;
    }
    force_implant(world, target, implant);
    Some(implant)
}

/// Вживить несколько (`AddImplants`).
pub fn add_implants(world: &mut World, target: Entity, prototypes: &[String]) {
    for prototype in prototypes {
        add_implant(world, target, prototype);
    }
}

/// Извлечь и удалить (`ForceRemove`).
pub fn force_remove(world: &mut World, target: Entity, implant: Entity) {
    if world.get::<Implanted>(target).is_none() {
        return;
    }
    let _ = world.remove_from_container(implant, None);
    world.queue_delete(implant);
}

/// Удалить все импланты (`WipeImplants`).
pub fn wipe_implants(world: &mut World, target: Entity) {
    if world.get::<Implanted>(target).is_none() {
        return;
    }
    for implant in implants_of(world, target) {
        world.delete_entity(implant);
    }
}

fn is_terminating(world: &World, entity: Entity) -> bool {
    world
        .get::<MetaData>(entity)
        .is_none_or(|m| m.stage >= LifeStage::Terminating)
}

/// Вживлён (`OnInsert`): компоненты и действие носителю.
fn on_insert(world: &mut World, implant: Entity, owner: Entity) {
    let Some(comp) = world.get::<SubdermalImplant>(implant).cloned() else {
        return;
    };
    if let Some(mut c) = world.get_mut::<SubdermalImplant>(implant) {
        c.implanted_entity = Some(owner);
    }
    for node in &comp.implant_components {
        crate::job_specials::add_component_from_node(world, owner, node, true);
    }
    if let Some(prototype) = &comp.implant_action {
        let existing = comp.action;
        let action = crate::actions::ensure_action(world, implant, existing, prototype);
        if let Some(action) = action {
            world.add_action_direct(owner, action);
            if let Some(mut c) = world.get_mut::<SubdermalImplant>(implant) {
                c.action = Some(action);
            }
        }
    }
    world.raise(
        implant,
        &mut ImplantImplanted {
            implant,
            implanted: owner,
        },
    );
}

/// Извлечён (`OnRemove`): забрать компоненты и действие.
fn on_remove(world: &mut World, implant: Entity) {
    let Some(comp) = world.get::<SubdermalImplant>(implant).cloned() else {
        return;
    };
    let Some(owner) = comp.implanted_entity else {
        return;
    };
    if is_terminating(world, owner) {
        return;
    }
    let ids: Vec<_> = world
        .get_resource::<astrocore_ecs::ComponentRegistry>()
        .map(|registry| {
            comp.implant_components
                .iter()
                .filter_map(|node| node.get("type").and_then(DataNode::as_str))
                .filter_map(|name| registry.get(name).map(|info| info.id))
                .collect()
        })
        .unwrap_or_default();
    for id in ids {
        world.remove_comp_id(owner, id);
    }
    if let Some(action) = comp.action {
        world.remove_action(owner, action);
    }
    if let Some(mut c) = world.get_mut::<SubdermalImplant>(implant) {
        c.action = None;
    }
    world.raise(
        implant,
        &mut ImplantRemoved {
            implant,
            implanted: owner,
        },
    );
    if let Some(mut c) = world.get_mut::<SubdermalImplant>(implant) {
        c.implanted_entity = None;
    }
}

pub(super) fn register(world: &mut World) {
    world.register_data_component::<SubdermalImplant>();
    world.register_data_component::<Implanted>();
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<SubdermalImplant, EntGotInsertedIntoContainer>(|world, implant, event| {
        if &*event.container == IMPLANT_SLOT {
            on_insert(world, implant, event.owner);
        }
    });
    world.subscribe::<SubdermalImplant, EntGotRemovedFromContainer>(|world, implant, event| {
        if &*event.container == IMPLANT_SLOT {
            on_remove(world, implant);
        }
    });
    // Постоянный вживлённый имплант не вынуть (`OnRemoveAttempt`).
    world.subscribe::<SubdermalImplant, ContainerGettingRemovedAttempt>(|world, implant, event| {
        if world
            .get::<SubdermalImplant>(implant)
            .is_some_and(|c| c.permanent && c.implanted_entity.is_some())
        {
            event.cancelled = true;
        }
    });
    world.subscribe::<Implanted, ComponentInit>(|world, target, _| {
        world.ensure_container(target, IMPLANT_SLOT, ContainerKind::List);
    });
    // Носитель удаляется — импланты тоже (`OnShutdown`: `CleanContainer`).
    world.subscribe::<Implanted, ComponentShutdown>(|world, target, _| {
        for implant in implants_of(world, target) {
            world.queue_delete(implant);
        }
    });
}
