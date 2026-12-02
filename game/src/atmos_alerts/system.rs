//! Консоль тревог атмосферы на сервере: при появлении и смене родителя консоль собирает
//! закреплённые устройства тревог своего грида (и при расколе грида), закрепление и
//! удаление устройства обновляет консоли грида; раз в секунду — состояния воздушных и
//! пожарных тревог грида (взломанная — «норма», без питания — «нет данных»), области
//! карты от датчиков в списках воздушных тревог, экран консоли по худшей незаглушённой
//! тревоге и окно с показаниями выбранной тревоги. Образец — `AtmosAlertsComputerSystem`,
//! `SharedAtmosAlertsComputerSystem`, `AirAlarmSystem` (`CalculatePressureAverage`,
//! `CalculateTemperatureAverage`, `CalculateGasMolarConcentrationAverage`) SS14 @ 2f4a2aad.
//!
//! Как в SS14: для выбранной тревоги с закрытым окном консоль просит её датчики прислать
//! данные, а в цикле по датчикам регистрирует саму себя; списки тревог собираются и
//! области обновляются, даже когда окно закрыто; откреплённое устройство с консолей не
//! убирается (данные для карты есть только у закреплённого).

use std::collections::{BTreeMap, BTreeSet};

use astrocore_ecs::{ComponentInit, EntityTerminating, EventWorldExt, GameTime};
use astrocore_loc::EntityNameWorldExt;
use astrocore_map::{AnchorStateChanged, EntParentChanged, MapGrid, Transform, TransformWorldExt};
use astrocore_net::{AppearanceWorldExt, NetEntities, NetEntity};
use astrocore_ui::{BoundUiMessage, UiWorldExt, UserInterface};
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;

use super::components::{
    ATMOS_ALERTS_UI_KEY, AtmosAlertsComputer, AtmosAlertsComputerEntry, AtmosAlertsComputerGroup,
    AtmosAlertsComputerMessage, AtmosAlertsComputerState, AtmosAlertsDevice,
    AtmosAlertsDeviceNavMapData, AtmosAlertsFocusDeviceData, SCREEN_VISUALS,
};
use crate::atmos_alarms::{AirAlarm, AtmosAlarmType, AtmosAlarmable, AtmosMonitor};
use crate::device_network::{DeviceList, DeviceNetwork};
use crate::nav_map::NavMap;
use crate::nav_map::regions::{NavMapRegionProperties, add_or_update_region, remove_region};

/// Раз во столько секунд (`UpdateTime`).
pub const UPDATE_TIME: f32 = 1.0;

#[derive(Resource, Debug)]
struct UpdateTimer(f32);

impl Default for UpdateTimer {
    fn default() -> Self {
        Self(UPDATE_TIME)
    }
}

fn grid_of(world: &World, entity: Entity) -> Option<Entity> {
    world.get::<Transform>(entity)?.grid()
}

fn anchored(world: &World, entity: Entity) -> bool {
    world
        .get::<Transform>(entity)
        .is_some_and(Transform::anchored)
}

/// Место сущности в координатах грида.
fn grid_position(world: &World, entity: Entity, grid: Entity) -> Option<(f32, f32)> {
    let at = world.world_transform(entity)?;
    let local = world.world_transform(grid)?.to_local(at.position);
    Some((local.x, local.y))
}

/// Устройство для карты консоли (`TryGetAtmosDeviceNavMapData`): только закреплённое.
fn device_nav_map_data(world: &World, device: Entity) -> Option<AtmosAlertsDeviceNavMapData> {
    let group = world.get::<AtmosAlertsDevice>(device)?.group;
    if !anchored(world, device) {
        return None;
    }
    let grid = grid_of(world, device)?;
    Some(AtmosAlertsDeviceNavMapData {
        position: grid_position(world, device, grid)?,
        group,
    })
}

/// Собрать устройства грида консоли (`InitalizeConsole`).
fn initialize_console(world: &mut World, console: Entity) {
    let Some(grid) = grid_of(world, console) else {
        return;
    };
    let devices: Vec<Entity> = world
        .query::<(Entity, &AtmosAlertsDevice)>()
        .iter(world)
        .map(|(e, _)| e)
        .collect();
    let data: BTreeMap<u64, AtmosAlertsDeviceNavMapData> = devices
        .into_iter()
        .filter(|d| grid_of(world, *d) == Some(grid))
        .filter_map(|d| Some((d.to_bits(), device_nav_map_data(world, d)?)))
        .collect();
    if let Some(mut comp) = world.get_mut::<AtmosAlertsComputer>(console) {
        comp.atmos_devices = data;
    }
}

/// Устройство появилось или пропало (`OnDeviceAdditionOrRemoval`). `terminating` —
/// удаление: в SS14 удаляемое устройство ещё закреплено, у нас его открепляют раньше.
fn on_device_addition_or_removal(
    world: &mut World,
    device: Entity,
    adding: bool,
    terminating: bool,
) {
    let Some(grid) = grid_of(world, device) else {
        return;
    };
    if world.get::<NavMap>(grid).is_none() {
        return;
    }
    let data = device_nav_map_data(world, device);
    if data.is_none() && !terminating {
        return;
    }
    let consoles: Vec<Entity> = world
        .query::<(Entity, &AtmosAlertsComputer, &Transform)>()
        .iter(world)
        .filter(|(_, _, xform)| xform.grid() == Some(grid))
        .map(|(e, _, _)| e)
        .collect();
    for console in consoles {
        if adding {
            if let (Some(mut comp), Some(data)) =
                (world.get_mut::<AtmosAlertsComputer>(console), data)
            {
                comp.atmos_devices.insert(device.to_bits(), data);
            }
        } else {
            if let Some(mut comp) = world.get_mut::<AtmosAlertsComputer>(console) {
                comp.atmos_devices.remove(&device.to_bits());
            }
            remove_region(world, grid, device);
        }
    }
}

/// Тревоги группы на гриде (`GetAlarmStateData`); заодно — области от датчиков.
pub fn alarm_state_data(
    world: &mut World,
    grid: Entity,
    group: AtmosAlertsComputerGroup,
) -> Vec<AtmosAlertsComputerEntry> {
    let alarms: Vec<Entity> = world
        .query::<(Entity, &AtmosAlertsDevice, &AtmosAlarmable, &DeviceNetwork)>()
        .iter(world)
        .filter(|(_, device, _, _)| device.group == group)
        .map(|(e, _, _, _)| e)
        .collect();
    let mut entries = Vec::new();
    for alarm in alarms {
        if grid_of(world, alarm) != Some(grid) || !anchored(world, alarm) {
            continue;
        }
        if world.get::<MapGrid>(grid).is_none() || world.get::<NavMap>(grid).is_none() {
            continue;
        }
        let last = world
            .get::<AtmosAlarmable>(alarm)
            .map_or(AtmosAlarmType::Invalid, |a| a.last_alarm_state);
        let mut alarm_state = if last == AtmosAlarmType::Emagged {
            AtmosAlarmType::Normal
        } else {
            last
        };
        if !crate::power::is_powered(world, alarm) {
            alarm_state = AtmosAlarmType::Invalid;
        }
        let Some(net_entity) = world.get::<NetEntity>(alarm).copied() else {
            continue;
        };
        let entry = AtmosAlertsComputerEntry {
            net_entity,
            position: grid_position(world, alarm, grid).unwrap_or_default(),
            group,
            alarm_state,
            entity_name: world.entity_name(alarm),
            address: crate::device_network::address_of(world, alarm),
        };
        if world.get::<DeviceList>(alarm).is_some() {
            let mut seeds = BTreeSet::new();
            for sensor in crate::device_network::devices_of(world, alarm) {
                if world.get::<AtmosMonitor>(sensor).is_none() {
                    continue;
                }
                if anchored(world, sensor)
                    && grid_of(world, sensor) == Some(grid)
                    && let Some((x, y)) = grid_position(world, sensor, grid)
                {
                    seeds.insert((x.floor() as i32, y.floor() as i32));
                }
            }
            if seeds.is_empty() {
                remove_region(world, grid, alarm);
            } else {
                let properties = NavMapRegionProperties::new(ATMOS_ALERTS_UI_KEY, seeds);
                add_or_update_region(world, grid, alarm, properties);
            }
        } else {
            remove_region(world, grid, alarm);
        }
        entries.push(entry);
    }
    entries
}

/// Среднее давление датчиков тревоги (`CalculatePressureAverage`).
pub fn pressure_average(alarm: &AirAlarm) -> f32 {
    average(alarm.sensor_data.values().map(|v| v.pressure))
}

/// Средняя температура датчиков тревоги (`CalculateTemperatureAverage`).
pub fn temperature_average(alarm: &AirAlarm) -> f32 {
    average(alarm.sensor_data.values().map(|v| v.temperature))
}

fn average(values: impl Iterator<Item = f32>) -> f32 {
    let values: Vec<f32> = values.collect();
    if values.is_empty() {
        0.0
    } else {
        values.iter().sum::<f32>() / values.len() as f32
    }
}

/// Средние моли газа и его доля по датчикам (`CalculateGasMolarConcentrationAverage`).
pub fn gas_molar_concentration_average(alarm: &AirAlarm, gas: &str) -> (f32, f32) {
    let data: Vec<f32> = alarm
        .sensor_data
        .values()
        .filter_map(|v| v.gases.get(gas).copied())
        .collect();
    if data.is_empty() {
        return (0.0, 0.0);
    }
    let total: f32 = alarm.sensor_data.values().map(|v| v.total_moles).sum();
    (
        average(data.iter().copied()),
        data.iter().sum::<f32>() / total,
    )
}

fn worse(current: AtmosAlarmType, checked: Option<AtmosAlarmType>) -> AtmosAlarmType {
    match checked {
        Some(state) if state > current => state,
        _ => current,
    }
}

/// Показания выбранной тревоги (`GetFocusAlarmData`).
fn focus_alarm_data(
    world: &mut World,
    console: Entity,
    focus: Option<NetEntity>,
    grid: Entity,
) -> Option<AtmosAlertsFocusDeviceData> {
    let net = focus?;
    let device = world.get_resource::<NetEntities>()?.entity(net)?;
    if !anchored(world, device) || grid_of(world, device) != Some(grid) {
        return None;
    }
    world.get::<AirAlarm>(device)?;
    let ui_open = world
        .get::<UserInterface>(device)
        .is_some_and(|ui| !ui.actors(crate::atmos_alarms::AIR_ALARM_UI_KEY).is_empty());
    if !ui_open {
        crate::atmos_alarms::register(world, device, None);
        crate::atmos_alarms::sync(world, device, None);
        let sensors = world.get::<AirAlarm>(device)?.sensor_data.len();
        for _ in 0..sensors {
            crate::atmos_alarms::register(world, console, None);
        }
    }
    let alarm = world.get::<AirAlarm>(device)?.clone();
    let mut temperature = (temperature_average(&alarm), AtmosAlarmType::Normal);
    let mut pressure = (pressure_average(&alarm), AtmosAlarmType::Normal);
    let mut gases: BTreeMap<String, (f32, f32, AtmosAlarmType)> = BTreeMap::new();
    let total_moles: f32 = alarm.sensor_data.values().map(|v| v.total_moles).sum();
    for sensor in alarm.sensor_data.values() {
        temperature.1 = worse(
            temperature.1,
            sensor.temperature_threshold.check(sensor.temperature),
        );
        pressure.1 = worse(pressure.1, sensor.pressure_threshold.check(sensor.pressure));
        if total_moles > 1e-8 {
            for (gas, threshold) in &sensor.gas_thresholds {
                if !gases.contains_key(gas) {
                    let (mol, percentage) = gas_molar_concentration_average(&alarm, gas);
                    if mol < 1e-8 {
                        continue;
                    }
                    gases.insert(gas.clone(), (mol, percentage, AtmosAlarmType::Normal));
                }
                if let Some(entry) = gases.get_mut(gas) {
                    entry.2 = worse(entry.2, threshold.check(entry.1));
                }
            }
        }
    }
    Some(AtmosAlertsFocusDeviceData {
        net_entity: net,
        temperature,
        pressure,
        gases,
    })
}

/// Состояние окна, если оно открыто (`UpdateUIState`).
fn update_ui_state(
    world: &mut World,
    console: Entity,
    air_alarms: Vec<AtmosAlertsComputerEntry>,
    fire_alarms: Vec<AtmosAlertsComputerEntry>,
    grid: Entity,
) {
    let open = world
        .get::<UserInterface>(console)
        .is_some_and(|ui| !ui.actors(ATMOS_ALERTS_UI_KEY).is_empty());
    if !open || world.get::<MapGrid>(grid).is_none() {
        return;
    }
    if world.get::<NavMap>(grid).is_none() {
        crate::nav_map::server::refresh_grid(world, grid);
    }
    let focus_device = world
        .get::<AtmosAlertsComputer>(console)
        .and_then(|c| c.focus_device);
    let focus = focus_alarm_data(world, console, focus_device, grid);
    let state = AtmosAlertsComputerState {
        air_alarms,
        fire_alarms,
        focus,
    };
    world.set_ui_state(console, ATMOS_ALERTS_UI_KEY, &state);
}

/// Раз в секунду: тревоги, экран, окно (`Update`).
pub(super) fn update(world: &mut World) {
    let frame_time = world
        .get_resource::<GameTime>()
        .map_or(0.0, GameTime::frame_time);
    {
        let mut timer = world.get_resource_or_insert_with(UpdateTimer::default);
        timer.0 += frame_time;
        if timer.0 < UPDATE_TIME {
            return;
        }
        timer.0 -= UPDATE_TIME;
    }
    let consoles: Vec<(Entity, Entity)> = world
        .query::<(Entity, &AtmosAlertsComputer, &Transform)>()
        .iter(world)
        .filter_map(|(e, _, xform)| Some((e, xform.grid()?)))
        .collect();
    let mut air_by_grid: BTreeMap<Entity, Vec<AtmosAlertsComputerEntry>> = BTreeMap::new();
    let mut fire_by_grid: BTreeMap<Entity, Vec<AtmosAlertsComputerEntry>> = BTreeMap::new();
    for (console, grid) in consoles {
        if let std::collections::btree_map::Entry::Vacant(slot) = air_by_grid.entry(grid) {
            slot.insert(alarm_state_data(
                world,
                grid,
                AtmosAlertsComputerGroup::AirAlarm,
            ));
        }
        if let std::collections::btree_map::Entry::Vacant(slot) = fire_by_grid.entry(grid) {
            slot.insert(alarm_state_data(
                world,
                grid,
                AtmosAlertsComputerGroup::FireAlarm,
            ));
        }
        let air = air_by_grid[&grid].clone();
        let fire = fire_by_grid[&grid].clone();
        let silenced = world
            .get::<AtmosAlertsComputer>(console)
            .map(|c| c.silenced_devices.clone())
            .unwrap_or_default();
        let highest = air
            .iter()
            .chain(&fire)
            .filter(|e| !silenced.contains(&e.net_entity))
            .map(|e| e.alarm_state)
            .fold(AtmosAlarmType::Invalid, AtmosAlarmType::max);
        if world.get::<astrocore_net::Appearance>(console).is_some() {
            world.set_appearance(console, SCREEN_VISUALS, highest as i64);
        }
        update_ui_state(world, console, air, fire, grid);
    }
}

fn on_message(world: &mut World, console: Entity, message: &AtmosAlertsComputerMessage) {
    let Some(mut comp) = world.get_mut::<AtmosAlertsComputer>(console) else {
        return;
    };
    match message {
        AtmosAlertsComputerMessage::FocusChange(device) => comp.focus_device = *device,
        AtmosAlertsComputerMessage::DeviceSilenced { device, silence } => {
            if *silence {
                comp.silenced_devices.insert(*device);
            } else {
                comp.silenced_devices.remove(device);
            }
        }
    }
}

pub(super) fn install(world: &mut World) {
    world.init_resource::<UpdateTimer>();
    world.subscribe::<AtmosAlertsComputer, ComponentInit>(|world, console, _| {
        initialize_console(world, console);
    });
    world.subscribe::<AtmosAlertsComputer, EntParentChanged>(|world, console, _| {
        initialize_console(world, console);
    });
    world.subscribe::<AtmosAlertsComputer, BoundUiMessage<AtmosAlertsComputerMessage>>(
        |world, console, event| {
            if event.key != ATMOS_ALERTS_UI_KEY {
                return;
            }
            let message = event.message.clone();
            on_message(world, console, &message);
        },
    );
    world.subscribe_broadcast::<astrocore_physics::GridSplit>(|world, event| {
        let mut grids = event.new_grids.clone();
        if !grids.contains(&event.grid) {
            grids.push(event.grid);
        }
        let consoles: Vec<Entity> = world
            .query::<(Entity, &AtmosAlertsComputer, &Transform)>()
            .iter(world)
            .filter(|(_, _, xform)| xform.grid().is_some_and(|g| grids.contains(&g)))
            .map(|(e, _, _)| e)
            .collect();
        for console in consoles {
            initialize_console(world, console);
        }
    });
    world.subscribe::<AtmosAlertsDevice, AnchorStateChanged>(|world, device, event| {
        let anchored = event.anchored;
        on_device_addition_or_removal(world, device, anchored, false);
    });
    world.subscribe::<AtmosAlertsDevice, EntityTerminating>(|world, device, _| {
        on_device_addition_or_removal(world, device, false, true);
    });
}
