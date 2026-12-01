//! Ручной GPS: координаты на карте «(x, y)» (целые, отброшена дробь) при осмотре и в строке
//! предмета на клиенте; вне карты — «Error». Образец — `HandheldGPSComponent`,
//! `HandheldGpsSystem` (общий и клиента), `HandheldGpsStatusControl` SS14 @ 2f4a2aad.
//!
//! Отличие: строка предмета обновляется каждый кадр, а не раз в `updateRate` секунд.

use astrocore_ecs::{EventWorldExt, RegistryWorldExt};
use astrocore_loc::LocArg;
use astrocore_map::TransformWorldExt;
use astrocore_net::NetRegistryWorldExt;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::examine::{Examined, loc};

fn update_rate() -> f32 {
    1.5
}

/// Ручной GPS (`HandheldGPSComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandheldGps {
    /// Как часто обновляется строка предмета, секунды.
    #[serde(default = "update_rate")]
    pub update_rate: f32,
}

impl Default for HandheldGps {
    fn default() -> Self {
        Self {
            update_rate: update_rate(),
        }
    }
}

/// Текст координат (`handheld-gps-coordinates-title`).
pub fn coordinates_text(world: &World, entity: Entity) -> String {
    let coordinates = world.map_coordinates(entity).map_or_else(
        || "Error".to_owned(),
        |at| {
            format!(
                "({}, {})",
                at.position.x.trunc() as i32,
                at.position.y.trunc() as i32
            )
        },
    );
    loc(
        world,
        "handheld-gps-coordinates-title",
        &[("coordinates", LocArg::from(coordinates))],
    )
}

pub fn install(world: &mut World) {
    world.register_data_component_as::<HandheldGps>("HandheldGPS");
    world.register_net_serde::<HandheldGps>();
    world.subscribe::<HandheldGps, Examined>(|world, entity, event| {
        let text = coordinates_text(world, entity);
        event.push_markup(text, 0);
    });
}
