//! Зомби: укус заражает, заражённый после смерти встаёт зомби; режим «Зомби» — первые
//! заражённые среди экипажа, вызов шаттла при 70% заражённых. Образец —
//! `Content.Shared/Zombies`, `Content.Server/Zombies`, `ZombieRuleSystem`,
//! `ServerZombieRuleSystem` SS14 @ 2f4a2aad; подмодули повторяют их части.
//!
//! Нет пока: ИИ мобов, акцента, эмоций, значков зомби над людьми.

pub mod components;
pub mod infection;
pub mod rule;
pub mod transform;

pub use components::{
    EntityZombified, IncurableZombie, InitialInfected, NonSpreaderZombie, PendingZombie, Zombie,
    ZombieAccentOverride, ZombieImmune, ZombieRule, ZombificationResistance, ZombifyOnDeath,
};
pub use transform::{unzombify, zombify_entity};

use astrocore_ecs::{EventWorldExt, RegistryWorldExt};
use bevy_ecs::world::World;

use crate::Side;

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Zombie>();
    world.register_data_component::<PendingZombie>();
    world.register_data_component::<InitialInfected>();
    world.register_data_component::<IncurableZombie>();
    world.register_data_component::<ZombieAccentOverride>();
    world.register_data_component::<ZombificationResistance>();
    world.register_data_component::<ZombieRule>();
    components::register(world);
    infection::register(world);
    astrocore_net::NetRegistryWorldExt::register_net_serde::<Zombie>(world);
    astrocore_net::NetRegistryWorldExt::register_net_serde::<InitialInfected>(world);
    if !side.is_server() {
        // Значки зомби (`GetZombieIcon`, `GetInitialInfectedIcon` клиента).
        world.subscribe::<Zombie, crate::status_icon::GetStatusIconsEvent>(
            |world, entity, event| {
                let id = world.get::<Zombie>(entity).map(|c| c.status_icon.clone());
                if let Some(icon) = id.and_then(|id| crate::status_icon::status_icon(world, &id)) {
                    event.icons.push(icon);
                }
            },
        );
        world.subscribe::<InitialInfected, crate::status_icon::GetStatusIconsEvent>(
            |world, entity, event| {
                if world.get::<Zombie>(entity).is_some() {
                    return;
                }
                let id = world
                    .get::<InitialInfected>(entity)
                    .map(|c| c.status_icon.clone());
                if let Some(icon) = id.and_then(|id| crate::status_icon::status_icon(world, &id)) {
                    event.icons.push(icon);
                }
            },
        );
        return;
    }
    infection::install(world);
    transform::install(world);
    rule::install(world);
}

#[cfg(test)]
mod tests;
