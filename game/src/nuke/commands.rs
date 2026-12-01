//! Команды администратора: взвести или разминировать бомбу (по желанию — с новым временем)
//! и разослать коды по факсам станции. Образец — `ToggleNukeCommand`, `SendNukeCodesCommand`
//! SS14 @ 2f4a2aad.
//!
//! Как в SS14: без номера берётся первая попавшаяся бомба; ошибка разбора времени выводит
//! ключ сообщения как есть.

use astrocore_console::{ConsoleCommand, ConsoleShell, ConsoleWorldExt};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::Nuke;
use crate::examine::loc;

fn parse_entity(world: &mut World, text: &str) -> Option<Entity> {
    crate::map_commands::find_target(world, text)
}

/// `nukearm [время] [бомба]`.
fn nukearm(world: &mut World, shell: &mut ConsoleShell, args: &[String]) {
    let bomb = if args.len() >= 2 {
        let Some(bomb) = parse_entity(world, &args[1]) else {
            shell.write_error(loc(world, "shell-entity-uid-must-be-number", &[]));
            return;
        };
        bomb
    } else {
        let first = world
            .query::<(Entity, &Nuke)>()
            .iter(world)
            .map(|(e, _)| e)
            .min();
        let Some(bomb) = first else {
            shell.write_error(loc(world, "cmd-nukearm-not-found", &[]));
            return;
        };
        bomb
    };
    if let Some(text) = args.first() {
        let Ok(timer) = text.parse::<f32>() else {
            shell.write_error("shell-argument-must-be-number".to_owned());
            return;
        };
        super::system::set_remaining_time(world, bomb, timer);
    }
    super::system::toggle_bomb(world, bomb);
}

/// `nukecodes <станция>`.
fn nukecodes(world: &mut World, shell: &mut ConsoleShell, args: &[String]) {
    if args.len() != 1 {
        shell.write_error(loc(world, "shell-need-exactly-one-argument", &[]));
        return;
    }
    let Some(station) = parse_entity(world, &args[0]) else {
        shell.write_error(loc(world, "shell-entity-uid-must-be-number", &[]));
        return;
    };
    super::codes::send_nuke_codes(world, station);
}

pub(super) fn register(world: &mut World) {
    world.register_command(ConsoleCommand {
        name: "nukearm",
        description: "Взвести или разминировать бомбу; можно сразу задать время.",
        help: "nukearm <время> <бомба>",
        execute: nukearm,
        complete: None,
    });
    world.register_command(ConsoleCommand {
        name: "nukecodes",
        description: "Разослать коды бомбы по факсам станции.",
        help: "nukecodes <станция>",
        execute: nukecodes,
        complete: None,
    });
}
