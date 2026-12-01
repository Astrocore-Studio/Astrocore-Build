//! Компоненты невидимости. Образец — `StealthComponent`, `StealthOnMoveComponent`
//! SS14 @ 2f4a2aad.

use astrocore_ecs::RegistryWorldExt;
use bevy_ecs::component::Component;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

/// Невидимость (`StealthComponent`): видимость от -1 (не видно) до 1 (видно полностью).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Stealth {
    pub enabled: bool,
    pub enabled_on_death: bool,
    pub had_outline: bool,
    /// Ниже этой видимости осмотреть нельзя.
    pub examine_threshold: f32,
    pub last_visibility: f32,
    /// Когда видимость считалась в последний раз, секунды; `None` — на паузе.
    pub last_updated: Option<f64>,
    pub min_visibility: f32,
    pub max_visibility: f32,
    pub shimmer_frequency: f32,
    pub examined_desc: String,
}

impl Default for Stealth {
    fn default() -> Self {
        Self {
            enabled: true,
            enabled_on_death: true,
            had_outline: false,
            examine_threshold: 0.5,
            last_visibility: 1.0,
            last_updated: None,
            min_visibility: -1.0,
            max_visibility: 1.5,
            shimmer_frequency: 1.0,
            examined_desc: "stealth-visual-effect".into(),
        }
    }
}

/// Невидимость от неподвижности (`StealthOnMoveComponent`): стоя — тает, двигаясь —
/// проявляется.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StealthOnMove {
    pub passive_visibility_rate: f32,
    pub movement_visibility_rate: f32,
}

impl Default for StealthOnMove {
    fn default() -> Self {
        Self {
            passive_visibility_rate: -0.15,
            movement_visibility_rate: 0.2,
        }
    }
}

/// Поправки видимости с прошлого пересчёта (`GetVisibilityModifiersEvent`).
#[derive(Debug, Clone, Copy)]
pub struct GetVisibilityModifiers {
    pub seconds_since_update: f32,
    pub flat_modifier: f32,
}

pub(super) fn register(world: &mut World) {
    world.register_data_component::<Stealth>();
    world.register_data_component::<StealthOnMove>();
}
