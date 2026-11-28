//! Поворот к курсору на клиенте: в режиме боя каждый кадр сторона света от игрока к
//! курсору (в системе камеры) сравнивается с нынешней; сменилась — серверу уходит просьба
//! повернуть. Образец — `MouseRotatorSystem` клиента SS14 @ 2f4a2aad.

use astrocore_client::{Cursor, Eye, Game};
use astrocore_map::TransformWorldExt;
use astrocore_math::Angle;
use astrocore_net::{ClientNet, NetEntity, NetEventWorldExt};
use bevy::prelude::*;

use crate::mouse_rotator::{MouseRotator, RequestMouseRotatorRotation, shortest_distance};

fn rotate_to_mouse(cursor: Res<Cursor>, eye: Res<Eye>, mut game: ResMut<Game>) {
    let world = &mut game.0;
    let Some(player) = world.get_resource::<ClientNet>().and_then(|n| n.attached) else {
        return;
    };
    let (Some(rotator), Some(mouse)) = (world.get::<MouseRotator>(player).cloned(), cursor.world)
    else {
        return;
    };
    let Some(transform) = world.world_transform(player) else {
        return;
    };
    let delta = mouse - transform.position;
    if delta.length_squared() <= f32::EPSILON {
        return;
    }
    let angle = Angle::from_world_vec(delta);
    let current = transform.rotation;
    let rotation = if rotator.simple4_dir_mode {
        let eye_rotation = eye.rotation;
        let wanted = (angle + eye_rotation).cardinal_direction();
        if wanted == (current + eye_rotation).cardinal_direction() {
            return;
        }
        let mut rotation = wanted as u8 as f32 * std::f32::consts::FRAC_PI_4 - eye_rotation.0;
        let pi = std::f32::consts::PI;
        if rotation >= pi {
            rotation -= 2.0 * pi;
        } else if rotation < -pi {
            rotation += 2.0 * pi;
        }
        Angle(rotation)
    } else {
        // Мышь почти не сдвинулась или цель и так рядом.
        if shortest_distance(angle, current).abs() < rotator.angle_tolerance.0 {
            return;
        }
        if let Some(goal) = rotator.goal_rotation
            && shortest_distance(angle, goal).abs() < rotator.angle_tolerance.0
        {
            return;
        }
        angle
    };
    let user = world.get::<NetEntity>(player).copied();
    world.send_net_event_to_server(&RequestMouseRotatorRotation { rotation, user });
}

/// Поворот к курсору.
pub struct MouseRotatorViewPlugin;

impl Plugin for MouseRotatorViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, rotate_to_mouse);
    }
}
