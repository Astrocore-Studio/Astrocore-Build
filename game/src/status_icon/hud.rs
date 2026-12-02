//! Значки видны, пока на теле игрока или на надетой вещи (кроме карманов) есть нужный
//! компонент (`EquipmentHudSystem<T>`, `RefreshEquipmentHudEvent`, слоты `~POCKET`).
//!
//! Отличие: проверка — при каждом сборе значков, а не по событиям надевания.

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use crate::inventory::{SlotFlags, worn_items};

/// Компоненты `T`, дающие игроку значки: на нём самом и на надетых вещях.
pub fn hud_components<T: Component + Clone>(world: &World, player: Option<Entity>) -> Vec<T> {
    let Some(player) = player else {
        return Vec::new();
    };
    std::iter::once(player)
        .chain(worn_items(world, player, SlotFlags::WITHOUT_POCKET))
        .filter_map(|e| world.get::<T>(e).cloned())
        .collect()
}

/// Значки `T` включены (`IsActive`).
pub fn hud_active<T: Component + Clone>(world: &World, player: Option<Entity>) -> bool {
    !hud_components::<T>(world, player).is_empty()
}
