//! Станционные события: правила раунда, которые планировщик добавляет случайно по весам
//! в ходе смены (появления антагонистов в космосе и др.). Образец —
//! `Content.Server/StationEvents` SS14 @ 2f4a2aad; подмодули повторяют его части.
//!
//! Нет пока: самих событий, кроме появления в космосе (метеоры, утечки газа, аномалии,
//! вентиляции, сбои питания и др.), команд `stationevent`.

pub mod components;
pub mod event;
pub mod manager;
pub mod scheduler;
pub mod space_spawn;

pub use components::{
    BasicStationEventScheduler, RampingStationEventScheduler, SpaceSpawnRule, StationEvent,
    StationEventEligible,
};
pub use manager::{EVENTS_ENABLED, EventTable, events_enabled, run_random_event};

use astrocore_console::ConfigWorldExt;
use bevy_ecs::world::World;

use crate::Side;

pub fn install(world: &mut World, side: Side) {
    components::register(world);
    world.register_cvar(&EVENTS_ENABLED);
    if !side.is_server() {
        return;
    }
    scheduler::install(world);
    space_spawn::install(world);
    // Объявление — после работы правил при добавлении (`base.Added` в конце их `Added`):
    // закончившее себя правило не объявляется.
    event::install(world);
}

#[cfg(test)]
mod tests;
