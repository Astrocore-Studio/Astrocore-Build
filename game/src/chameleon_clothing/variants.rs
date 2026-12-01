//! Под какие вещи можно замаскироваться: не абстрактный и не скрытый в меню появления
//! прототип с тегом `WhitelistChameleon` (и нужным тегом хамелеона) и одеждой для слота.
//! Образец — `SharedChameleonClothingSystem` (`IsValidTarget`, `GetValidTargets`,
//! `GetRandomValidPrototype`, `PrepareAllVariants`) SS14 @ 2f4a2aad.
//!
//! Как в SS14: одежда подходит, если в её слотах есть все флаги слота хамелеона; список
//! общий для сервера и клиента.
//! Отличие: список строится при каждом запросе по прототипам в порядке идентификаторов,
//! а не заранее по слотам.

use astrocore_data::DataNode;
use astrocore_prototypes::{EntityPrototype, Prototypes};
use bevy_ecs::world::World;

use super::components::WHITELIST_CHAMELEON_TAG;
use crate::inventory::{Clothing, SlotFlags};

fn has_tag(proto: &EntityPrototype, tag: &str) -> bool {
    proto
        .component("Tag")
        .and_then(|c| c.node.get("tags"))
        .and_then(DataNode::as_seq)
        .is_some_and(|tags| tags.iter().any(|t| t.as_str() == Some(tag)))
}

/// Можно ли замаскироваться под прототип (`IsValidTarget`).
pub fn is_valid_target(
    proto: &EntityPrototype,
    slot: SlotFlags,
    required_tag: Option<&str>,
) -> bool {
    if proto.is_abstract || proto.categories.iter().any(|c| c == "HideSpawnMenu") {
        return false;
    }
    if !has_tag(proto, WHITELIST_CHAMELEON_TAG) {
        return false;
    }
    if required_tag.is_some_and(|tag| !has_tag(proto, tag)) {
        return false;
    }
    let Some(clothing) = proto
        .component("Clothing")
        .and_then(|c| astrocore_data::from_node::<Clothing>(&c.node).ok())
    else {
        return false;
    };
    clothing.slots.has(slot)
}

/// Все подходящие прототипы для слота (`GetValidTargets`).
pub fn valid_targets(world: &World, slot: SlotFlags, required_tag: Option<&str>) -> Vec<String> {
    let Some(prototypes) = world.get_resource::<Prototypes>() else {
        return Vec::new();
    };
    prototypes
        .entities()
        .filter(|proto| is_valid_target(proto, slot, required_tag))
        .map(|proto| proto.id.to_string())
        .collect()
}

/// Случайный подходящий прототип (`GetRandomValidPrototype`).
pub fn random_valid_prototype(
    world: &mut World,
    slot: SlotFlags,
    required_tag: Option<&str>,
) -> Option<String> {
    let targets = valid_targets(world, slot, required_tag);
    crate::random::random(world).pick(&targets).cloned()
}
