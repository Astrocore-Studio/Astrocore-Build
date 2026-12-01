//! Команда `adduplink [игрок] [КПК] [скидки]`: выдать аплинк на 20 телекристаллов.
//! Образец — `AddUplinkCommand` SS14 @ 2f4a2aad.
//!
//! Как в SS14: право — администратор; без игрока — себе; КПК по сетевому номеру, иначе
//! найденный у игрока; ответ — код-мелодия, «имплант» или ошибка.

use astrocore_console::{ConsoleCommand, ConsoleShell, ConsoleWorldExt};
use astrocore_loc::LocArg;
use astrocore_net::{NetEntities, NetEntity};
use bevy_ecs::world::World;

use super::system::{AddUplinkResult, add_uplink, code_text};
use crate::examine::loc;
use crate::fixed_point::FixedPoint2;
use astrocore_net::Session;

fn add_uplink_command(world: &mut World, shell: &mut ConsoleShell, args: &[String]) {
    if args.len() > 3 {
        shell.write_error(loc(world, "shell-wrong-arguments-number", &[]));
        return;
    }
    let session = match args.first() {
        Some(name) => match crate::admin_commands::session_by_name(world, name) {
            Some(session) => Some(session),
            None => {
                shell.write_line(loc(world, "shell-target-player-does-not-exist", &[]));
                return;
            }
        },
        None => shell.player,
    };
    let Some(user) = session.and_then(|s| world.get::<Session>(s)?.attached) else {
        shell.write_line(loc(world, "add-uplink-command-error-1", &[]));
        return;
    };
    let mut uplink = None;
    if let Some(text) = args.get(1) {
        let Ok(number) = text.parse::<u32>() else {
            shell.write_line(loc(world, "shell-entity-uid-must-be-number", &[]));
            return;
        };
        let Some(entity) = world.resource::<NetEntities>().entity(NetEntity(number)) else {
            shell.write_line(loc(world, "shell-invalid-entity-id", &[]));
            return;
        };
        uplink = Some(entity);
    }
    let mut discounted = false;
    if let Some(text) = args.get(2) {
        let Ok(value) = text.to_lowercase().parse::<bool>() else {
            shell.write_line(loc(world, "shell-invalid-bool", &[]));
            return;
        };
        discounted = value;
    }
    let (result, code) = add_uplink(world, user, FixedPoint2::new(20), uplink, discounted, false);
    match (result, code) {
        (AddUplinkResult::Pda, Some(code)) => shell.write_line(loc(
            world,
            "add-uplink-command-success-pda",
            &[("code", LocArg::from(code_text(&code)))],
        )),
        (AddUplinkResult::Implant, _) => {
            shell.write_line(loc(world, "add-uplink-command-success-implant", &[]));
        }
        (AddUplinkResult::Failure, _) => {
            shell.write_line(loc(world, "add-uplink-command-error-2", &[]));
        }
        _ => {}
    }
}

pub(super) fn install(world: &mut World) {
    world.register_command(ConsoleCommand {
        name: "adduplink",
        description: "Creates uplink on selected item and link it to users account",
        help: "adduplink [username] [item-id] [discounted]",
        execute: add_uplink_command,
        complete: None,
    });
}
