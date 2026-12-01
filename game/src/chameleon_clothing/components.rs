//! Компоненты и сообщения одежды-хамелеона. Образец — `ChameleonClothingComponent`,
//! `ChameleonBoundUserInterfaceState`, `ChameleonPrototypeSelectedMessage` SS14 @ 2f4a2aad.

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use serde::{Deserialize, Serialize};

use crate::inventory::SlotFlags;

/// Окно выбора облика (`ChameleonUiKey.Key`).
pub const CHAMELEON_UI_KEY: &str = "enum.ChameleonUiKey.Key";
/// Вид окна (`ChameleonBoundUserInterface`).
pub const CHAMELEON_UI_KIND: &str = "ChameleonBoundUserInterface";
/// Тег вещей, под которые можно замаскироваться.
pub const WHITELIST_CHAMELEON_TAG: &str = "WhitelistChameleon";

/// Одежда-хамелеон (`ChameleonClothingComponent`). Время — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChameleonClothing {
    /// Слот, под вещи которого маскируется.
    #[serde(default)]
    pub slot: SlotFlags,
    /// Прототип, под который замаскирована сейчас.
    #[serde(default)]
    pub default: Option<String>,
    /// Кто носит.
    #[serde(skip)]
    pub user: Option<Entity>,
    /// Только вещи с этим тегом.
    #[serde(default)]
    pub require_tag: Option<String>,
    #[serde(default = "yes")]
    pub can_be_set_by_controller: bool,
    #[serde(default = "yes")]
    pub show_verb: bool,
    #[serde(default = "yes")]
    pub affected_by_emp: bool,
    /// Смен облика в секунду под импульсом.
    #[serde(default = "seven")]
    pub emp_change_intensity: i32,
    #[serde(default = "yes")]
    pub emp_continuous: bool,
    #[serde(default)]
    pub next_emp_change: f64,
}

fn yes() -> bool {
    true
}
fn seven() -> i32 {
    7
}

/// Состояние окна (`ChameleonBoundUserInterfaceState`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ChameleonUiState {
    pub slot: SlotFlags,
    pub selected_id: Option<String>,
    pub required_tag: Option<String>,
}

/// Выбран облик (`ChameleonPrototypeSelectedMessage`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChameleonPrototypeSelected {
    pub selected_id: String,
}
