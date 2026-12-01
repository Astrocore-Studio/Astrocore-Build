//! Ядерная бомба: диск ядерной аутентификации в слоте, шестизначный код с клавиатуры окна,
//! закрепление на полу, взвод (тревога «дельта», объявление, песня, сирена) и взрыв огромной
//! силы; разминирование за 30 секунд; номер в имени бомбы; коды на бумаге и по факсам ЦК;
//! команды `nukearm` и `nukecodes`. Окно с клавиатурой — `nuke_ui.rs`. Образец —
//! `Content.Server/Nuke`, `Content.Shared/Nuke` SS14 @ 2f4a2aad.
//!
//! - [`components`] — компоненты, состояние и сообщения окна, события;
//! - [`system`] — слот диска, код, закрепление, взвод, таймеры, взрыв, вид, осмотр;
//! - [`codes`] — номер бомбы, бумага с кодами, рассылка кодов по факсам;
//! - [`commands`] — команды администратора.
//!
//! Нет пока: праздничного вида бомбы (`HolidayVisuals`).

pub mod codes;
pub mod commands;
pub mod components;
pub mod system;

use astrocore_ecs::{
    ComponentInit, EventWorldExt, GameWorldExt, MapInit, RegistryWorldExt, Update,
};
use astrocore_map::{AnchorStateChanged, EntInsertedIntoContainer, EntRemovedFromContainer};
use astrocore_ui::{BoundUiMessage, BoundUiOpened, UiWorldExt};
use bevy_ecs::world::World;

pub use codes::send_nuke_codes;
pub use components::*;
pub use system::{
    activate_bomb, arm_bomb, disarm_bomb, set_remaining_time, toggle_bomb, update_user_interface,
};

use crate::Side;
use crate::do_after::DoAfterDone;
use crate::examine::Examined;
use crate::microwave::BeingMicrowaved;

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Nuke>();
    world.register_data_component::<NukeDisk>();
    world.register_data_component::<NukeLabel>();
    world.register_data_component::<NukeCodePaper>();
    if !side.is_server() {
        return;
    }
    world.register_ui_message::<NukeMessage>();
    world.subscribe::<Nuke, ComponentInit>(|world, nuke, _| system::on_init(world, nuke));
    world.subscribe::<Nuke, MapInit>(|world, nuke, _| system::on_map_init(world, nuke));
    world.subscribe::<Nuke, EntInsertedIntoContainer>(|world, nuke, event| {
        let container = event.container.clone();
        system::on_item_slot_changed(world, nuke, &container);
    });
    world.subscribe::<Nuke, EntRemovedFromContainer>(|world, nuke, event| {
        let container = event.container.clone();
        system::on_item_slot_changed(world, nuke, &container);
    });
    world.subscribe::<Nuke, Examined>(system::on_examined);
    world.subscribe::<Nuke, AnchorStateChanged>(|world, nuke, event| {
        let anchored = event.anchored;
        system::on_anchor_changed(world, nuke, anchored);
    });
    world.subscribe::<Nuke, BoundUiOpened>(|world, nuke, _| {
        system::update_user_interface(world, nuke);
    });
    world.subscribe::<Nuke, BoundUiMessage<NukeMessage>>(|world, nuke, event| {
        let actor = event.actor;
        let message = event.message.clone();
        system::on_message(world, nuke, actor, &message);
    });
    world.subscribe::<Nuke, DoAfterDone<NukeDisarmDoAfter>>(system::on_do_after);
    world.subscribe::<NukeDisk, BeingMicrowaved>(|world, disk, _| {
        system::on_microwaved(world, disk);
    });
    world.subscribe::<NukeLabel, MapInit>(|world, nuke, _| codes::on_label_map_init(world, nuke));
    world.subscribe::<NukeCodePaper, MapInit>(|world, paper, _| {
        codes::on_paper_map_init(world, paper);
    });
    world.add_game_systems(Update, system::update);
    commands::register(world);
}

#[cfg(test)]
mod tests;
