//! Одежда-хамелеон: вещь маскируется под любую одежду своего слота из белого списка —
//! имя, описание, вид в мире, в руках и на теле; облик выбирается в окне по глаголу или
//! задаётся кодом (одежда из плоти генокрада); импульс электромагнита перебирает облики.
//! Образец — `SharedChameleonClothingSystem`, `ChameleonClothingSystem` сервера и
//! клиента, `ChameleonClothingComponent` SS14 @ 2f4a2aad; окно и вид в мире —
//! `crate::chameleon_ui`.
//!
//! Подмодули:
//! - `components` — компонент, состояние и сообщение окна;
//! - `variants` — под какие прототипы можно замаскироваться;
//! - `system` — смена облика, глагол, электромагнит.
//!
//! Нет пока: импланта-контроллера хамелеона (`ChameleonControllerImplant`, наряды
//! `ChameleonOutfitPrototype`) и проектора хамелеона (`ChameleonProjector`).

pub mod components;
pub mod system;
pub mod variants;

pub use components::{
    CHAMELEON_UI_KEY, CHAMELEON_UI_KIND, ChameleonClothing, ChameleonPrototypeSelected,
    ChameleonUiState,
};
pub use system::set_selected_prototype;

use astrocore_ecs::{GameWorldExt, RegistryWorldExt, Update};
use astrocore_net::NetRegistryWorldExt;
use bevy_ecs::world::World;

use crate::Side;

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<ChameleonClothing>();
    world.register_net_serde::<ChameleonClothing>();
    astrocore_ui::UiWorldExt::register_ui_message::<ChameleonPrototypeSelected>(world);
    if !side.is_server() {
        return;
    }
    system::install(world);
    world.add_game_systems(Update, system::update);
}

#[cfg(test)]
mod tests;
