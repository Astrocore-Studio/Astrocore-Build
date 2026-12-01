//! Стыковка из файла карты: шлюз с полем `dockedWith` (номер сущности файла) после загрузки
//! стыкуется со своей парой, сочленение берёт имя `dockJointId` из файла; при сохранении
//! номер пары пишется заново, если стыковка изменилась в игре (ADR-0010, ADR-0014).
//! Образец — `DockingSystem.OnStartup`, поля `DockedWith`, `DockJointId`
//! `DockingComponent` SS14 @ 2f4a2aad.
//!
//! Как в SS14: стыкуется только закреплённый шлюз; пара стыкуется один раз — вторым шлюзом
//! пары, когда первый уже готов (у нас — первым по порядку сущностей, второй уже состыкован).
//! Отличие: стыковка — по событию загрузки карты (`MapLoaded`), а не при запуске компонента:
//! номера файла известны только после загрузки.

use astrocore_data::DataNode;
use astrocore_map::{MapLoaded, MapPreserved, MapSave, Transform};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::{Docking, dock};

/// Номер пары из сохранённого поля `dockedWith`.
fn preserved_docked_with(world: &World, dock: Entity) -> Option<u32> {
    world
        .get::<MapPreserved>(dock)?
        .fields
        .iter()
        .filter(|(name, _)| name == "Docking")
        .find_map(|(_, fields)| fields.get("dockedWith")?.as_str()?.parse().ok())
}

/// Состыковать шлюзы, состыкованные в файле (`OnStartup`).
pub(super) fn adopt(world: &mut World, loaded: &MapLoaded) {
    let mut docks: Vec<(Entity, u32)> = loaded
        .uids
        .values()
        .copied()
        .filter(|entity| world.get::<Docking>(*entity).is_some())
        .filter_map(|entity| Some((entity, preserved_docked_with(world, entity)?)))
        .collect();
    docks.sort();
    for (uid, other_uid) in docks {
        if !world.get::<Transform>(uid).is_some_and(Transform::anchored) {
            continue;
        }
        let Some(other) = loaded.uids.get(&other_uid).copied() else {
            continue;
        };
        if world.get::<Docking>(other).is_none()
            || world
                .get::<Docking>(uid)
                .is_some_and(|docking| docking.docked_with.is_some())
        {
            continue;
        }
        dock(world, uid, other);
    }
}

/// Пары шлюзов, изменённые в игре, — в сохранённую карту номерами её сущностей.
/// Пара, совпадающая с загруженной, остаётся как в файле.
pub fn write_references(world: &mut World, save: &mut MapSave) {
    let mut docks: Vec<(Entity, Option<Entity>)> = world
        .query::<(Entity, &Docking)>()
        .iter(world)
        .filter(|(entity, _)| save.uids.contains_key(entity))
        .map(|(entity, docking)| (entity, docking.docked_with))
        .collect();
    docks.sort();
    for (uid, docked_with) in docks {
        let current = docked_with.and_then(|other| save.uids.get(&other).copied());
        if current == preserved_docked_with(world, uid) {
            continue;
        }
        crate::map_commands::set_saved_component_field(
            &mut save.document,
            save.uids[&uid],
            "Docking",
            "dockedWith",
            current.map(|other| DataNode::plain(other.to_string())),
        );
    }
}
