//! Программы КПК: загрузчик со слотом картриджа и диском, программы-картриджи, запуск,
//! установка, уведомления; состояние программ идёт через окно хозяина (ADR-0025). Окно —
//! в `pda_ui.rs`. Образец — `Content.Shared/CartridgeLoader` SS14 @ 2f4a2aad.
//!
//! - [`components`] — картридж, загрузчик, фрагмент окна, состояния и сообщения, события;
//! - [`system`] — контейнеры, запуск и закрытие, установка и удаление, пересылка событий.

pub mod components;
pub mod system;

use astrocore_ecs::{ComponentInit, EventWorldExt, RegistryWorldExt};
use astrocore_map::{EntInsertedIntoContainer, EntRemovedFromContainer};
use astrocore_ui::{BoundUiMessage, UiWorldExt};
use bevy_ecs::world::World;

pub use components::*;
pub use system::{
    CartridgeLoaderUiChanged, activate_program, all_programs, deactivate_program, install_program,
    loader_ui_state, program_with, relay_event, send_notification, uninstall_program,
    update_cartridge_ui_state, update_ui_state,
};

use crate::Side;
use crate::interaction::{AfterInteract, InteractUsing};

/// Сообщение окна программы: загрузчик пересылает его запущенной программе
/// (`OnUiMessage`).
pub fn register_cartridge_message<M>(world: &mut World)
where
    M: serde::de::DeserializeOwned + Clone + Send + Sync + 'static,
{
    world.register_ui_message::<M>();
    world.subscribe::<CartridgeLoader, BoundUiMessage<M>>(|world, loader, event| {
        let Some(active) = world
            .get::<CartridgeLoader>(loader)
            .and_then(|l| l.active_program)
        else {
            return;
        };
        let mut message = CartridgeMessage {
            loader,
            actor: event.actor,
            message: event.message.clone(),
        };
        world.raise(active, &mut message);
    });
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Cartridge>();
    world.register_data_component::<CartridgeLoader>();
    world.register_data_component_as::<UiFragment>("UIFragment");
    if !side.is_server() {
        return;
    }
    world.register_ui_message::<CartridgeLoaderUiMessage>();
    world.subscribe::<CartridgeLoader, ComponentInit>(|world, loader, _| {
        system::on_init(world, loader);
    });
    world.subscribe::<CartridgeLoader, EntInsertedIntoContainer>(|world, loader, event| {
        let (container, item) = (event.container.clone(), event.entity);
        system::on_item_inserted(world, loader, &container, item);
    });
    world.subscribe::<CartridgeLoader, EntRemovedFromContainer>(|world, loader, event| {
        let (container, item) = (event.container.clone(), event.entity);
        system::on_item_removed(world, loader, &container, item);
    });
    world.subscribe::<CartridgeLoader, BoundUiMessage<CartridgeLoaderUiMessage>>(
        |world, loader, event| {
            let message = event.message.clone();
            system::on_loader_message(world, loader, &message);
        },
    );
    // Щелчки КПК пересылаются программам (`InitializeRelay`).
    world.subscribe::<CartridgeLoader, AfterInteract>(|world, loader, event| {
        relay_event(world, loader, event, false);
    });
    world.subscribe::<CartridgeLoader, InteractUsing>(|world, loader, event| {
        relay_event(world, loader, event, false);
    });
}

#[cfg(test)]
mod tests;
