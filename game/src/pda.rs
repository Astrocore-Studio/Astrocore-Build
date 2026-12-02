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

use astrocore_ecs::RegistryWorldExt;
use bevy_ecs::component::Component;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

/// Цвета окна КПК (`PdaBorderColorComponent` клиента): рамка и необязательные полосы-акценты.
#[derive(Component, Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PdaBorderColor {
    #[serde(default)]
    pub border_color: Option<String>,
    #[serde(default)]
    pub accent_h_color: Option<String>,
    #[serde(default)]
    pub accent_v_color: Option<String>,
}

use crate::Side;

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<PdaBorderColor>();
    ringer::register(world);
    if !side.is_server() {
        return;
    }
    ringer::install(world);
    system::install(world);
}

#[cfg(test)]
mod tests;
