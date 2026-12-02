//! Цвет труб: у трубы с цветом он уходит в вид (`PipeColorVisuals.Color`), при снятии
//! компонента вид белеет; смена цвета поднимает событие. Клиент красит слой трубы цветом
//! вида, сохраняя прозрачность слоя. Образец — `AtmosPipeColorComponent`,
//! `AtmosPipeColorSystem`, `AtmosPipeColorChangedEvent`, `PipeColorVisuals`,
//! `PipeColorVisualsComponent`, `PipeColorVisualizerSystem` SS14 @ 2f4a2aad.

use astrocore_ecs::{ComponentRemove, ComponentStartup, EventWorldExt, RegistryWorldExt};
use astrocore_math::Color;
use astrocore_net::{AppearanceValue, AppearanceWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;

/// Ключ вида (`PipeColorVisuals.Color`).
pub const PIPE_COLOR_VISUALS: &str = "enum.PipeColorVisuals.Color";
/// Слой трубы (`PipeVisualLayers.Pipe`).
pub const PIPE_LAYER: &str = "enum.PipeVisualLayers.Pipe";

fn white() -> Color {
    Color::WHITE
}

/// Цвет трубы (`AtmosPipeColorComponent`).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AtmosPipeColor {
    #[serde(default = "white")]
    pub color: Color,
}

impl Default for AtmosPipeColor {
    fn default() -> Self {
        Self { color: white() }
    }
}

/// Цвет трубы сменился (`AtmosPipeColorChangedEvent`). На трубе.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AtmosPipeColorChanged {
    pub color: Color,
}

/// Труба красится цветом вида на клиенте (`PipeColorVisualsComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct PipeColorVisuals {}

fn set_visual(world: &mut World, uid: Entity, color: Color) {
    if world.get::<astrocore_net::Appearance>(uid).is_some() {
        world.set_appearance(uid, PIPE_COLOR_VISUALS, color.to_hex());
    }
}

/// Цвет трубы: без компонента — белый.
pub fn pipe_color(world: &World, uid: Entity) -> Color {
    world
        .get::<AtmosPipeColor>(uid)
        .map_or(Color::WHITE, |c| c.color)
}

/// Перекрасить трубу (`SetColor`).
pub fn set_color(world: &mut World, uid: Entity, color: Color) {
    let Some(mut comp) = world.get_mut::<AtmosPipeColor>(uid) else {
        return;
    };
    comp.color = color;
    if world.get::<astrocore_net::Appearance>(uid).is_none() {
        return;
    }
    set_visual(world, uid, color);
    world.raise(uid, &mut AtmosPipeColorChanged { color });
}

/// Цвет из вида (`TryGetData<Color>`).
pub fn visual_color(value: &AppearanceValue) -> Option<Color> {
    match value {
        AppearanceValue::Text(text) => Color::parse(text),
        _ => None,
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<AtmosPipeColor>();
    world.register_data_component::<PipeColorVisuals>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<AtmosPipeColor, ComponentStartup>(|world, uid, _| {
        let color = pipe_color(world, uid);
        set_visual(world, uid, color);
    });
    world.subscribe::<AtmosPipeColor, ComponentRemove>(|world, uid, _| {
        set_visual(world, uid, Color::WHITE);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{spawn_at, station, world_with};

    #[test]
    fn the_pipe_color_reaches_its_visuals_and_changes_raise_an_event() {
        let mut world = world_with(
            r##"
- type: entity
  id: TestColoredPipe
  components:
  - type: Appearance
  - type: AtmosPipeColor
    color: "#0335FCFF"
"##,
        );
        let grid = station(&mut world);
        let pipe = spawn_at(&mut world, "TestColoredPipe", grid, 1, 1);
        let shown = |world: &World| {
            world
                .appearance(pipe, PIPE_COLOR_VISUALS)
                .and_then(visual_color)
                .map(Color::to_bytes)
        };
        assert_eq!(shown(&world), Some([0x03, 0x35, 0xFC, 0xFF]));
        let changed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = changed.clone();
        world.subscribe::<AtmosPipeColor, AtmosPipeColorChanged>(move |_, _, _| {
            flag.store(true, std::sync::atomic::Ordering::SeqCst);
        });
        set_color(&mut world, pipe, Color::from_bytes([255, 0, 0, 255]));
        assert_eq!(shown(&world), Some([255, 0, 0, 255]));
        assert!(changed.load(std::sync::atomic::Ordering::SeqCst));
    }
}
