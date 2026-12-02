//! Консоль мониторинга атмосферы: компоненты, чанки труб, состояние окна. Образец —
//! `AtmosMonitoringConsoleComponent` (с `AtmosPipeChunk`, `AtmosDeviceNavMapData`,
//! `AtmosMonitoringConsoleBoundInterfaceState`, `AtmosMonitoringConsoleEntry`,
//! `AtmosMonitoringConsoleSubnet`), `AtmosMonitoringConsoleDeviceComponent`,
//! `GasPipeSensorComponent`, `SharedAtmosMonitoringConsoleSystem` (состояние консоли)
//! SS14 @ 2f4a2aad.
//!
//! Отличия: место устройства — точка в координатах грида; устройства консоли — по ключу
//! (сущность на сервере, сетевой номер на клиенте); полное состояние после смены родителя
//! консоли — пометкой всех чанков изменёнными.

use std::collections::BTreeMap;

use astrocore_ecs::GameTick;
use astrocore_math::Color;
use astrocore_net::{NetComponent, NetEntity, NetError, WriteContext};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

/// Ключ окна (`AtmosMonitoringConsoleUiKey.Key`).
pub const ATMOS_MONITORING_UI_KEY: &str = "enum.AtmosMonitoringConsoleUiKey.Key";
/// Вид окна на клиенте.
pub const ATMOS_MONITORING_UI_KIND: &str = "AtmosMonitoringConsoleBoundUserInterface";
/// Сторона чанка труб в клетках (`ChunkSize`).
pub const PIPE_CHUNK_SIZE: i32 = 4;

/// Подсеть труб в чанке (`AtmosMonitoringConsoleSubnet`): сеть, слой, цвет.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct AtmosMonitoringConsoleSubnet {
    pub net_id: i32,
    pub pipe_layer: u8,
    pub color: [u8; 4],
}

/// Чанк труб 4×4 клетки (`AtmosPipeChunk`): по подсети — 4 бита направлений на клетку.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AtmosPipeChunk {
    pub origin: (i32, i32),
    pub atmos_pipe_data: BTreeMap<AtmosMonitoringConsoleSubnet, u64>,
    pub last_update: GameTick,
}

/// Устройство на карте консоли (`AtmosDeviceNavMapData`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AtmosDeviceNavMapData {
    pub position: (f32, f32),
    pub net_id: i32,
    pub nav_map_blip: String,
    /// Сторона света (`Direction`): юг 0, восток 2, север 4, запад 6.
    pub direction: u8,
    pub pipe_color: [u8; 4],
    pub pipe_layer: u8,
}

/// Цвет по умолчанию (`default(Color)`): прозрачный чёрный.
fn default_tile_color() -> Color {
    Color::rgba(0.0, 0.0, 0.0, 0.0)
}

/// Консоль мониторинга атмосферы (`AtmosMonitoringConsoleComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AtmosMonitoringConsole {
    #[serde(skip)]
    pub atmos_pipe_chunks: BTreeMap<(i32, i32), AtmosPipeChunk>,
    /// Устройства по ключу.
    #[serde(skip)]
    pub atmos_devices: BTreeMap<u64, AtmosDeviceNavMapData>,
    #[serde(default = "default_tile_color")]
    pub nav_map_tile_color: Color,
    #[serde(default = "default_tile_color")]
    pub nav_map_wall_color: Color,
}

impl Default for AtmosMonitoringConsole {
    fn default() -> Self {
        Self {
            atmos_pipe_chunks: BTreeMap::new(),
            atmos_devices: BTreeMap::new(),
            nav_map_tile_color: default_tile_color(),
            nav_map_wall_color: default_tile_color(),
        }
    }
}

type ChunkState = Vec<((i32, i32), Vec<(AtmosMonitoringConsoleSubnet, u64)>)>;

/// Состояние консоли (`AtmosMonitoringConsoleState`, `AtmosMonitoringConsoleDeltaState`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AtmosMonitoringConsoleNetState {
    pub chunks: ChunkState,
    pub devices: Vec<(NetEntity, AtmosDeviceNavMapData)>,
    /// Все чанки — у частичного состояния.
    pub all_chunks: Option<Vec<(i32, i32)>>,
    pub tile_color: Color,
    pub wall_color: Color,
}

/// Состояние для клиента, у которого консоль есть с такта `since` (`OnGetState`).
pub fn net_state(
    world: &World,
    console: &AtmosMonitoringConsole,
    since: GameTick,
) -> AtmosMonitoringConsoleNetState {
    let full = since == GameTick::ZERO;
    let chunks = console
        .atmos_pipe_chunks
        .iter()
        .filter(|(_, c)| full || c.last_update >= since)
        .map(|(o, c)| {
            (
                *o,
                c.atmos_pipe_data.iter().map(|(k, v)| (*k, *v)).collect(),
            )
        })
        .collect();
    let devices = console
        .atmos_devices
        .iter()
        .filter_map(|(key, data)| {
            let entity = Entity::try_from_bits(*key)?;
            Some((world.get::<NetEntity>(entity).copied()?, data.clone()))
        })
        .collect();
    AtmosMonitoringConsoleNetState {
        chunks,
        devices,
        all_chunks: (!full).then(|| console.atmos_pipe_chunks.keys().copied().collect()),
        tile_color: console.nav_map_tile_color,
        wall_color: console.nav_map_wall_color,
    }
}

/// Применить состояние на клиенте (`OnHandleState`).
pub fn apply_net_state(
    console: &mut AtmosMonitoringConsole,
    state: AtmosMonitoringConsoleNetState,
) {
    match &state.all_chunks {
        Some(all) => console.atmos_pipe_chunks.retain(|o, _| all.contains(o)),
        None => console
            .atmos_pipe_chunks
            .retain(|o, _| state.chunks.iter().any(|(c, _)| c == o)),
    }
    for (origin, data) in state.chunks {
        console.atmos_pipe_chunks.insert(
            origin,
            AtmosPipeChunk {
                origin,
                atmos_pipe_data: data.into_iter().collect(),
                last_update: GameTick::ZERO,
            },
        );
    }
    console.atmos_devices = state
        .devices
        .into_iter()
        .map(|(net, data)| (u64::from(net.0), data))
        .collect();
    console.nav_map_tile_color = state.tile_color;
    console.nav_map_wall_color = state.wall_color;
}

impl NetComponent for AtmosMonitoringConsole {
    const NAME: &'static str = "AtmosMonitoringConsole";
    const DEFERRED: bool = true;

    fn write(&self, world: &World, _: Entity, ctx: &WriteContext, out: &mut Vec<u8>) {
        let state = net_state(world, self, ctx.since);
        if let Ok(bytes) = postcard::to_extend(&state, std::mem::take(out)) {
            *out = bytes;
        }
    }

    fn apply(world: &mut World, entity: Entity, bytes: &[u8]) -> Result<(), NetError> {
        let state: AtmosMonitoringConsoleNetState = postcard::from_bytes(bytes)?;
        let mut comp = world
            .get::<AtmosMonitoringConsole>(entity)
            .cloned()
            .unwrap_or_default();
        apply_net_state(&mut comp, state);
        world.entity_mut(entity).insert(comp);
        Ok(())
    }
}

fn yes() -> bool {
    true
}

/// Устройство на карте консолей (`AtmosMonitoringConsoleDeviceComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AtmosMonitoringConsoleDevice {
    /// Отметка на карте (прототип `navMapBlip`); без неё — только трубы.
    #[serde(default)]
    pub nav_map_blip: Option<String>,
    /// Рисовать трубы и без соседей (`ShowAbsentConnections`).
    #[serde(default = "yes")]
    pub show_absent_connections: bool,
}

impl Default for AtmosMonitoringConsoleDevice {
    fn default() -> Self {
        Self {
            nav_map_blip: None,
            show_absent_connections: true,
        }
    }
}

/// Датчик трубы (`GasPipeSensorComponent`): его показания — в окне консоли.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct GasPipeSensor {}

/// Строка сети в окне (`AtmosMonitoringConsoleEntry`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AtmosMonitoringConsoleEntry {
    pub net_entity: NetEntity,
    pub position: (f32, f32),
    pub net_id: i32,
    pub entity_name: String,
    pub address: String,
    pub temperature: f32,
    pub pressure: f32,
    pub total_mol: f32,
    /// Доля газа по имени прототипа.
    pub gas_data: BTreeMap<String, f32>,
    pub color: [u8; 4],
    pub is_powered: bool,
}

/// Состояние окна (`AtmosMonitoringConsoleBoundInterfaceState`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AtmosMonitoringConsoleState {
    pub atmos_networks: Vec<AtmosMonitoringConsoleEntry>,
}
