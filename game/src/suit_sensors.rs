//! Датчики костюмов: режим (выключен, жив ли, показатели, координаты), носитель, смена
//! режима глаголами, ЭМИ, передача состояния серверу мониторинга экипажа. Образец —
//! `Content.Shared/Medical/SuitSensors`, `Content.Server/Medical/SuitSensors` SS14
//! @ 2f4a2aad.
//!
//! - [`components`] — датчик, режимы, состояние, пакет;
//! - [`system`] — режимы, носитель, ЭМИ, глаголы, состояние;
//! - [`server`] — передача состояния по сети устройств.

pub mod components;
pub mod server;
pub mod system;

use astrocore_ecs::{GameWorldExt, RegistryWorldExt, Update};
use bevy_ecs::world::World;

pub use components::{SuitSensor, SuitSensorMode, SuitSensorStatus, SuitSensorStatusPayload};
pub use system::{sensor_state, set_all_sensors, set_sensor, try_set_sensor};

use crate::Side;

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<SuitSensor>();
    if !side.is_server() {
        return;
    }
    system::install(world);
    world.add_game_systems(Update, server::update);
}

#[cfg(test)]
pub(crate) mod tests;
