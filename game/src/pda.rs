//! КПК: владелец, окно (владелец, карта, станция, уровень тревоги, адрес, кнопки звонка и
//! аплинка), звонок с мелодией и кодовым замком аплинка. Компонент КПК со слотами карты
//! и ручки — в `access.rs`. Образец — `SharedPdaSystem`, `PdaSystem`, `SharedRingerSystem`,
//! `RingerSystem` SS14 @ 2f4a2aad; подмодули повторяют их.
//!
//! Нет пока: программ-картриджей, фонарика, инструмента, ИИ-ассистента.

pub mod ringer;
pub mod system;

pub use ringer::{
    Note, Ringer, RingerAccessUplink, RingerUplink, generate_ringtone, try_toggle_uplink,
};
pub use system::{PDA_UI_KEY, PdaUpdateState, set_owner, update_pda_ui};

use bevy_ecs::world::World;

use crate::Side;

pub fn install(world: &mut World, side: Side) {
    ringer::register(world);
    if !side.is_server() {
        return;
    }
    ringer::install(world);
    system::install(world);
}

#[cfg(test)]
mod tests;
