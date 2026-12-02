//! Консоль мониторинга энергосети: компоненты, состояние и сообщения окна. Образец —
//! `PowerMonitoringConsoleComponent` (с `PowerMonitoringDeviceMetaData`,
//! `PowerMonitoringConsoleBoundInterfaceState`, `PowerMonitoringConsoleEntry`,
//! `PowerMonitoringConsoleMessage`, `PowerMonitoringConsoleGroup`, `PowerMonitoringFlags`),
//! `PowerMonitoringCableNetworksComponent` (с `PowerCableChunk`),
//! `SharedPowerMonitoringConsoleSystem` (`ChunkSize`, `GetFlag`, `GetTileFromIndex`),
//! `PowerMonitoringDeviceComponent` SS14 @ 2f4a2aad.
//!
//! Отличия: место устройства — точка в координатах грида; устройства и главные устройства
//! набора — по ключу (сущность на сервере, сетевой номер на клиенте).

use std::collections::{BTreeMap, BTreeSet};

use astrocore_net::{NetComponent, NetEntity, NetError, WriteContext};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

/// Ключ окна (`PowerMonitoringConsoleUiKey.Key`).
pub const POWER_MONITORING_UI_KEY: &str = "enum.PowerMonitoringConsoleUiKey.Key";
/// Вид окна на клиенте.
pub const POWER_MONITORING_UI_KIND: &str = "PowerMonitoringConsoleBoundUserInterface";
/// Сторона чанка кабелей (`ChunkSize`): 5×5 клеток — 25 бит.
pub const CABLE_CHUNK_SIZE: i32 = 5;
/// Флаги консоли (`PowerMonitoringFlags`).
pub const ROGUE_POWER_CONSUMER: u8 = 1;
pub const POWER_NET_ABNORMALITIES: u8 = 2;

/// Бит клетки чанка (`GetFlag`).
pub fn cable_flag(relative: (i32, i32)) -> i32 {
    1 << (relative.0 * CABLE_CHUNK_SIZE + relative.1)
}

/// Клетка по номеру бита (`GetTileFromIndex`).
pub fn cable_tile_from_index(index: i32) -> (i32, i32) {
    (index / CABLE_CHUNK_SIZE, index % CABLE_CHUNK_SIZE)
}

/// Вид кабеля по имени (`CableType`): высокое, среднее напряжение, АПЦ.
pub fn cable_type_index(name: Option<&str>) -> usize {
    match name {
        Some("MediumVoltage") => 1,
        Some("Apc") => 2,
        _ => 0,
    }
}

/// Группа устройства (`PowerMonitoringConsoleGroup`).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum PowerMonitoringConsoleGroup {
    #[default]
    Generator,
    SMES,
    Substation,
    APC,
    Consumer,
}

/// Устройство на консоли (`PowerMonitoringDeviceMetaData`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PowerMonitoringDeviceMetaData {
    pub entity_name: String,
    pub position: (f32, f32),
    pub group: PowerMonitoringConsoleGroup,
    pub sprite_path: String,
    pub sprite_state: String,
    /// Главное устройство набора (ключ).
    pub collection_master: Option<u64>,
}

/// Консоль (`PowerMonitoringConsoleComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PowerMonitoringConsole {
    #[serde(skip)]
    pub focus: Option<Entity>,
    #[serde(skip)]
    pub focus_group: PowerMonitoringConsoleGroup,
    #[serde(skip)]
    pub flags: u8,
    /// Устройства по ключу.
    #[serde(skip)]
    pub device_meta_data: BTreeMap<u64, PowerMonitoringDeviceMetaData>,
}

fn net_key(world: &World, key: u64) -> Option<NetEntity> {
    world.get::<NetEntity>(Entity::try_from_bits(key)?).copied()
}

type ConsoleState = (u8, Vec<(NetEntity, PowerMonitoringDeviceMetaData)>);

impl NetComponent for PowerMonitoringConsole {
    const NAME: &'static str = "PowerMonitoringConsole";
    const DEFERRED: bool = true;

    fn write(&self, world: &World, _: Entity, _: &WriteContext, out: &mut Vec<u8>) {
        let devices = self
            .device_meta_data
            .iter()
            .filter_map(|(key, data)| {
                let mut data = data.clone();
                data.collection_master = data
                    .collection_master
                    .and_then(|m| net_key(world, m))
                    .map(|n| u64::from(n.0));
                Some((net_key(world, *key)?, data))
            })
            .collect();
        let state: ConsoleState = (self.flags, devices);
        if let Ok(bytes) = postcard::to_extend(&state, std::mem::take(out)) {
            *out = bytes;
        }
    }

    fn apply(world: &mut World, entity: Entity, bytes: &[u8]) -> Result<(), NetError> {
        let (flags, devices): ConsoleState = postcard::from_bytes(bytes)?;
        let mut comp = world
            .get::<PowerMonitoringConsole>(entity)
            .cloned()
            .unwrap_or_default();
        comp.flags = flags;
        comp.device_meta_data = devices
            .into_iter()
            .map(|(net, data)| (u64::from(net.0), data))
            .collect();
        world.entity_mut(entity).insert(comp);
        Ok(())
    }
}

/// Чанк кабелей 5×5 (`PowerCableChunk`): по виду кабеля — бит клетки.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerCableChunk {
    pub origin: (i32, i32),
    pub power_cable_data: [i32; 3],
}

impl PowerCableChunk {
    pub fn new(origin: (i32, i32)) -> Self {
        Self {
            origin,
            power_cable_data: [0; 3],
        }
    }
}

/// Кабели грида консоли (`PowerMonitoringCableNetworksComponent`): все и сеть выбранного.
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PowerMonitoringCableNetworks {
    #[serde(skip)]
    pub all_chunks: BTreeMap<(i32, i32), PowerCableChunk>,
    #[serde(skip)]
    pub focus_chunks: BTreeMap<(i32, i32), PowerCableChunk>,
}

type CableState = (Vec<PowerCableChunk>, Vec<PowerCableChunk>);

impl NetComponent for PowerMonitoringCableNetworks {
    const NAME: &'static str = "PowerMonitoringCableNetworks";

    fn write(&self, _: &World, _: Entity, _: &WriteContext, out: &mut Vec<u8>) {
        let state: CableState = (
            self.all_chunks.values().copied().collect(),
            self.focus_chunks.values().copied().collect(),
        );
        if let Ok(bytes) = postcard::to_extend(&state, std::mem::take(out)) {
            *out = bytes;
        }
    }

    fn apply(world: &mut World, entity: Entity, bytes: &[u8]) -> Result<(), NetError> {
        let (all, focus): CableState = postcard::from_bytes(bytes)?;
        let comp = PowerMonitoringCableNetworks {
            all_chunks: all.into_iter().map(|c| (c.origin, c)).collect(),
            focus_chunks: focus.into_iter().map(|c| (c.origin, c)).collect(),
        };
        world.entity_mut(entity).insert(comp);
        Ok(())
    }
}

/// Устройство на консолях (`PowerMonitoringDeviceComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PowerMonitoringDevice {
    #[serde(default)]
    pub source_node: String,
    #[serde(default)]
    pub load_node: String,
    #[serde(default)]
    pub load_nodes: Option<Vec<String>>,
    /// Имя набора: одинаковые устройства одной сети показываются одним главным.
    #[serde(default)]
    pub collection_name: String,
    #[serde(skip)]
    pub collection_master: Option<Entity>,
    #[serde(skip)]
    pub child_devices: BTreeSet<Entity>,
    #[serde(default, rename = "sprite")]
    pub sprite_path: String,
    #[serde(default, rename = "state")]
    pub sprite_state: String,
    #[serde(default)]
    pub group: PowerMonitoringConsoleGroup,
}

impl PowerMonitoringDevice {
    /// В наборе (`IsCollectionMasterOrChild`).
    pub fn in_collection(&self) -> bool {
        !self.collection_name.is_empty()
    }
}

/// Строка устройства (`PowerMonitoringConsoleEntry`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PowerMonitoringConsoleEntry {
    pub net_entity: NetEntity,
    pub group: PowerMonitoringConsoleGroup,
    pub power_value: f64,
    pub battery_level: Option<f32>,
}

/// Состояние окна (`PowerMonitoringConsoleBoundInterfaceState`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PowerMonitoringConsoleState {
    pub total_sources: f64,
    pub total_battery_usage: f64,
    pub total_loads: f64,
    pub all_entries: Vec<PowerMonitoringConsoleEntry>,
    pub focus_sources: Vec<PowerMonitoringConsoleEntry>,
    pub focus_loads: Vec<PowerMonitoringConsoleEntry>,
}

/// Выбор в окне (`PowerMonitoringConsoleMessage`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerMonitoringConsoleMessage {
    pub focus_device: Option<NetEntity>,
    pub focus_group: PowerMonitoringConsoleGroup,
}
