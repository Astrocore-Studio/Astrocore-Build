//! Заметки: список строк в программе; добавить и удалить заметку (журнал администратора).
//! Образец — `NotekeeperCartridgeSystem`, `NotekeeperCartridgeComponent`,
//! `NotekeeperUiMessageEvent`, `NotekeeperUiState` SS14 @ 2f4a2aad.
//!
//! Как в SS14: удаляется первая одинаковая заметка.

use astrocore_ecs::EventWorldExt;
use astrocore_loc::EntityNameWorldExt;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::cartridge_loader::{CartridgeMessage, CartridgeUiReady, update_cartridge_ui_state};

/// Заметки (`NotekeeperCartridgeComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotekeeperCartridge {
    pub notes: Vec<String>,
}

/// Добавить или удалить (`NotekeeperUiAction`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NotekeeperUiAction {
    Add,
    Remove,
}

/// Сообщение окна заметок (`NotekeeperUiMessageEvent`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NotekeeperUiMessage {
    pub action: NotekeeperUiAction,
    pub note: String,
}

/// Состояние окна заметок (`NotekeeperUiState`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NotekeeperUiState {
    pub notes: Vec<String>,
}

fn update_ui_state(world: &mut World, program: Entity, loader: Entity) {
    let Some(notes) = world
        .get::<NotekeeperCartridge>(program)
        .map(|n| n.notes.clone())
    else {
        return;
    };
    update_cartridge_ui_state(world, loader, program, &NotekeeperUiState { notes });
}

fn on_message(world: &mut World, program: Entity, event: &CartridgeMessage<NotekeeperUiMessage>) {
    let note = event.message.note.clone();
    let text = match event.message.action {
        NotekeeperUiAction::Add => {
            if let Some(mut comp) = world.get_mut::<NotekeeperCartridge>(program) {
                comp.notes.push(note.clone());
            }
            format!(
                "{} added a note to PDA: '{note}' contained on: {}",
                world.entity_name(event.actor),
                world.entity_name(program)
            )
        }
        NotekeeperUiAction::Remove => {
            if let Some(mut comp) = world.get_mut::<NotekeeperCartridge>(program)
                && let Some(index) = comp.notes.iter().position(|n| *n == note)
            {
                comp.notes.remove(index);
            }
            format!(
                "{} removed a note from PDA: '{note}' was contained on: {}",
                world.entity_name(event.actor),
                world.entity_name(program)
            )
        }
    };
    add_admin_log(world, LogType::PdaInteract, LogImpact::Low, &text, &[], &[]);
    update_ui_state(world, program, event.loader);
}

pub(super) fn install(world: &mut World) {
    crate::cartridge_loader::register_cartridge_message::<NotekeeperUiMessage>(world);
    world.subscribe::<NotekeeperCartridge, CartridgeUiReady>(|world, program, event| {
        update_ui_state(world, program, event.loader);
    });
    world.subscribe::<NotekeeperCartridge, CartridgeMessage<NotekeeperUiMessage>>(
        |world, program, event| {
            let event = event.clone();
            on_message(world, program, &event);
        },
    );
}
