//! Невидимость: видимость существа меняется со временем и движением, почти невидимого
//! нельзя осмотреть. Образец — `Content.Shared/Stealth`, `Content.Server/Stealth`
//! SS14 @ 2f4a2aad; подмодули повторяют их части. Вид на клиенте — `crate::stealth_view`.

pub mod components;
pub mod system;

pub use components::{GetVisibilityModifiers, Stealth, StealthOnMove};
pub use system::{get_visibility, modify_visibility, set_enabled, set_visibility};

use astrocore_net::NetRegistryWorldExt;
use bevy_ecs::world::World;

use crate::Side;

pub fn install(world: &mut World, _side: Side) {
    components::register(world);
    world.register_net_serde::<Stealth>();
    world.register_net_serde::<StealthOnMove>();
    // Как в SS14: система общая — клиент тоже считает видимость.
    system::install(world);
}

#[cfg(test)]
mod tests;
