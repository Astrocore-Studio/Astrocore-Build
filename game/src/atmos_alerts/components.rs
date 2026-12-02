//! Консоль тревог атмосферы: компоненты, состояние и сообщения окна. Образец —
//! `AtmosAlertsComputerComponent` (с `AtmosAlertsDeviceNavMapData`,
//! `AtmosAlertsFocusDeviceData`, `AtmosAlertsComputerBoundInterfaceState`,
//! `AtmosAlertsComputerEntry`, сообщениями, `AtmosAlertsComputerGroup`),
//! `AtmosAlertsDeviceComponent` SS14 @ 2f4a2aad.
//!
//! Отличие: место устройства — точка в координатах грида, а не координаты от родителя;
//! устройства консоли — по ключу (сущность на сервере, сетевой номер на клиенте), как
//! маяки навигационной карты.

use std::collections::{BTreeMap, BTreeSet};

use astrocore_net::{NetComponent, NetEntity, NetError, WriteContext};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::atmos_alarms::AtmosAlarmType;

/// Ключ окна (`AtmosAlertsComputerUiKey.Key`).
pub const ATMOS_ALERTS_UI_KEY: &str = "enum.AtmosAlertsComputerUiKey.Key";
/// Вид окна на клиенте.
pub const ATMOS_ALERTS_UI_KIND: &str = "AtmosAlertsComputerBoundUserInterface";
/// Ключ вида экрана (`AtmosAlertsComputerVisuals.ComputerLayerScreen`).
pub const SCREEN_VISUALS: &str = "enum.AtmosAlertsComputerVisuals.ComputerLayerScreen";

/// Группа устройства (`AtmosAlertsComputerGroup`).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum AtmosAlertsComputerGroup {
    #[default]
    Invalid,
    AirAlarm,
    FireAlarm,
}

/// Устройство на консоли тревог (`AtmosAlertsDeviceComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AtmosAlertsDevice {
    #[serde(default)]
    pub group: AtmosAlertsComputerGroup,
}

/// Устройство на карте консоли (`AtmosAlertsDeviceNavMapData`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AtmosAlertsDeviceNavMapData {
    pub position: (f32, f32),
    pub group: AtmosAlertsComputerGroup,
}

/// Консоль тревог атмосферы (`AtmosAlertsComputerComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AtmosAlertsComputer {
    /// Выбранное в окне устройство.
    #[serde(skip)]
    pub focus_device: Option<NetEntity>,
    /// Устройства грида консоли по ключу.
    #[serde(skip)]
    pub atmos_devices: BTreeMap<u64, AtmosAlertsDeviceNavMapData>,
    /// Устройства, чьи тревоги на этой консоли заглушены.
    #[serde(skip)]
    pub silenced_devices: BTreeSet<NetEntity>,
}

type NetState = (
    Vec<(NetEntity, AtmosAlertsDeviceNavMapData)>,
    Vec<NetEntity>,
);

impl NetComponent for AtmosAlertsComputer {
    const NAME: &'static str = "AtmosAlertsComputer";
    const DEFERRED: bool = true;

    fn write(&self, world: &World, _: Entity, _: &WriteContext, out: &mut Vec<u8>) {
        let devices = self
            .atmos_devices
            .iter()
            .filter_map(|(key, data)| {
                let entity = Entity::try_from_bits(*key)?;
                Some((world.get::<NetEntity>(entity).copied()?, *data))
            })
            .collect();
        let state: NetState = (devices, self.silenced_devices.iter().copied().collect());
        if let Ok(bytes) = postcard::to_extend(&state, std::mem::take(out)) {
            *out = bytes;
        }
    }

    fn apply(world: &mut World, entity: Entity, bytes: &[u8]) -> Result<(), NetError> {
        let (devices, silenced): NetState = postcard::from_bytes(bytes)?;
        let mut comp = world
            .get::<AtmosAlertsComputer>(entity)
            .cloned()
            .unwrap_or_default();
        comp.atmos_devices = devices
            .into_iter()
            .map(|(net, data)| (u64::from(net.0), data))
            .collect();
        comp.silenced_devices = silenced.into_iter().collect();
        world.entity_mut(entity).insert(comp);
        Ok(())
    }
}

/// Строка устройства в окне (`AtmosAlertsComputerEntry`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AtmosAlertsComputerEntry {
    pub net_entity: NetEntity,
    pub position: (f32, f32),
    pub group: AtmosAlertsComputerGroup,
    pub alarm_state: AtmosAlarmType,
    pub entity_name: String,
    pub address: String,
}

/// Показания выбранной воздушной тревоги (`AtmosAlertsFocusDeviceData`): температура (К)
/// и давление (кПа) с уровнем тревоги, газы — моли, доля и уровень.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AtmosAlertsFocusDeviceData {
    pub net_entity: NetEntity,
    pub temperature: (f32, AtmosAlarmType),
    pub pressure: (f32, AtmosAlarmType),
    pub gases: BTreeMap<String, (f32, f32, AtmosAlarmType)>,
}

/// Состояние окна (`AtmosAlertsComputerBoundInterfaceState`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AtmosAlertsComputerState {
    pub air_alarms: Vec<AtmosAlertsComputerEntry>,
    pub fire_alarms: Vec<AtmosAlertsComputerEntry>,
    pub focus: Option<AtmosAlertsFocusDeviceData>,
}

/// Сообщения окна (`AtmosAlertsComputerFocusChangeMessage`,
/// `AtmosAlertsComputerDeviceSilencedMessage`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AtmosAlertsComputerMessage {
    FocusChange(Option<NetEntity>),
    DeviceSilenced { device: NetEntity, silence: bool },
}
