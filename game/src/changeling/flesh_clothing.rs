//! Одежда из плоти генокрада: при превращении в пустых слотах (кроме карманов), где у
//! личности есть вещь, вырастает вещь из плоти; при превращении в облик без вещи в слоте
//! вещь из плоти исчезает. Значок тревоги включает и выключает рост. Образец —
//! `ChangelingFleshClothingSystem`, `ChangelingFleshClothingAbilityComponent` SS14 @ 2f4a2aad.
//!
//! Вещь из плоти — хамелеон: она принимает облик вещи личности (или того, под что та
//! сама замаскирована), без проверки белого списка.
//!
//! Как в SS14: лишняя вещь из плоти исчезает молча, даже когда рост выключен; снимаются
//! только вещи из плоти, обычные остаются; облик меняют и уже надетые вещи из плоти.

use astrocore_ecs::{EventWorldExt, LifecycleWorldExt, MapInit, MetaData};
use astrocore_map::{SpawnWorldExt, TransformWorldExt};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{
    AfterChangelingTransform, BeforeChangelingTransform, ChangelingFleshClothing,
    ChangelingFleshClothingAbility, TOGGLE_FLESH_EVENT,
};
use crate::alerts::AlertClicked;
use crate::chameleon_clothing::{ChameleonClothing, set_selected_prototype};
use crate::inventory::{EquipOptions, Inventory, InventoryWorldExt, SlotFlags};

const SILENT_FORCE: EquipOptions = EquipOptions {
    silent: true,
    force: true,
    delay: false,
};

/// Слоты без карманов (`SlotFlags.WITHOUT_POCKET`).
fn slots(world: &World, entity: Entity) -> Vec<String> {
    let Some(inventory) = world.get::<Inventory>(entity) else {
        return Vec::new();
    };
    inventory
        .slots
        .iter()
        .filter(|s| s.slot_flags.intersects(SlotFlags::WITHOUT_POCKET))
        .map(|s| s.name.clone())
        .collect()
}

/// Вещь личности в слоте и её прототип.
fn original_item(world: &World, original: Entity, slot: &str) -> Option<(Entity, String)> {
    world.get::<Inventory>(original)?;
    let item = world.slot_entity(original, slot)?;
    let proto = world.get::<MetaData>(item)?.prototype.as_ref()?.to_string();
    Some((item, proto))
}

/// Убрать вещи из плоти, которых нет у личности (`RemoveRedundantFleshClothing`).
pub fn remove_redundant(world: &mut World, target: Entity, original: Entity) {
    for slot in slots(world, target) {
        let Some(item) = world.slot_entity(target, &slot) else {
            continue;
        };
        if world.get::<ChangelingFleshClothing>(item).is_none() {
            continue;
        }
        if original_item(world, original, &slot).is_none() {
            world.try_unequip(target, target, &slot, SILENT_FORCE);
            world.queue_delete(item);
        }
    }
}

/// Вырастить вещи из плоти в пустых слотах (`SpawnAndTransformClothing`).
pub fn spawn_clothing(
    world: &mut World,
    target: Entity,
    original: Entity,
    prototypes: &std::collections::BTreeMap<String, String>,
) {
    if world.get::<Inventory>(original).is_none() {
        return;
    }
    let Some(at) = world.coordinates(target) else {
        return;
    };
    for slot in slots(world, target) {
        let Some((original_item, mimic)) = original_item(world, original, &slot) else {
            continue;
        };
        let mut item = world.slot_entity(target, &slot);
        if item.is_none()
            && let Some(proto) = prototypes.get(&slot)
            && let Ok(spawned) = world.spawn_attached(proto, at)
        {
            world.try_equip(target, target, spawned, &slot, SILENT_FORCE);
            item = Some(spawned);
        }
        let Some(item) = item.filter(|i| world.get::<ChangelingFleshClothing>(*i).is_some()) else {
            continue;
        };
        // Сама вещь личности — хамелеон: подражать тому, подо что она замаскирована.
        let mimic = match world.get::<ChameleonClothing>(original_item) {
            Some(chameleon) => chameleon.default.clone(),
            None => Some(mimic),
        };
        set_selected_prototype(world, item, mimic.as_deref(), false, false);
    }
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<ChangelingFleshClothingAbility, MapInit>(|world, ling, _| {
        let Some(alert) = world
            .get::<ChangelingFleshClothingAbility>(ling)
            .map(|c| c.alert_id.clone())
        else {
            return;
        };
        crate::alerts::show_alert(world, ling, &alert, Some(1));
    });
    world.subscribe::<ChangelingFleshClothingAbility, AlertClicked>(|world, ling, event| {
        if event.handled || event.event != TOGGLE_FLESH_EVENT {
            return;
        }
        let Some((enabled, alert)) =
            world
                .get_mut::<ChangelingFleshClothingAbility>(ling)
                .map(|mut c| {
                    c.enabled = !c.enabled;
                    (c.enabled, c.alert_id.clone())
                })
        else {
            return;
        };
        crate::alerts::show_alert(world, ling, &alert, Some(i16::from(enabled)));
        event.handled = true;
    });
    world.subscribe::<ChangelingFleshClothingAbility, BeforeChangelingTransform>(
        |world, ling, event| remove_redundant(world, ling, event.stored_identity),
    );
    world.subscribe::<ChangelingFleshClothingAbility, AfterChangelingTransform>(
        |world, ling, event| {
            let Some(comp) = world.get::<ChangelingFleshClothingAbility>(ling).cloned() else {
                return;
            };
            if comp.enabled {
                spawn_clothing(
                    world,
                    ling,
                    event.stored_identity,
                    &comp.clothing_prototypes,
                );
            }
        },
    );
}
