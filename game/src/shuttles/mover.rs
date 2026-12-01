//! Полёт по вводу пилотов: ввод всех пилотов шаттла усредняется (смещение повёрнуто по
//! консоли); тормоз гасит скорость и вращение тягой противоположных сторон × 1,5, не
//! перескакивая ноль; смещение включает двигатели сторон направления (восемь направлений)
//! и разгоняет до предельной скорости по направлению; поворот — тягой гироскопов до 4 рад/с.
//! Шаттл без пилотов гасит струи. Образец — `MoverController.HandleShuttleMovement`,
//! `ObtainMaxVel`, `CanPilot` SS14 @ 2f4a2aad.
//!
//! Как в SS14: `CanPilot` на деле значит «нельзя пилотировать» (прыжок, кроме перезарядки, или
//! `PreventPilot`); предельная скорость по направлению делит тягу стороны на неё же
//! (1, а у стороны без двигателей — не число).
//! Отличие: сила за такт — импульс `сила × dt`; шаг физики идёт после систем такта, как
//! `UpdateBeforeSolve`.
//! Пилот консоли дрона ведёт шаттл запомненной ею консоли (`drone::piloted_console`).

use std::collections::BTreeMap;

use astrocore_ecs::{GameTime, Paused};
use astrocore_map::{MapGrid, Transform, TransformWorldExt};
use astrocore_math::{Angle, Direction, Vec2};
use astrocore_movement::InputMover;
use astrocore_physics::{Physics, PhysicsWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use super::console::{Pilot, pilot_velocity_input};
use super::ftl::{Ftl, FtlState};
use super::shuttle::{BRAKE_COEFFICIENT, MAX_ANGULAR_VELOCITY, Shuttle};
use super::thruster::{
    disable_linear_thrust_direction, disable_linear_thrusters, enable_linear_thrust_direction,
    set_angular_thrust_visual_state,
};

/// Пилотировать нельзя (`PreventPilotComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct PreventPilot {}

/// Флаги сторон (`DirectionFlag`).
pub mod flags {
    pub const SOUTH: u8 = 1;
    pub const EAST: u8 = 2;
    pub const NORTH: u8 = 4;
    pub const WEST: u8 = 8;
}

/// Шаттлы, которые пилотировали в прошлый такт (`_shuttlePilots`).
#[derive(Resource, Debug, Default)]
pub struct ShuttlePilots(pub Vec<Entity>);

/// Стороны направления (`AsFlag`).
pub fn direction_flags(direction: Direction) -> u8 {
    use flags::*;
    match direction {
        Direction::South => SOUTH,
        Direction::SouthEast => SOUTH | EAST,
        Direction::East => EAST,
        Direction::NorthEast => NORTH | EAST,
        Direction::North => NORTH,
        Direction::NorthWest => NORTH | WEST,
        Direction::West => WEST,
        Direction::SouthWest => SOUTH | WEST,
    }
}

fn index(flag: u8) -> usize {
    flag.trailing_zeros() as usize
}

/// Предельная скорость по направлению (`ObtainMaxVel`).
pub fn obtain_max_vel(vel: Vec2, shuttle: &Shuttle) -> Vec2 {
    if vel.length() == 0.0 {
        return Vec2::ZERO;
    }
    let horiz = if vel.x > 0.0 { 1 } else { 3 };
    let vert = if vel.y > 0.0 { 2 } else { 0 };
    // Как в SS14: тяга, делённая на себя, — 1 или не число у стороны без двигателей.
    #[allow(clippy::eq_op)]
    let unit = |thrust: f32| thrust / thrust;
    let horiz_comp = if vel.x != 0.0 {
        vel.dot(Vec2::new(unit(shuttle.linear_thrust[horiz]), 0.0))
            .powi(2)
    } else {
        0.0
    };
    let vert_comp = if vel.y != 0.0 {
        vel.dot(Vec2::new(0.0, unit(shuttle.linear_thrust[vert])))
            .powi(2)
    } else {
        0.0
    };
    shuttle.base_max_linear_velocity * vel * (horiz_comp + vert_comp).sqrt().recip()
}

/// Пилотировать нельзя: прыжок или запрет (`CanPilot`).
fn cannot_pilot(world: &World, shuttle: Entity) -> bool {
    world.get::<Ftl>(shuttle).is_some_and(|ftl| {
        matches!(
            ftl.state,
            FtlState::Starting | FtlState::Travelling | FtlState::Arriving
        )
    }) || world.get::<PreventPilot>(shuttle).is_some()
}

fn set_sleeping_allowed(world: &mut World, uid: Entity, allowed: bool) {
    if let Some(mut body) = world.get_mut::<Physics>(uid)
        && body.sleeping_allowed != allowed
    {
        body.sleeping_allowed = allowed;
    }
}

/// Сила за такт: импульс `сила × dt` (`ApplyForce`).
fn apply_force(world: &mut World, uid: Entity, force: Vec2, dt: f32) {
    world.apply_linear_impulse(uid, force * dt);
}

/// Момент за такт (`ApplyTorque`).
fn apply_torque(world: &mut World, uid: Entity, torque: f32, dt: f32) {
    world.apply_angular_impulse(uid, torque * dt);
}

/// Пилоты по шаттлам: ввод и поворот консоли.
fn collect_pilots(world: &mut World) -> BTreeMap<Entity, Vec<(Pilot, Angle)>> {
    let pilots: Vec<Pilot> = world
        .query_filtered::<&Pilot, bevy_ecs::query::With<InputMover>>()
        .iter(world)
        .cloned()
        .collect();
    let mut result: BTreeMap<Entity, Vec<(Pilot, Angle)>> = BTreeMap::new();
    for pilot in pilots {
        let Some(console) = pilot
            .console
            .and_then(|console| super::drone::piloted_console(world, console))
        else {
            continue;
        };
        let Some(transform) = world.get::<Transform>(console) else {
            continue;
        };
        let Some(grid) = transform.grid() else {
            continue;
        };
        let rotation = transform.local_rotation();
        if world.get::<MapGrid>(grid).is_none()
            || !world.get::<Shuttle>(grid).is_some_and(|s| s.enabled)
        {
            continue;
        }
        result.entry(grid).or_default().push((pilot, rotation));
    }
    result
}

/// Тормоз (`brakeInput > 0`).
fn brake(world: &mut World, uid: Entity, north: Angle, brake_input: f32, dt: f32) {
    let (Some(body), Some(shuttle)) = (
        world.get::<Physics>(uid).cloned(),
        world.get::<Shuttle>(uid).cloned(),
    ) else {
        return;
    };
    if body.linear_velocity.length() > 0.0 {
        const APPEARANCE_THRESHOLD: f32 = 0.1;
        let velocity = (-north).rotate(body.linear_velocity);
        let mut force = Vec2::ZERO;
        if velocity.x < 0.0 {
            disable_linear_thrust_direction(world, uid, flags::WEST);
            if velocity.x < -APPEARANCE_THRESHOLD {
                enable_linear_thrust_direction(world, uid, flags::EAST);
            }
            force.x += shuttle.linear_thrust[index(flags::EAST)];
        } else if velocity.x > 0.0 {
            disable_linear_thrust_direction(world, uid, flags::EAST);
            if velocity.x > APPEARANCE_THRESHOLD {
                enable_linear_thrust_direction(world, uid, flags::WEST);
            }
            force.x -= shuttle.linear_thrust[index(flags::WEST)];
        }
        if velocity.y < 0.0 {
            disable_linear_thrust_direction(world, uid, flags::SOUTH);
            if velocity.y < -APPEARANCE_THRESHOLD {
                enable_linear_thrust_direction(world, uid, flags::NORTH);
            }
            force.y += shuttle.linear_thrust[index(flags::NORTH)];
        } else if velocity.y > 0.0 {
            disable_linear_thrust_direction(world, uid, flags::NORTH);
            if velocity.y > APPEARANCE_THRESHOLD {
                enable_linear_thrust_direction(world, uid, flags::SOUTH);
            }
            force.y -= shuttle.linear_thrust[index(flags::SOUTH)];
        }
        let mut impulse = north.rotate(force * brake_input * BRAKE_COEFFICIENT);
        let force_mul = dt * body.inv_mass();
        let max_velocity = (-body.linear_velocity).length() / force_mul;
        if impulse.length() > max_velocity {
            impulse = impulse.normalize() * max_velocity;
        }
        apply_force(world, uid, impulse, dt);
    } else {
        disable_linear_thrusters(world, uid);
    }
    if body.angular_velocity != 0.0 {
        let sign = if body.angular_velocity > 0.0 {
            -1.0
        } else {
            1.0
        };
        let mut torque = shuttle.angular_thrust * brake_input * sign * BRAKE_COEFFICIENT;
        let torque_mul = body.inv_inertia() * dt;
        if body.angular_velocity > 0.0 {
            torque = torque.max(-body.angular_velocity / torque_mul);
        } else {
            torque = torque.min(-body.angular_velocity / torque_mul);
        }
        if torque != 0.0 {
            apply_torque(world, uid, torque, dt);
            set_angular_thrust_visual_state(world, uid, true);
        }
    } else {
        set_angular_thrust_visual_state(world, uid, false);
    }
}

/// Разгон в направлении ввода.
fn strafe(world: &mut World, uid: Entity, north: Angle, linear_input: Vec2, dt: f32) {
    let (Some(body), Some(shuttle)) = (
        world.get::<Physics>(uid).cloned(),
        world.get::<Shuttle>(uid).cloned(),
    ) else {
        return;
    };
    let dock_flag = direction_flags(Angle::from_world_vec(linear_input).direction());
    let mut total_force = Vec2::ZERO;
    for dir in [flags::SOUTH, flags::EAST, flags::NORTH, flags::WEST] {
        if dir & dock_flag == 0 {
            disable_linear_thrust_direction(world, uid, dir);
            continue;
        }
        let thrust = shuttle.linear_thrust[index(dir)];
        let force = match dir {
            flags::NORTH => Vec2::new(0.0, thrust),
            flags::SOUTH => Vec2::new(0.0, -thrust),
            flags::EAST => Vec2::new(thrust, 0.0),
            _ => Vec2::new(-thrust, 0.0),
        };
        enable_linear_thrust_direction(world, uid, dir);
        total_force += force * linear_input.length();
    }
    let force_mul = dt * body.inv_mass();
    let local_vel = (-north).rotate(body.linear_velocity);
    let max_velocity = obtain_max_vel(local_vel, &shuttle);
    let max_wish_velocity = obtain_max_vel(total_force, &shuttle);
    let proper_accel = (max_wish_velocity - local_vel) / force_mul;
    let direction = proper_accel.normalize_or_zero();
    let mut final_force = total_force.dot(direction) * direction;
    if local_vel.length() >= max_velocity.length() && total_force.dot(local_vel) > 0.0 {
        final_force = Vec2::ZERO;
    }
    if final_force.length() > proper_accel.length() {
        final_force = proper_accel;
    }
    let final_force = north.rotate(final_force);
    if final_force.length() > 0.0 {
        apply_force(world, uid, final_force, dt);
    }
}

/// Полёт по вводу пилотов (`HandleShuttleMovement`).
pub fn handle_shuttle_movement(world: &mut World) {
    let dt = world.resource::<GameTime>().frame_time();
    let pilots = collect_pilots(world);
    let previous = world
        .get_resource::<ShuttlePilots>()
        .map(|p| p.0.clone())
        .unwrap_or_default();
    for shuttle in previous {
        if pilots.contains_key(&shuttle) || cannot_pilot(world, shuttle) {
            continue;
        }
        if world.get::<Shuttle>(shuttle).is_some() {
            disable_linear_thrusters(world, shuttle);
        }
    }
    world.insert_resource(ShuttlePilots(pilots.keys().copied().collect()));
    for (uid, list) in pilots {
        if world.get::<Paused>(uid).is_some()
            || cannot_pilot(world, uid)
            || world.get::<Physics>(uid).is_none()
        {
            continue;
        }
        let north = world
            .world_transform(uid)
            .map_or(Angle(0.0), |t| t.rotation);
        let (mut linear, mut brake_input, mut angular) = (Vec2::ZERO, 0.0f32, 0.0f32);
        let (mut linear_count, mut brake_count, mut angular_count) = (0, 0, 0);
        for (pilot, console_rotation) in &list {
            let (strafe_input, rotation, brakes) = pilot_velocity_input(pilot);
            if brakes > 0.0 {
                brake_input += brakes;
                brake_count += 1;
            }
            if strafe_input.length() > 0.0 {
                linear += console_rotation.rotate(strafe_input);
                linear_count += 1;
            }
            if rotation != 0.0 {
                angular += rotation;
                angular_count += 1;
            }
        }
        linear /= linear_count.max(1) as f32;
        angular /= angular_count.max(1) as f32;
        brake_input /= brake_count.max(1) as f32;
        if brake_input > 0.0 {
            brake(world, uid, north, brake_input, dt);
        }
        if linear.length() == 0.0 {
            set_sleeping_allowed(world, uid, true);
            if brake_input == 0.0 {
                disable_linear_thrusters(world, uid);
            }
        } else {
            set_sleeping_allowed(world, uid, false);
            strafe(world, uid, north, linear, dt);
        }
        if angular.abs() < 1e-5 {
            set_sleeping_allowed(world, uid, true);
            if brake_input <= 0.0 {
                set_angular_thrust_visual_state(world, uid, false);
            }
        } else {
            set_sleeping_allowed(world, uid, false);
            let (Some(body), Some(thrust)) = (
                world.get::<Physics>(uid).cloned(),
                world.get::<Shuttle>(uid).map(|s| s.angular_thrust),
            ) else {
                continue;
            };
            let torque_mul = body.inv_inertia() * dt;
            // `Math.Clamp` без проверки границ: у грида без инерции границы не числа.
            let torque = (thrust * -angular)
                .max((-MAX_ANGULAR_VELOCITY - body.angular_velocity) / torque_mul)
                .min((MAX_ANGULAR_VELOCITY - body.angular_velocity) / torque_mul);
            if torque != 0.0 {
                apply_torque(world, uid, torque, dt);
                set_angular_thrust_visual_state(world, uid, true);
            }
        }
    }
}
