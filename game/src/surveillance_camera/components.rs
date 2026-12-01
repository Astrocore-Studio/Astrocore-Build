//! Камеры наблюдения: компоненты, пакеты сети устройств, окна. Образец —
//! `SurveillanceCameraComponent`, `SurveillanceCameraRouterComponent`,
//! `SurveillanceCameraMonitorComponent`, `ActiveSurveillanceCameraMonitorComponent`,
//! `SurveillanceCameraPayloads`, `RoutedNetworkPayload`, `DeviceNetworkRouterComponent`,
//! `SharedSurveillanceCameraMonitorSystem` (состояния и сообщения окон),
//! `SharedSurveillanceCameraSystem` (виды) SS14 @ 2f4a2aad.

use std::collections::{BTreeMap, BTreeSet};

use astrocore_net::NetEntity;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use serde::{Deserialize, Serialize};

/// Ключ окна монитора (`SurveillanceCameraMonitorUiKey.Key`).
pub const MONITOR_UI_KEY: &str = "enum.SurveillanceCameraMonitorUiKey.Key";
/// Вид окна монитора на клиенте.
pub const MONITOR_UI_KIND: &str = "SurveillanceCameraMonitorBoundUserInterface";
/// Ключ окна настройки камеры (`SurveillanceCameraSetupUiKey.Camera`).
pub const SETUP_CAMERA_UI_KEY: &str = "enum.SurveillanceCameraSetupUiKey.Camera";
/// Ключ окна настройки роутера (`SurveillanceCameraSetupUiKey.Router`).
pub const SETUP_ROUTER_UI_KEY: &str = "enum.SurveillanceCameraSetupUiKey.Router";
/// Вид окна настройки на клиенте.
pub const SETUP_UI_KIND: &str = "SurveillanceCameraSetupBoundUi";
/// Слой вида камеры (`SurveillanceCameraVisualsKey.Layer`).
pub const VISUALS_LAYER: &str = "enum.SurveillanceCameraVisualsKey.Layer";
/// Ключ вида камеры (`SurveillanceCameraVisualsKey.Key`).
pub const VISUALS_KEY: &str = "enum.SurveillanceCameraVisualsKey.Key";
/// Наибольшая длина имени камеры (`CameraNameLimit`).
pub const CAMERA_NAME_LIMIT: usize = 32;

fn yes() -> bool {
    true
}

fn camera() -> String {
    "camera".into()
}

/// Камера (`SurveillanceCameraComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurveillanceCamera {
    /// Игроки, которым сейчас видно вокруг камеры.
    #[serde(skip)]
    pub active_pvs_viewers: BTreeSet<Entity>,
    /// Мониторы, показывающие камеру.
    #[serde(skip)]
    pub active_monitors: BTreeSet<Entity>,
    #[serde(default = "yes")]
    pub active: bool,
    #[serde(default = "camera", rename = "id")]
    pub camera_id: String,
    #[serde(default)]
    pub use_entity_name_as_camera_id: bool,
    #[serde(default)]
    pub name_set: bool,
    #[serde(default)]
    pub network_set: bool,
    /// Сети на выбор при настройке (`setupAvailableNetworks`).
    #[serde(default, rename = "setupAvailableNetworks")]
    pub available_networks: Vec<String>,
}

impl Default for SurveillanceCamera {
    fn default() -> Self {
        Self {
            active_pvs_viewers: BTreeSet::new(),
            active_monitors: BTreeSet::new(),
            active: true,
            camera_id: camera(),
            use_entity_name_as_camera_id: false,
            name_set: false,
            network_set: false,
            available_networks: Vec::new(),
        }
    }
}

/// Роутер камер (`SurveillanceCameraRouterComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurveillanceCameraRouter {
    #[serde(skip)]
    pub active: bool,
    #[serde(skip)]
    pub subnet_name: String,
    /// Мониторы, которым идут данные подсети.
    #[serde(skip)]
    pub monitor_routes: BTreeSet<i32>,
    #[serde(skip)]
    pub subnet_frequency: u32,
    #[serde(default, rename = "subnetFrequency")]
    pub subnet_frequency_id: Option<String>,
    #[serde(default, rename = "setupAvailableNetworks")]
    pub available_networks: Vec<String>,
}

/// Пересылка пакетов сети устройств (`DeviceNetworkRouterComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DeviceNetworkRouter {}

/// Монитор камер (`SurveillanceCameraMonitorComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SurveillanceCameraMonitor {
    #[serde(skip)]
    pub active_camera: Option<Entity>,
    #[serde(skip)]
    pub active_camera_address: i32,
    #[serde(skip)]
    pub last_heartbeat: f32,
    #[serde(skip)]
    pub last_heartbeat_sent: f32,
    #[serde(skip)]
    pub next_camera_address: Option<i32>,
    #[serde(skip)]
    pub viewers: BTreeSet<Entity>,
    /// Выбранная подсеть (прототип частоты).
    #[serde(skip)]
    pub active_subnet: Option<String>,
    #[serde(skip)]
    pub known_cameras: BTreeMap<i32, String>,
    /// Подсети: прототип частоты → адрес роутера.
    #[serde(skip)]
    pub known_subnets: BTreeMap<String, i32>,
}

/// Монитор показывает камеру (`ActiveSurveillanceCameraMonitorComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq)]
pub struct ActiveSurveillanceCameraMonitor;

/// Пакет, который отправитель подписывает собой (`IRoutableNetworkPayload`).
pub trait RoutablePayload: Clone + Send + Sync + 'static {
    fn set_sender(&mut self, address: Option<i32>, sender: Entity);
}

macro_rules! routable {
    ($(#[$meta:meta])* $name:ident { $($field:ident: $ty:ty),* }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq)]
        pub struct $name {
            $(pub $field: $ty,)*
            pub sender_address: Option<i32>,
            pub sender: Option<Entity>,
        }

        impl RoutablePayload for $name {
            fn set_sender(&mut self, address: Option<i32>, sender: Entity) {
                self.sender_address = address;
                self.sender = Some(sender);
            }
        }
    };
}

routable!(
    /// Камера подключена (`SurveillanceCameraConnectPayload`).
    SurveillanceCameraConnect {}
);
routable!(
    /// Просьба подключить камеру (`SurveillanceCameraConnectRequestPayload`).
    SurveillanceCameraConnectRequest {}
);
routable!(
    /// Просьба отозваться (`SurveillanceCameraHeartbeatRequestPayload`).
    SurveillanceCameraHeartbeatRequest {}
);
routable!(
    /// Камера жива (`SurveillanceCameraHeartbeatPayload`).
    SurveillanceCameraHeartbeat {}
);
routable!(
    /// Опрос камер подсети (`SurveillanceCameraPingPayload`).
    SurveillanceCameraPing { subnet: String }
);
routable!(
    /// Данные камеры (`SurveillanceCameraDataPayload`).
    SurveillanceCameraData { name: String, subnet: String }
);

/// Монитор подключается к подсети (`SurveillanceCameraSubnetConnectPayload`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SurveillanceCameraSubnetConnect;

/// Монитор отключается от подсети (`SurveillanceCameraSubnetDisconnectPayload`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SurveillanceCameraSubnetDisconnect;

/// Опрос роутеров (`SurveillanceCameraPingSubnetPayload`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SurveillanceCameraPingSubnet;

/// Данные подсети роутера (`SurveillanceCameraSubnetDataPayload`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SurveillanceCameraSubnetData {
    pub subnet: String,
    pub transmit_frequency: String,
}

/// Пакет для пересылки роутером (`RoutedNetworkPayload<T>`).
#[derive(Debug, Clone, PartialEq)]
pub struct RoutedNetworkPayload<T> {
    pub payload: T,
    pub override_frequency: Option<u32>,
    pub override_network: Option<i32>,
    pub target_address: Option<i32>,
}

/// Вид камеры (`SurveillanceCameraVisuals`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SurveillanceCameraVisuals {
    Active,
    InUse,
    Disabled,
    Xray,
    Emp,
}

/// Вид камеры на клиенте: состояние слоя по виду (`SurveillanceCameraVisualsComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SurveillanceCameraSprites {
    #[serde(default)]
    pub sprites: BTreeMap<String, String>,
}

/// Состояние окна монитора (`SurveillanceCameraMonitorUiState`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SurveillanceCameraMonitorUiState {
    pub active_camera: Option<NetEntity>,
    pub subnets: BTreeSet<String>,
    pub active_address: i32,
    pub active_subnet: Option<String>,
    pub cameras: BTreeMap<i32, String>,
}

/// Сообщения окна монитора (`SurveillanceCameraMonitorSwitchMessage`,
/// `…SubnetRequestMessage`, `…RefreshCamerasMessage`, `…RefreshSubnetsMessage`,
/// `…DisconnectMessage`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SurveillanceCameraMonitorMessage {
    Switch {
        address: i32,
        camera_subnet: Option<String>,
    },
    SubnetRequest(String),
    RefreshCameras,
    RefreshSubnets,
    Disconnect,
}

/// Состояние окна настройки (`SurveillanceCameraSetupBoundUiState`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SurveillanceCameraSetupUiState {
    pub name: String,
    pub network: u32,
    pub networks: Vec<String>,
    pub name_disabled: bool,
    pub network_disabled: bool,
}

/// Сообщения окна настройки (`SurveillanceCameraSetupSetName`,
/// `SurveillanceCameraSetupSetNetwork`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SurveillanceCameraSetupMessage {
    SetName(String),
    SetNetwork(i32),
}

/// Камера выключилась (`SurveillanceCameraDeactivateEvent`). На мониторах и широковещательно.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SurveillanceCameraDeactivate {
    pub camera: Entity,
}

/// Попытка включить камеру (`SurveillanceCameraSetActiveAttemptEvent`). На камере.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SurveillanceCameraSetActiveAttempt {
    pub cancelled: bool,
}

/// Смотрят ли на камеру ещё как-то (`SurveillanceCameraGetIsViewedExternallyEvent`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SurveillanceCameraGetIsViewedExternally {
    pub viewed: bool,
}
