//! Работа загрузчика: слот картриджа и контейнеры программ; вставленная программа узнаёт
//! загрузчик и где лежит; запуск, закрытие, установка копии картриджа на диск, удаление;
//! пересылка щелчков программам; сообщения окна — запущенной программе; уведомления
//! программ. Образец — `CartridgeLoaderSystem` (с `.Programs`, `.Relay`, `.UserInterface`)
//! SS14 @ 2f4a2aad (ADR-0025).
//!
//! Как в SS14: закрыть можно только запущенную; установить нельзя, если диск занят или
//! такая программа уже есть на диске; запуск новой закрывает прежнюю; вынутая запущенная
//! программа закрывается.

use astrocore_ecs::{EventWorldExt, LifecycleWorldExt, MetaData};
use astrocore_map::{ContainerKind, ContainerWorldExt, SpawnWorldExt};
use astrocore_net::{AppearanceWorldExt, NetEntities, NetEntity};
use astrocore_ui::UiWorldExt;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::Serialize;

use super::components::*;
use crate::item_slots;

fn net(world: &World, entity: Entity) -> Option<NetEntity> {
    world.get::<NetEntity>(entity).copied()
}

fn entity_of(world: &World, net: NetEntity) -> Option<Entity> {
    world.get_resource::<NetEntities>()?.entity(net)
}

fn contained(world: &World, owner: Entity, id: &str) -> Vec<Entity> {
    world
        .container(owner, id)
        .map(|c| c.entities().to_vec())
        .unwrap_or_default()
}

/// Программы, которые не удалить (`GetPreinstalledPrograms`).
pub fn preinstalled_programs(world: &World, loader: Entity) -> Vec<Entity> {
    contained(world, loader, UNREMOVABLE_CONTAINER)
}

/// Установленные программы (`GetRemovablePrograms`).
pub fn removable_programs(world: &World, loader: Entity) -> Vec<Entity> {
    contained(world, loader, REMOVABLE_CONTAINER)
}

/// Программы на диске (`GetDiskPrograms`).
pub fn disk_programs(world: &World, loader: Entity) -> Vec<Entity> {
    let mut list = preinstalled_programs(world, loader);
    list.extend(removable_programs(world, loader));
    list
}

/// Все программы: на диске и в слоте (`GetAllPrograms`).
pub fn all_programs(world: &World, loader: Entity) -> Vec<Entity> {
    let mut list = disk_programs(world, loader);
    list.extend(item_slots::slot_item(world, loader, CARTRIDGE_SLOT));
    list
}

/// Первая программа с компонентом (`TryGetProgram<T>`).
pub fn program_with<T: bevy_ecs::component::Component>(
    world: &World,
    loader: Entity,
) -> Option<Entity> {
    all_programs(world, loader)
        .into_iter()
        .find(|p| world.get::<T>(*p).is_some())
}

/// Занято на диске (`UsedDiskSpace`).
pub fn used_disk_space(world: &World, loader: Entity) -> usize {
    disk_programs(world, loader).len()
}

fn has_program(world: &World, loader: Entity, program: Entity) -> bool {
    all_programs(world, loader).contains(&program)
}

pub(super) fn on_init(world: &mut World, loader: Entity) {
    let Some(slot) = world
        .get::<CartridgeLoader>(loader)
        .map(|l| l.cartridge_slot.clone())
    else {
        return;
    };
    item_slots::add_item_slot(world, loader, CARTRIDGE_SLOT, slot);
    world.ensure_container(loader, REMOVABLE_CONTAINER, ContainerKind::List);
    world.ensure_container(loader, UNREMOVABLE_CONTAINER, ContainerKind::List);
}

fn is_program_container(container: &str) -> bool {
    matches!(
        container,
        REMOVABLE_CONTAINER | UNREMOVABLE_CONTAINER | CARTRIDGE_SLOT
    )
}

/// Программа вставлена (`OnItemInserted`).
pub(super) fn on_item_inserted(world: &mut World, loader: Entity, container: &str, item: Entity) {
    if !is_program_container(container) {
        return;
    }
    if let Some(mut cartridge) = world.get_mut::<Cartridge>(item) {
        cartridge.loader_uid = Some(loader);
        cartridge.installation_status = match container {
            REMOVABLE_CONTAINER => InstallationStatus::Installed,
            UNREMOVABLE_CONTAINER => InstallationStatus::Readonly,
            _ => InstallationStatus::Cartridge,
        };
    }
    world.raise(item, &mut CartridgeAdded { loader });
    update_ui_state(world, loader);
    update_appearance(world, loader);
}

/// Программа вынута (`OnItemRemoved`).
pub(super) fn on_item_removed(world: &mut World, loader: Entity, container: &str, item: Entity) {
    if !is_program_container(container) {
        return;
    }
    let active = world
        .get::<CartridgeLoader>(loader)
        .and_then(|l| l.active_program);
    if active == Some(item) {
        if let Some(mut comp) = world.get_mut::<CartridgeLoader>(loader) {
            comp.active_program = None;
        }
        world.raise(item, &mut CartridgeDeactivated { loader });
    }
    if let Some(mut cartridge) = world.get_mut::<Cartridge>(item) {
        cartridge.loader_uid = None;
    }
    world.raise(item, &mut CartridgeRemoved { loader });
    update_ui_state(world, loader);
    update_appearance(world, loader);
}

fn update_appearance(world: &mut World, loader: Entity) {
    let inserted = item_slots::slot_item(world, loader, CARTRIDGE_SLOT).is_some();
    world.set_appearance(loader, VISUALS_CARTRIDGE_INSERTED, inserted);
}

/// Уведомление программы (`SendNotification`): только если уведомления включены.
pub fn send_notification(world: &mut World, loader: Entity, header: &str, message: &str) {
    if !world
        .get::<CartridgeLoader>(loader)
        .is_some_and(|l| l.notifications_enabled)
    {
        return;
    }
    world.raise(
        loader,
        &mut CartridgeLoaderNotificationSent {
            header: header.to_owned(),
            message: message.to_owned(),
        },
    );
}

/// Запустить программу (`ActivateProgram`).
pub fn activate_program(world: &mut World, loader: Entity, program: Entity) {
    if !has_program(world, loader, program) {
        return;
    }
    if let Some(active) = world
        .get::<CartridgeLoader>(loader)
        .and_then(|l| l.active_program)
    {
        deactivate_program(world, loader, active);
    }
    world.raise(program, &mut CartridgeActivated { loader });
    if let Some(mut comp) = world.get_mut::<CartridgeLoader>(loader) {
        comp.active_program = Some(program);
    }
    update_ui_state(world, loader);
}

/// Закрыть программу (`DeactivateProgram`).
pub fn deactivate_program(world: &mut World, loader: Entity, program: Entity) {
    let active = world
        .get::<CartridgeLoader>(loader)
        .and_then(|l| l.active_program);
    if !has_program(world, loader, program) || active != Some(program) {
        return;
    }
    world.raise(program, &mut CartridgeDeactivated { loader });
    if let Some(mut comp) = world.get_mut::<CartridgeLoader>(loader) {
        comp.active_program = None;
    }
    update_ui_state(world, loader);
}

/// Установить программу прототипа на диск (`InstallProgram`).
pub fn install_program(
    world: &mut World,
    loader: Entity,
    prototype: &str,
    deinstallable: bool,
) -> bool {
    let Some(space) = world.get::<CartridgeLoader>(loader).map(|l| l.disk_space) else {
        return false;
    };
    if used_disk_space(world, loader) >= space {
        return false;
    }
    let mut attempt = ProgramInstallationAttempt {
        loader,
        prototype: prototype.to_owned(),
        cancelled: false,
    };
    world.raise_broadcast(&mut attempt);
    if attempt.cancelled {
        return false;
    }
    let container = if deinstallable {
        REMOVABLE_CONTAINER
    } else {
        UNREMOVABLE_CONTAINER
    };
    let at = astrocore_map::EntityCoordinates::new(loader, astrocore_math::Vec2::ZERO);
    let Ok(program) = world.spawn_attached(prototype, at) else {
        return false;
    };
    if world
        .insert_into_container(program, loader, container)
        .is_err()
    {
        world.delete_entity(program);
        return false;
    }
    true
}

/// Удалить программу с диска (`UninstallProgram`).
pub fn uninstall_program(world: &mut World, loader: Entity, program: Entity) -> bool {
    if !disk_programs(world, loader).contains(&program) {
        return false;
    }
    world.queue_delete(program);
    true
}

fn prototype_of(world: &World, entity: Entity) -> Option<String> {
    world
        .get::<MetaData>(entity)
        .and_then(|m| m.prototype.as_deref().map(str::to_owned))
}

/// Установить копию картриджа (`InstallCartridge`): такой программы на диске ещё нет.
pub fn install_cartridge(world: &mut World, loader: Entity, cartridge: Entity) -> bool {
    if world.get::<Cartridge>(cartridge).is_none() {
        return false;
    }
    let Some(prototype) = prototype_of(world, cartridge) else {
        return false;
    };
    if disk_programs(world, loader)
        .into_iter()
        .any(|p| prototype_of(world, p).as_deref() == Some(prototype.as_str()))
    {
        return false;
    }
    install_program(world, loader, &prototype, true)
}

/// Кнопки списка программ (`OnLoaderUiMessage`).
pub(super) fn on_loader_message(
    world: &mut World,
    loader: Entity,
    message: &CartridgeLoaderUiMessage,
) {
    let Some(cartridge) = entity_of(world, message.cartridge) else {
        return;
    };
    match message.action {
        CartridgeUiMessageAction::Activate => activate_program(world, loader, cartridge),
        CartridgeUiMessageAction::Deactivate => deactivate_program(world, loader, cartridge),
        CartridgeUiMessageAction::Install => {
            install_cartridge(world, loader, cartridge);
        }
        CartridgeUiMessageAction::Uninstall => {
            uninstall_program(world, loader, cartridge);
        }
        CartridgeUiMessageAction::UiReady => {
            if let Some(active) = world
                .get::<CartridgeLoader>(loader)
                .and_then(|l| l.active_program)
            {
                world.raise(active, &mut CartridgeUiReady { loader });
            }
        }
    }
}

/// Список программ и запущенная (`CartridgeLoaderUiState`).
pub fn loader_ui_state(world: &World, loader: Entity) -> CartridgeLoaderUiState {
    let programs = all_programs(world, loader)
        .into_iter()
        .filter_map(|program| {
            let cartridge = world.get::<Cartridge>(program)?;
            Some(ProgramInfo {
                entity: net(world, program)?,
                name: cartridge.program_name.clone(),
                status: cartridge.installation_status,
                fragment: world
                    .get::<UiFragment>(program)
                    .and_then(|f| f.kind().map(str::to_owned)),
            })
        })
        .collect();
    let active_ui = world
        .get::<CartridgeLoader>(loader)
        .and_then(|l| l.active_program)
        .and_then(|p| net(world, p));
    CartridgeLoaderUiState {
        programs,
        active_ui,
    }
}

/// Хозяин загрузчика собирает своё состояние окна сам (у КПК — `PdaUpdateState`).
/// Событие просит его обновить окно (`UpdateUiState`).
#[derive(Debug, Clone, Copy)]
pub struct CartridgeLoaderUiChanged;

/// Обновить окно хозяина (`UpdateUiState`).
pub fn update_ui_state(world: &mut World, loader: Entity) {
    world.raise(loader, &mut CartridgeLoaderUiChanged);
}

/// Состояние запущенной программы в окно хозяина (`UpdateCartridgeUiState`).
pub fn update_cartridge_ui_state<T: Serialize>(
    world: &mut World,
    loader: Entity,
    program: Entity,
    state: &T,
) {
    let Some(key) = world
        .get::<CartridgeLoader>(loader)
        .map(|l| l.ui_key.clone())
    else {
        return;
    };
    let (Some(program), Ok(data)) = (net(world, program), postcard::to_allocvec(state)) else {
        return;
    };
    let state: LoaderUiState<()> = LoaderUiState::Program(ProgramUiState { program, data });
    world.set_ui_state(loader, &key, &state);
}

/// Переслать событие программам (`RelayEvent`); `foreground_only` — только запущенной.
pub fn relay_event<T: Clone + Send + Sync + 'static>(
    world: &mut World,
    loader: Entity,
    args: &mut T,
    foreground_only: bool,
) {
    let targets = if foreground_only {
        world
            .get::<CartridgeLoader>(loader)
            .and_then(|l| l.active_program)
            .into_iter()
            .collect()
    } else {
        all_programs(world, loader)
    };
    let mut event = CartridgeRelayed {
        loader,
        args: args.clone(),
    };
    for program in targets {
        world.raise(program, &mut event);
    }
    *args = event.args;
}
