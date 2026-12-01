//! Картинка экрана стыковки: 8 м вокруг выбранного шлюза своего грида по осям грида —
//! круги дальности, контуры гридов (свой — своим цветом, чужие — цветом IFF), шлюзы
//! квадратами с площадкой стыковки перед ними (`Pink`), выбранный шлюз в центре
//! (`Magenta`), и от него — линии к свободным чужим шлюзам в 4 м: зелёная, если шлюзы
//! смотрят друг на друга, иначе красная. Образец — `ShuttleDockControl.Draw` SS14 @ 2f4a2aad.
//!
//! Отличие: линии сплошные (в SS14 — бегущий пунктир); картинка по пикселям.
//! Нет пока: кнопок у шлюзов на самой картинке и паузы между стыковками
//! (`DockChangeCooldown`) — кнопки стыковки под картинкой.

use astrocore_map::{Map, Transform, TransformWorldExt};
use astrocore_math::{Angle, Vec2};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::iff;
use super::radar::{RadarFrame, View, bytes, draw_circles, draw_grid};
use crate::docking::{self, Docking};

/// Полуразмер вида, м (`WorldRange` экрана стыковки).
pub const DOCK_VIEW_RANGE: f32 = 8.0;
/// В каком радиусе от выбранного шлюза показывать линии к чужим (`DockingHiglightRange`).
const HIGHLIGHT_RANGE: f32 = 4.0;
const DOCK_COLOR: &str = "#9400d3";
const HIGHLIGHT_COLOR: &str = "#ff00ff";
const CONNECTION_COLOR: &str = "#ffc0cb";

/// Прямоугольник в осях шлюза → четыре угла на картинке.
fn dock_box(view: &View, origin: Vec2, rotation: Angle, min: Vec2, max: Vec2) -> [Vec2; 4] {
    [
        Vec2::new(min.x, min.y),
        Vec2::new(max.x, min.y),
        Vec2::new(max.x, max.y),
        Vec2::new(min.x, max.y),
    ]
    .map(|p| view.to_view(origin + rotation.rotate(p)))
}

fn outlined(frame: &mut RadarFrame, corners: [Vec2; 4], color: &str) {
    frame.quad(corners, bytes(color, 0.2));
    let edge = bytes(color, 1.0);
    for i in 0..4 {
        frame.line(corners[i], corners[(i + 1) % 4], edge);
    }
}

/// Нарисовать экран стыковки вокруг шлюза `dock` грида `grid`.
pub fn render_dock_view(world: &mut World, grid: Entity, dock: Entity, size: u32) -> RadarFrame {
    let mut frame = RadarFrame::new(size);
    let (Some(grid_at), Some(dock_at)) = (world.world_transform(grid), world.world_transform(dock))
    else {
        return frame;
    };
    let mid = size as f32 / 2.0;
    let view = View {
        center: dock_at.position,
        rotation: grid_at.rotation,
        scale: mid / DOCK_VIEW_RANGE,
        mid,
    };
    draw_circles(&mut frame, &view, DOCK_VIEW_RANGE);
    let Some(map) = world.get::<Transform>(grid).and_then(Transform::map) else {
        return frame;
    };
    let mut grids: Vec<Entity> = world
        .get::<Map>(map)
        .map(|m| m.grids().to_vec())
        .unwrap_or_default();
    grids.sort();
    for other in &grids {
        let own = *other == grid;
        if !own
            && world
                .get::<iff::Iff>(*other)
                .is_some_and(|iff| iff.flags & iff::flags::HIDE != 0)
        {
            continue;
        }
        let color = bytes(&iff::get_iff_color(world, *other, own), 1.0);
        draw_grid(world, &mut frame, &view, *other, color, dock_at.level);
    }
    // Шлюзы рядом.
    let mut docks: Vec<(Entity, Option<Entity>)> = world
        .query::<(Entity, &Docking)>()
        .iter(world)
        .map(|(entity, docking)| (entity, docking.docked_with))
        .collect();
    docks.sort();
    let viewed_connection = dock_at.position + dock_at.rotation.rotate(Vec2::new(0.0, -0.6));
    for (other, docked_with) in docks {
        if other == dock {
            continue;
        }
        let Some(other_grid) = world.get::<Transform>(other).and_then(Transform::grid) else {
            continue;
        };
        if !grids.contains(&other_grid) {
            continue;
        }
        let Some(at) = world.world_transform(other) else {
            continue;
        };
        if at.position.distance(dock_at.position) > DOCK_VIEW_RANGE * 1.5 {
            continue;
        }
        outlined(
            &mut frame,
            dock_box(
                &view,
                at.position,
                at.rotation,
                Vec2::new(-0.2, -0.7),
                Vec2::new(0.2, -0.5),
            ),
            CONNECTION_COLOR,
        );
        let other_rotation = world
            .world_transform(other_grid)
            .map_or(Angle::ZERO, |g| g.rotation);
        outlined(
            &mut frame,
            dock_box(
                &view,
                at.position,
                other_rotation,
                Vec2::splat(-0.5),
                Vec2::splat(0.5),
            ),
            DOCK_COLOR,
        );
        // Линия к свободному чужому шлюзу рядом: зелёная, если стыкуется.
        let connection = at.position + at.rotation.rotate(Vec2::new(0.0, -0.6));
        if other_grid != grid
            && docked_with.is_none()
            && connection.distance(viewed_connection) < HIGHLIGHT_RANGE
        {
            let aligned =
                docking::in_alignment(dock_at.position, dock_at.rotation, at.position, at.rotation);
            let color = if aligned { "#00ff00" } else { "#ff0000" };
            frame.line(
                view.to_view(viewed_connection),
                view.to_view(connection),
                bytes(color, 1.0),
            );
        }
    }
    // Выбранный шлюз в центре.
    outlined(
        &mut frame,
        dock_box(
            &view,
            dock_at.position,
            dock_at.rotation,
            Vec2::new(-0.2, -0.7),
            Vec2::new(0.2, -0.5),
        ),
        CONNECTION_COLOR,
    );
    outlined(
        &mut frame,
        dock_box(
            &view,
            dock_at.position,
            dock_at.rotation,
            Vec2::splat(-0.5),
            Vec2::splat(0.5),
        ),
        HIGHLIGHT_COLOR,
    );
    frame
}
