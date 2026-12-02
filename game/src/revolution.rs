//! Революция: главы революции обращают экипаж вспышкой; революция побеждает, когда
//! командование выбыло, проигрывает со смертью всех глав. Образец —
//! `Content.Shared/Revolutionary`, `ServerRevolutionaryRuleSystem`,
//! `RevolutionaryRuleSystem` SS14 @ 2f4a2aad; подмодули повторяют их части. Щит разума —
//! в `mindshield.rs`.
//!
//! Нет пока: значков революции над людьми (показ только своим).

pub mod components;
pub mod conversion;
pub mod rule;

pub use components::{
    AlwaysRevolutionaryConvertible, AttemptConvertRevolutionary, CommandStaff, HeadRevolutionary,
    Revolutionary, RevolutionaryConverter, RevolutionaryImmune, RevolutionaryRule,
};
pub use rule::{ClientDeconverted, check_command_lose, check_revs_lose};

use astrocore_ecs::{EventWorldExt, RegistryWorldExt};
use bevy_ecs::world::World;

use crate::Side;

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Revolutionary>();
    world.register_data_component::<HeadRevolutionary>();
    world.register_data_component::<RevolutionaryImmune>();
    world.register_data_component::<AlwaysRevolutionaryConvertible>();
    world.register_data_component::<RevolutionaryConverter>();
    world.register_data_component::<RevolutionaryRule>();
    astrocore_net::NetRegistryWorldExt::register_net_serde::<Revolutionary>(world);
    astrocore_net::NetRegistryWorldExt::register_net_serde::<HeadRevolutionary>(world);
    rule::install_net(world, side.is_server());
    if !side.is_server() {
        // Значки революции (`GetRevIcon`, `GetHeadRevIcon`); кому видны — решает `showTo`.
        world.subscribe::<Revolutionary, crate::status_icon::GetStatusIconsEvent>(
            |world, entity, event| {
                if world.get::<HeadRevolutionary>(entity).is_some() {
                    return;
                }
                let id = world
                    .get::<Revolutionary>(entity)
                    .map(|c| c.status_icon.clone());
                if let Some(icon) = id.and_then(|id| crate::status_icon::status_icon(world, &id)) {
                    event.icons.push(icon);
                }
            },
        );
        world.subscribe::<HeadRevolutionary, crate::status_icon::GetStatusIconsEvent>(
            |world, entity, event| {
                let id = world
                    .get::<HeadRevolutionary>(entity)
                    .map(|c| c.status_icon.clone());
                if let Some(icon) = id.and_then(|id| crate::status_icon::status_icon(world, &id)) {
                    event.icons.push(icon);
                }
            },
        );
        return;
    }
    conversion::install(world);
    rule::install(world);
}

#[cfg(test)]
mod tests;
