//! Данные программ КПК: картридж-программа, загрузчик со слотом и двумя контейнерами,
//! вид фрагмента окна, состояние окна хозяина и сообщения, события. Образец —
//! `CartridgeComponent`, `CartridgeLoaderComponent`, `CartridgeLoaderUiState`,
//! `CartridgeLoaderUiMessage`, `CartridgeUiMessage`, `CartridgeLoaderVisuals`,
//! `UIFragmentComponent` SS14 @ 2f4a2aad (ADR-0025).

use astrocore_data::DataNode;
use astrocore_net::NetEntity;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use serde::{Deserialize, Serialize};

use crate::item_slots::ItemSlot;

/// Контейнер программ, которые не удалить (`UnremovableContainerId`).
pub const UNREMOVABLE_CONTAINER: &str = "preinstalled-program-container";
/// Контейнер установленных программ (`RemovableContainerId`).
pub const REMOVABLE_CONTAINER: &str = "removable-program-container";
/// Слот картриджа (`CartridgeSlotId`).
pub const CARTRIDGE_SLOT: &str = "Cartridge-Slot";
/// Внешний вид: вставлен ли картридж (`CartridgeLoaderVisuals.CartridgeInserted`).
pub const VISUALS_CARTRIDGE_INSERTED: &str = "enum.CartridgeLoaderVisuals.CartridgeInserted";

/// Где лежит программа (`InstallationStatus`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum InstallationStatus {
    #[default]
    Cartridge,
    Installed,
    Readonly,
}

fn default_program_name() -> String {
    "default-program-name".into()
}

/// Программа (`CartridgeComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cartridge {
    #[serde(skip)]
    pub loader_uid: Option<Entity>,
    #[serde(default = "default_program_name")]
    pub program_name: String,
    /// Значок (`SpriteSpecifier`) как есть.
    #[serde(default)]
    pub icon: Option<DataNode>,
    #[serde(default)]
    pub installation_status: InstallationStatus,
}

fn disk_space() -> usize {
    8
}
fn yes() -> bool {
    true
}

/// Загрузчик программ (`CartridgeLoaderComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CartridgeLoader {
    #[serde(default)]
    pub cartridge_slot: ItemSlot,
    #[serde(skip)]
    pub active_program: Option<Entity>,
    #[serde(default = "disk_space")]
    pub disk_space: usize,
    #[serde(default = "yes")]
    pub notifications_enabled: bool,
    /// Ключ окна хозяина.
    #[serde(default)]
    pub ui_key: String,
}

/// Вид фрагмента окна программы (`UIFragmentComponent`): `ui: !type:Вид`.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiFragment {
    #[serde(default)]
    pub ui: Option<DataNode>,
}

impl UiFragment {
    /// Вид фрагмента: тег `!type:` поля `ui`.
    pub fn kind(&self) -> Option<&str> {
        self.ui.as_ref()?.type_tag()
    }
}

/// Программа в окне хозяина (ADR-0025): вместо компонента картриджа на клиенте.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProgramInfo {
    pub entity: NetEntity,
    /// Ключ названия.
    pub name: String,
    pub status: InstallationStatus,
    /// Вид фрагмента окна.
    pub fragment: Option<String>,
}

/// Список программ и запущенная (`CartridgeLoaderUiState`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CartridgeLoaderUiState {
    pub programs: Vec<ProgramInfo>,
    pub active_ui: Option<NetEntity>,
}

/// Состояние запущенной программы: её сущность и байты её состояния.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProgramUiState {
    pub program: NetEntity,
    pub data: Vec<u8>,
}

/// Состояние окна хозяина загрузчика (ADR-0025).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum LoaderUiState<H> {
    Host(H),
    Program(ProgramUiState),
}

/// Действие с программой (`CartridgeUiMessageAction`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CartridgeUiMessageAction {
    Activate,
    Deactivate,
    Install,
    Uninstall,
    UiReady,
}

/// Кнопка в списке программ (`CartridgeLoaderUiMessage`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CartridgeLoaderUiMessage {
    pub cartridge: NetEntity,
    pub action: CartridgeUiMessageAction,
}

/// Сообщение окна для запущенной программы (`CartridgeUiMessage`): поднимается на ней.
#[derive(Debug, Clone)]
pub struct CartridgeMessage<M> {
    pub loader: Entity,
    pub actor: Entity,
    pub message: M,
}

/// Программа вставлена или установлена (`CartridgeAddedEvent`). На программе.
#[derive(Debug, Clone, Copy)]
pub struct CartridgeAdded {
    pub loader: Entity,
}

/// Программа вынута или удалена (`CartridgeRemovedEvent`). На программе.
#[derive(Debug, Clone, Copy)]
pub struct CartridgeRemoved {
    pub loader: Entity,
}

/// Программа запущена (`CartridgeActivatedEvent`). На программе.
#[derive(Debug, Clone, Copy)]
pub struct CartridgeActivated {
    pub loader: Entity,
}

/// Программа закрыта (`CartridgeDeactivatedEvent`). На программе.
#[derive(Debug, Clone, Copy)]
pub struct CartridgeDeactivated {
    pub loader: Entity,
}

/// Окно программы готово (`CartridgeUiReadyEvent`). На запущенной программе.
#[derive(Debug, Clone, Copy)]
pub struct CartridgeUiReady {
    pub loader: Entity,
}

/// Уведомление программы (`CartridgeLoaderNotificationSentEvent`). На загрузчике.
#[derive(Debug, Clone)]
pub struct CartridgeLoaderNotificationSent {
    pub header: String,
    pub message: String,
}

/// Попытка установить программу (`ProgramInstallationAttempt`). Широковещательно.
#[derive(Debug, Clone)]
pub struct ProgramInstallationAttempt {
    pub loader: Entity,
    pub prototype: String,
    pub cancelled: bool,
}

/// Событие, пересланное программам (`CartridgeRelayedEvent<T>`). На программах.
#[derive(Debug, Clone)]
pub struct CartridgeRelayed<T> {
    pub loader: Entity,
    pub args: T,
}
