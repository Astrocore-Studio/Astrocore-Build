//! Компоненты дракона. Образец — `DragonComponent`, `DragonRiftComponent`,
//! `SharedDragonRiftComponent`, `DragonRiftState`, `DragonEvents`,
//! `CarpRiftsConditionComponent`, `DragonRuleComponent` SS14 @ 2f4a2aad.

use astrocore_audio::SoundSpecifier;
use astrocore_data::DataNode;
use astrocore_ecs::RegistryWorldExt;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::solution::Solution;

/// Дракон призывает разлом (`DragonSpawnRiftActionEvent`).
pub const SPAWN_RIFT_EVENT: &str = "DragonSpawnRiftActionEvent";
/// Вид разлома на клиенте: состояние текстом (`DragonRiftComponentState`).
pub const RIFT_STATE_VISUALS: &str = "DragonRiftState";

fn roar() -> Option<SoundSpecifier> {
    Some(SoundSpecifier::path("/Audio/Animals/space_dragon_roar.ogg"))
}

fn loud_roar() -> Option<SoundSpecifier> {
    let mut sound = roar()?;
    if let SoundSpecifier::Path { params, .. } = &mut sound {
        params.volume += 3.0;
    }
    Some(sound)
}

/// Космический дракон (`DragonComponent`). Времена — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Dragon {
    #[serde(skip)]
    pub rifts: Vec<Entity>,
    pub weakened_duration: f32,
    pub weakened_accumulator: f32,
    pub rift_accumulator: f32,
    pub rift_max_accumulator: f32,
    pub spawn_rift_action: String,
    #[serde(skip)]
    pub spawn_rift_action_entity: Option<Entity>,
    pub rift_prototype: String,
    pub sound_death: Option<SoundSpecifier>,
    pub sound_roar: Option<SoundSpecifier>,
    pub faction: String,
    pub smoke_prototype: String,
    pub smoke_solution: Solution,
}

impl Default for Dragon {
    fn default() -> Self {
        Self {
            rifts: Vec::new(),
            weakened_duration: 120.0,
            weakened_accumulator: 0.0,
            rift_accumulator: 0.0,
            rift_max_accumulator: 300.0,
            spawn_rift_action: "ActionSpawnRift".into(),
            spawn_rift_action_entity: None,
            rift_prototype: "CarpRift".into(),
            sound_death: roar(),
            sound_roar: loud_roar(),
            faction: "Dragon".into(),
            smoke_prototype: "BloodSmoke".into(),
            smoke_solution: Solution::of("Blood", crate::fixed_point::FixedPoint2::new(1)),
        }
    }
}

impl Dragon {
    /// Ослаблен после потери разлома (`Weakened`).
    pub fn weakened(&self) -> bool {
        self.weakened_accumulator > 0.0
    }
}

/// Состояние разлома (`DragonRiftState`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum DragonRiftState {
    #[default]
    Charging,
    AlmostFinished,
    Finished,
}

impl DragonRiftState {
    pub fn name(self) -> &'static str {
        match self {
            Self::Charging => "Charging",
            Self::AlmostFinished => "AlmostFinished",
            Self::Finished => "Finished",
        }
    }
}

fn thirty() -> f32 {
    30.0
}
fn three_hundred() -> f32 {
    300.0
}

/// Разлом карпов (`DragonRiftComponent`). Времена — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DragonRift {
    #[serde(skip)]
    pub dragon: Option<Entity>,
    #[serde(default)]
    pub accumulator: f32,
    /// Как в SS14: поле в записи с опечаткой (`maxAccumualator`).
    #[serde(default = "three_hundred", rename = "maxAccumualator")]
    pub max_accumulator: f32,
    #[serde(default = "thirty")]
    pub spawn_accumulator: f32,
    #[serde(default = "thirty")]
    pub spawn_cooldown: f32,
    /// Кого выпускает (`EntityTableSelector`).
    pub spawn: DataNode,
    #[serde(default)]
    pub state: DragonRiftState,
}

/// Цель «зарядить разломы» (`CarpRiftsConditionComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CarpRiftsCondition {
    pub rifts_charged: i32,
}

crate::marker_components! {
    /// Правило дракона (`DragonRuleComponent`).
    DragonRule,
}

pub(super) fn register(world: &mut World) {
    world.register_data_component::<Dragon>();
    world.register_data_component::<DragonRift>();
    world.register_data_component::<CarpRiftsCondition>();
    register_markers(world);
}
