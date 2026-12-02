//! Поворот камеры клавишами: цифровой блок 7 — на 90° влево, 9 — вправо, 8 — вернуть
//! (функции `CameraRotateLeft`, `CameraRotateRight`, `CameraReset`; по отпусканию клавиши).
//! Поворот запрещает настройка `shuttle.camera_rotation_locked` и команда `lockeyes`
//! (право `FUN`). Образец — `SharedMoverController.Input` (`CameraRotateInputCmdHandler`,
//! `CameraResetInputCmdHandler`, `RotateCamera`, `ResetCamera`, `CameraRotationLocked`),
//! `LockEyesCommand`, `CCVars.CameraRotationLocked` SS14 @ 2f4a2aad; сам поворот — в движке
//! (`astrocore_movement::relative`).
//!
//! Как в SS14: `lockeyes` меняет блокировку только на сервере, мимо настройки; влево —
//! угол востока (`Direction.East.ToAngle()`, 90°), вправо — запада (270°).

use astrocore_console::{
    CVarChanged, CVarDef, CVarFlags, ConfigWorldExt, ConsoleCommand, ConsoleShell, ConsoleWorldExt,
};
use astrocore_ecs::EventWorldExt;
use astrocore_input::{BoundKeyState, InputArgs, InputWorldExt, functions};
use astrocore_loc::LocArg;
use astrocore_math::Angle;
use astrocore_movement::relative::{reset_camera, rotate_camera};
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;

use crate::Side;
use crate::examine::loc;

/// Запрет поворота камеры (`shuttle.camera_rotation_locked`).
pub const CAMERA_ROTATION_LOCKED: CVarDef<bool> = CVarDef::new(
    "shuttle.camera_rotation_locked",
    false,
    CVarFlags::REPLICATED,
    "Запрещает поворачивать камеру клавишами.",
);

/// Поворот камеры запрещён (`SharedMoverController.CameraRotationLocked`).
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CameraRotationLocked(pub bool);

fn locked(world: &World) -> bool {
    world
        .get_resource::<CameraRotationLocked>()
        .is_some_and(|l| l.0)
}

/// Обработчик клавиши поворота (`CameraRotateInputCmdHandler`).
fn on_rotate(world: &mut World, args: &InputArgs, angle: Angle) -> bool {
    let Some(player) = args.player else {
        return false;
    };
    if args.state != BoundKeyState::Up || locked(world) {
        return false;
    }
    rotate_camera(world, player, angle);
    false
}

/// Обработчик клавиши сброса (`CameraResetInputCmdHandler`).
fn on_reset(world: &mut World, args: &InputArgs) -> bool {
    let Some(player) = args.player else {
        return false;
    };
    if args.state != BoundKeyState::Up || locked(world) {
        return false;
    }
    reset_camera(world, player);
    false
}

/// Команда `lockeyes <true|false>`.
pub fn lock_eyes_command(world: &mut World, shell: &mut ConsoleShell, args: &[String]) {
    if args.len() != 1 {
        shell.write_error(loc(world, "shell-need-exactly-one-argument", &[]));
        return;
    }
    let value = match args[0].trim().to_ascii_lowercase().as_str() {
        "true" => true,
        "false" => false,
        _ => {
            let text = loc(
                world,
                "parse-bool-fail",
                &[("args", LocArg::from(args[0].clone()))],
            );
            shell.write_error(text);
            return;
        }
    };
    world.insert_resource(CameraRotationLocked(value));
}

pub fn install(world: &mut World, side: Side) {
    world.register_cvar(&CAMERA_ROTATION_LOCKED);
    let value = world.cvar(&CAMERA_ROTATION_LOCKED);
    world.insert_resource(CameraRotationLocked(value));
    world.subscribe_broadcast::<CVarChanged>(|world, event| {
        if event.name == CAMERA_ROTATION_LOCKED.name {
            let value = world.cvar(&CAMERA_ROTATION_LOCKED);
            world.insert_resource(CameraRotationLocked(value));
        }
    });
    world.bind_input(functions::CAMERA_ROTATE_LEFT, |world, args| {
        on_rotate(world, args, Angle::degrees(90.0))
    });
    world.bind_input(functions::CAMERA_ROTATE_RIGHT, |world, args| {
        on_rotate(world, args, Angle::degrees(270.0))
    });
    world.bind_input(functions::CAMERA_RESET, on_reset);
    if side == Side::Server {
        world.register_command(ConsoleCommand {
            name: "lockeyes",
            description: "Запрещает или разрешает поворот камеры клавишами.",
            help: "lockeyes <true|false>",
            execute: lock_eyes_command,
            complete: None,
        });
    }
}

#[cfg(test)]
mod tests;
