//! Настенные экраны на сервере: текст и таймеры по сети устройств. Таймер шаттла
//! показывается на экране, что стоит на шаттле (`ShuttleTime`), на карте отправления
//! (`SourceTime`) или прибытия (`DestinationTime`); текст с консоли связи — только если на
//! экране нет идущего таймера. Экран хранит текст, время и цель таймера в виде
//! (`TextScreenVisuals`), рисует их клиент (`text_screen_view.rs`). Образец — `ScreenSystem`,
//! `ScreenComponent`, `ShuttleTimerMasks`, `ScreenShuttlePayload`, `ScreenTextPayload`
//! SS14 @ 2f4a2aad.
//!
//! Подмодули:
//! - `server` — приём таймеров шаттлов и текста (`ScreenSystem`).
//!
//! Как в SS14: таймер на шаттле узнаётся и по гриду, если экран — на карте перехода.
//! Отличие: время в виде — миллисекунды игрового времени числом (как у таймера сигналов).

pub mod server;

pub use server::{Screen, ScreenShuttlePayload, ScreenTextPayload, send_shuttle_timer};

use bevy_ecs::world::World;

use crate::Side;

pub fn install(world: &mut World, side: Side) {
    server::register(world);
    if side.is_server() {
        server::install(world);
    }
}

#[cfg(test)]
mod tests;
