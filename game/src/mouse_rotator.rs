//! Поворот к курсору: в режиме боя игрок смотрит туда, куда указывает мышь (по четырём
//! сторонам света в системе камеры), и не поворачивается по ходу движения. Клиент просит
//! сервер повернуть, сервер поворачивает до цели с допуском. Образец —
//! `SharedMouseRotatorSystem`, `MouseRotatorSystem` клиента, `MouseRotatorComponent`,
//! `RotateToFaceSystem.TryRotateTo`/`TryFaceAngle`, `SharedCombatModeSystem.
//! SetMouseRotatorComponents` SS14 @ 2f4a2aad.
//!
//! Нет пока поворота того, к чему пристёгнут (`BuckleComponent`).

use astrocore_ecs::{EventWorldExt, GameTime, GameWorldExt, RegistryWorldExt, Update};
use astrocore_map::TransformWorldExt;
use astrocore_math::Angle;
use astrocore_net::{NetEntities, NetEntity, NetEvent, NetEventWorldExt, NetRegistryWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;

fn twenty_degrees() -> Angle {
    Angle::degrees(20.0)
}

fn max_speed() -> f64 {
    f64::from(f32::MAX)
}

fn yes() -> bool {
    true
}

/// Поворачивается к курсору (`MouseRotatorComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MouseRotator {
    #[serde(default = "twenty_degrees")]
    pub angle_tolerance: Angle,
    #[serde(default)]
    pub goal_rotation: Option<Angle>,
    /// Градусов в секунду.
    #[serde(default = "max_speed")]
    pub rotation_speed: f64,
    #[serde(default = "yes")]
    pub simple4_dir_mode: bool,
}

impl Default for MouseRotator {
    fn default() -> Self {
        Self {
            angle_tolerance: twenty_degrees(),
            goal_rotation: None,
            rotation_speed: max_speed(),
            simple4_dir_mode: true,
        }
    }
}

/// Клиент просит повернуть (`RequestMouseRotatorRotationEvent`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RequestMouseRotatorRotation {
    pub rotation: Angle,
    pub user: Option<NetEntity>,
}

/// Можно ли сменить направление (`ChangeDirectionAttemptEvent`). На сущности.
#[derive(Debug, Clone, Copy, Default)]
pub struct ChangeDirectionAttempt {
    pub cancelled: bool,
}

/// Можно ли поворачиваться (`CanChangeDirection`).
pub fn can_change_direction(world: &mut World, uid: Entity) -> bool {
    let mut attempt = ChangeDirectionAttempt::default();
    world.raise(uid, &mut attempt);
    !attempt.cancelled
}

/// Кратчайшая разница углов в (-π, π] (`Angle.ShortestDistance`).
pub fn shortest_distance(a: Angle, b: Angle) -> f32 {
    let tau = std::f32::consts::TAU;
    let mut diff = (b.0 - a.0).rem_euclid(tau);
    if diff > std::f32::consts::PI {
        diff -= tau;
    }
    diff
}

/// Повернуть мировым углом (`TryFaceAngle`).
pub fn try_face_angle(world: &mut World, uid: Entity, angle: Angle) -> bool {
    if !can_change_direction(world, uid) {
        return false;
    }
    let parent_rotation = world
        .parent(uid)
        .and_then(|p| world.world_transform(p))
        .map_or(0.0, |t| t.rotation.0);
    world
        .set_local_rotation(uid, Angle(angle.0 - parent_rotation))
        .is_ok()
}

/// Повернуть к цели с ограничением скорости (`TryRotateTo`); `true` — дошёл.
pub fn try_rotate_to(
    world: &mut World,
    uid: Entity,
    goal: Angle,
    frame_time: f32,
    tolerance: Angle,
    speed_radians: f64,
) -> bool {
    if speed_radians < f64::from(f32::MAX) {
        let current = world
            .world_transform(uid)
            .map_or(Angle(0.0), |t| t.rotation);
        let diff = shortest_distance(current, goal);
        let max_rotate = (speed_radians * f64::from(frame_time)) as f32;
        if diff.abs() > max_rotate {
            let step = Angle(current.0 + diff.signum() * max_rotate);
            try_face_angle(world, uid, step);
            return (goal.0 - step.0).abs() <= tolerance.0;
        }
    }
    try_face_angle(world, uid, goal);
    true
}

/// Включить или выключить поворот к курсору (`SetMouseRotatorComponents`).
pub fn set_mouse_rotator(world: &mut World, uid: Entity, value: bool) {
    if value {
        if world.get::<MouseRotator>(uid).is_none() {
            world.entity_mut(uid).insert(MouseRotator::default());
        }
        if world
            .get::<astrocore_movement::NoRotateOnMove>(uid)
            .is_none()
        {
            world
                .entity_mut(uid)
                .insert(astrocore_movement::NoRotateOnMove);
        }
    } else {
        world.entity_mut(uid).remove::<MouseRotator>();
        world
            .entity_mut(uid)
            .remove::<astrocore_movement::NoRotateOnMove>();
    }
}

/// Каждый такт: поворот к цели (`Update`).
pub fn update(world: &mut World) {
    let dt = world.resource::<GameTime>().tick_period().as_secs_f32();
    let rotating: Vec<(Entity, MouseRotator)> = world
        .query::<(Entity, &MouseRotator)>()
        .iter(world)
        .filter(|(_, r)| r.goal_rotation.is_some())
        .map(|(e, r)| (e, r.clone()))
        .collect();
    for (uid, rotator) in rotating {
        let Some(goal) = rotator.goal_rotation else {
            continue;
        };
        let speed = rotator.rotation_speed.to_radians();
        if try_rotate_to(world, uid, goal, dt, rotator.angle_tolerance, speed)
            && let Some(mut component) = world.get_mut::<MouseRotator>(uid)
        {
            component.goal_rotation = None;
        }
    }
}

fn on_request(world: &mut World, event: &mut NetEvent<RequestMouseRotatorRotation>) {
    let Some(user) = crate::hands::player(world, event.session) else {
        return;
    };
    let requested = event
        .event
        .user
        .and_then(|n| world.get_resource::<NetEntities>()?.entity(n));
    if requested != Some(user) {
        return;
    }
    let rotation = event.event.rotation;
    if let Some(mut rotator) = world.get_mut::<MouseRotator>(user) {
        rotator.goal_rotation = Some(rotation);
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<MouseRotator>();
    world.register_net_serde::<MouseRotator>();
    world.register_net_event::<RequestMouseRotatorRotation>();
    if !side.is_server() {
        return;
    }
    // Оглушённый не поворачивается.
    world.subscribe::<crate::stun::Stunned, ChangeDirectionAttempt>(|_, _, e| {
        e.cancelled = true;
    });
    world.subscribe_net_event::<RequestMouseRotatorRotation>(on_request);
    world.add_game_systems(Update, update);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortest_distance_wraps() {
        let d = shortest_distance(Angle::degrees(350.0), Angle::degrees(10.0));
        assert!((d.to_degrees() - 20.0).abs() < 1e-3);
        let d = shortest_distance(Angle::degrees(10.0), Angle::degrees(350.0));
        assert!((d.to_degrees() + 20.0).abs() < 1e-3);
    }
}
