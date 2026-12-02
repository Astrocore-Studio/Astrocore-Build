//! Консоль мониторинга атмосферы на сервере: карта труб грида чанками 4×4 клетки (по
//! подсети — сеть, слой и цвет трубы — четыре бита направлений на клетку), устройства с
//! отметками на карте (закреплённые, с направлением, сетью, цветом и слоем трубы);
//! консоль берёт их при появлении, закреплении, смене родителя и расколе грида; смена
//! цвета и удаление устройства перестраивают его клетку; раз в секунду открытое окно
//! получает показания датчиков труб грида (без питания — только «нет питания»; доли
//! газов, температура при наличии газа, давление, моли), подпись — этикетка или имя и
//! адрес. Образец — `AtmosMonitoringConsoleSystem` SS14 @ 2f4a2aad.
//!
//! Как в SS14: удаляемые сущности на карту не попадают; первый узел трубы — первый по
//! порядку узлов.
//! Отличия: сеть трубы — номер группы узлов, а группы у нас пересобираются целиком, поэтому
//! после пересборки (`NodeGroupsRebuilt`) карты труб гридов строятся заново целиком;
//! узлы сущности упорядочены по имени.

use std::collections::{BTreeMap, HashMap};

use astrocore_ecs::{
    ComponentInit, EntityTerminating, EventWorldExt, GameTick, GameTime, LifeStage, MetaData,
};
use astrocore_loc::EntityNameWorldExt;
use astrocore_map::{AnchorStateChanged, EntParentChanged, MapGrid, Transform, TransformWorldExt};
use astrocore_net::NetEntity;
use astrocore_ui::{UiWorldExt, UserInterface};
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;

use super::components::{
    ATMOS_MONITORING_UI_KEY, AtmosDeviceNavMapData, AtmosMonitoringConsole,
    AtmosMonitoringConsoleDevice, AtmosMonitoringConsoleEntry, AtmosMonitoringConsoleState,
    AtmosMonitoringConsoleSubnet, AtmosPipeChunk, GasPipeSensor, PIPE_CHUNK_SIZE,
};
use crate::atmos::gas::GAS_NAMES;
use crate::nav_map::NavMap;
use crate::node_container::{NodeContainer, NodeGroups, PipeInfo, current_pipe, node_info};
use crate::pipe_color::{AtmosPipeColor, AtmosPipeColorChanged, pipe_color};

/// Раз во столько секунд (`UpdateTime`).
pub const UPDATE_TIME: f32 = 1.0;
/// Направлений на клетку (`NavMapSystem.Directions`).
const DIRECTIONS: i32 = 4;
/// Все направления (`AllDirMask`).
const ALL_DIR_MASK: u64 = 0b1111;

#[derive(Resource, Debug)]
struct UpdateTimer(f32);

impl Default for UpdateTimer {
    fn default() -> Self {
        Self(UPDATE_TIME)
    }
}

/// Карты труб гридов (`_gridAtmosPipeChunks`) и поколение групп узлов, по которому они
/// построены.
#[derive(Resource, Debug, Default)]
struct GridPipeChunks {
    grids: HashMap<Entity, BTreeMap<(i32, i32), AtmosPipeChunk>>,
    generation: u64,
}

/// Номер слоя трубы (`AtmosPipeLayer`): основной 0, второй 1, третий 2.
pub fn pipe_layer_index(layer: &str) -> u8 {
    match layer {
        "Secondary" | "1" => 1,
        "Tertiary" | "2" => 2,
        _ => 0,
    }
}

fn now(world: &World) -> GameTick {
    world
        .get_resource::<GameTime>()
        .map_or(GameTick::ZERO, |t| t.tick)
}

fn terminating(world: &World, entity: Entity) -> bool {
    world
        .get::<MetaData>(entity)
        .is_some_and(|m| m.stage >= LifeStage::Terminating)
}

fn grid_of(world: &World, entity: Entity) -> Option<Entity> {
    world.get::<Transform>(entity)?.grid()
}

fn anchored(world: &World, entity: Entity) -> bool {
    world
        .get::<Transform>(entity)
        .is_some_and(Transform::anchored)
}

fn grid_position(world: &World, entity: Entity, grid: Entity) -> Option<(f32, f32)> {
    let at = world.world_transform(entity)?;
    let local = world.world_transform(grid)?.to_local(at.position);
    Some((local.x, local.y))
}

fn tile_of(world: &World, entity: Entity, grid: Entity) -> Option<(i32, i32)> {
    let (x, y) = grid_position(world, entity, grid)?;
    Some((x.floor() as i32, y.floor() as i32))
}

fn chunk_of(tile: (i32, i32)) -> ((i32, i32), usize) {
    let origin = (
        tile.0.div_euclid(PIPE_CHUNK_SIZE),
        tile.1.div_euclid(PIPE_CHUNK_SIZE),
    );
    let relative = (
        tile.0.rem_euclid(PIPE_CHUNK_SIZE),
        tile.1.rem_euclid(PIPE_CHUNK_SIZE),
    );
    (origin, (relative.0 * PIPE_CHUNK_SIZE + relative.1) as usize)
}

/// Узлы труб сущности: имя и данные трубы.
fn pipe_nodes(world: &World, entity: Entity) -> Vec<(String, PipeInfo)> {
    let Some(container) = world.get::<NodeContainer>(entity) else {
        return Vec::new();
    };
    container
        .nodes
        .iter()
        .filter_map(|(name, node)| Some((name.clone(), node_info(node)?.pipe?)))
        .collect()
}

/// Сеть узла трубы (`GetPipeNodeNetId`): номер группы, без группы — −1.
fn pipe_net_id(world: &World, entity: Entity, node: &str) -> i32 {
    world
        .get_resource::<NodeGroups>()
        .and_then(|g| g.group_of(entity, node))
        .map_or(-1, |g| g as i32)
}

/// Первый узел трубы и его сеть (`TryGettingFirstPipeNode`).
fn first_pipe_node(world: &World, entity: Entity) -> Option<(String, i32)> {
    let (name, _) = pipe_nodes(world, entity).into_iter().next()?;
    let net = pipe_net_id(world, entity, &name);
    Some((name, net))
}

/// Трубы сущности в чанк (`UpdateAtmosPipeChunk`).
fn update_atmos_pipe_chunk(
    world: &World,
    entity: Entity,
    tile_index: usize,
    chunk: &mut AtmosPipeChunk,
    show_absent_connections: bool,
) {
    if terminating(world, entity) {
        return;
    }
    let color = pipe_color(world, entity).to_bytes();
    let Some(container) = world.get::<NodeContainer>(entity) else {
        return;
    };
    for (name, node) in &container.nodes {
        let Some(info) = node_info(node) else {
            continue;
        };
        let Some(pipe) = info.pipe.clone() else {
            continue;
        };
        if !show_absent_connections
            && !crate::node_container::reachable(world, entity, name, &info)
                .iter()
                .any(|(owner, _)| *owner != entity)
        {
            continue;
        }
        let (directions, layer) = current_pipe(world, entity, &pipe);
        let subnet = AtmosMonitoringConsoleSubnet {
            net_id: pipe_net_id(world, entity, name),
            pipe_layer: pipe_layer_index(&layer),
            color,
        };
        let data = chunk.atmos_pipe_data.entry(subnet).or_insert(0);
        *data |= u64::from(directions) << (tile_index as i32 * DIRECTIONS);
    }
}

fn consoles_on(world: &mut World, grid: Entity) -> Vec<Entity> {
    world
        .query::<(Entity, &AtmosMonitoringConsole, &Transform)>()
        .iter(world)
        .filter(|(_, _, xform)| xform.grid() == Some(grid))
        .map(|(e, _, _)| e)
        .collect()
}

fn give_consoles(world: &mut World, grid: Entity, chunks: &BTreeMap<(i32, i32), AtmosPipeChunk>) {
    for console in consoles_on(world, grid) {
        if let Some(mut comp) = world.get_mut::<AtmosMonitoringConsole>(console) {
            comp.atmos_pipe_chunks = chunks.clone();
        }
    }
}

/// Карта труб грида заново (`RebuildAtmosPipeGrid`).
fn rebuild_atmos_pipe_grid(world: &mut World, grid: Entity) {
    let pipes: Vec<Entity> = world
        .query::<(Entity, &AtmosPipeColor, &NodeContainer)>()
        .iter(world)
        .map(|(e, _, _)| e)
        .collect();
    let mut all: BTreeMap<(i32, i32), AtmosPipeChunk> = BTreeMap::new();
    let tick = now(world);
    for pipe in pipes {
        if grid_of(world, pipe) != Some(grid) || !anchored(world, pipe) {
            continue;
        }
        let Some(tile) = tile_of(world, pipe, grid) else {
            continue;
        };
        let (origin, index) = chunk_of(tile);
        let chunk = all.entry(origin).or_insert_with(|| AtmosPipeChunk {
            origin,
            atmos_pipe_data: BTreeMap::new(),
            last_update: tick,
        });
        update_atmos_pipe_chunk(world, pipe, index, chunk, true);
    }
    world
        .get_resource_or_insert_with(GridPipeChunks::default)
        .grids
        .insert(grid, all.clone());
    give_consoles(world, grid, &all);
}

/// Клетка карты труб заново (`RebuildSingleTileOfPipeNetwork`).
fn rebuild_single_tile(world: &mut World, grid: Entity, tile: (i32, i32)) {
    let mut all = world
        .get_resource::<GridPipeChunks>()
        .and_then(|c| c.grids.get(&grid).cloned())
        .unwrap_or_default();
    let (origin, index) = chunk_of(tile);
    let mut chunk = all.remove(&origin).unwrap_or(AtmosPipeChunk {
        origin,
        atmos_pipe_data: BTreeMap::new(),
        last_update: GameTick::ZERO,
    });
    let mask = ALL_DIR_MASK << (index as i32 * DIRECTIONS);
    for data in chunk.atmos_pipe_data.values_mut() {
        *data &= !mask;
    }
    let anchored: Vec<Entity> = world
        .query::<(Entity, &AtmosPipeColor, &NodeContainer, &Transform)>()
        .iter(world)
        .filter(|(_, _, _, xform)| xform.grid() == Some(grid) && xform.anchored())
        .map(|(e, _, _, _)| e)
        .collect();
    for entity in anchored {
        if tile_of(world, entity, grid) != Some(tile) {
            continue;
        }
        let show = world
            .get::<AtmosMonitoringConsoleDevice>(entity)
            .is_none_or(|d| d.show_absent_connections);
        update_atmos_pipe_chunk(world, entity, index, &mut chunk, show);
    }
    chunk.last_update = now(world);
    all.insert(origin, chunk);
    world
        .get_resource_or_insert_with(GridPipeChunks::default)
        .grids
        .insert(grid, all.clone());
    give_consoles(world, grid, &all);
}

/// Устройство на карте консоли (`TryGetAtmosDeviceNavMapData`).
fn device_nav_map_data(
    world: &World,
    device: Entity,
    grid: Entity,
) -> Option<AtmosDeviceNavMapData> {
    let blip = world
        .get::<AtmosMonitoringConsoleDevice>(device)?
        .nav_map_blip
        .clone()?;
    if grid_of(world, device) != Some(grid) || !anchored(world, device) {
        return None;
    }
    let direction = world
        .get::<Transform>(device)
        .map_or(0, |t| t.local_rotation().cardinal_direction() as u8);
    let net_id = first_pipe_node(world, device).map_or(-1, |(_, net)| net);
    let layer = world
        .get::<crate::node_container::AtmosPipeLayers>(device)
        .and_then(|l| l.pipe_layer.clone())
        .map_or(0, |l| pipe_layer_index(&l));
    Some(AtmosDeviceNavMapData {
        position: grid_position(world, device, grid)?,
        net_id,
        nav_map_blip: blip,
        direction,
        pipe_color: pipe_color(world, device).to_bytes(),
        pipe_layer: layer,
    })
}

/// Устройства грида (`GetAllAtmosDeviceNavMapData`).
fn all_device_nav_map_data(
    world: &mut World,
    grid: Entity,
) -> BTreeMap<u64, AtmosDeviceNavMapData> {
    let devices: Vec<Entity> = world
        .query::<(Entity, &AtmosMonitoringConsoleDevice)>()
        .iter(world)
        .map(|(e, _)| e)
        .collect();
    devices
        .into_iter()
        .filter_map(|d| Some((d.to_bits(), device_nav_map_data(world, d, grid)?)))
        .collect()
}

/// Собрать консоль (`InitializeAtmosMonitoringConsole`).
fn initialize_console(world: &mut World, console: Entity) {
    let Some(grid) = grid_of(world, console) else {
        return;
    };
    if world.get::<MapGrid>(grid).is_none() {
        return;
    }
    let devices = all_device_nav_map_data(world, grid);
    if let Some(mut comp) = world.get_mut::<AtmosMonitoringConsole>(console) {
        comp.atmos_devices = devices;
    }
    let chunks = world
        .get_resource::<GridPipeChunks>()
        .and_then(|c| c.grids.get(&grid).cloned());
    match chunks {
        None => rebuild_atmos_pipe_grid(world, grid),
        Some(chunks) => {
            if let Some(mut comp) = world.get_mut::<AtmosMonitoringConsole>(console) {
                comp.atmos_pipe_chunks = chunks;
            }
        }
    }
}

/// Перестроить клетку устройства и его отметку (`InitializeAtmosMonitoringDevice`).
fn initialize_device(world: &mut World, device: Entity) {
    let grid = grid_of(world, device);
    if let Some(grid) = grid
        && world.get::<MapGrid>(grid).is_some()
        && let Some(tile) = tile_of(world, device, grid)
    {
        rebuild_single_tile(world, grid, tile);
    }
    if world
        .get::<AtmosMonitoringConsoleDevice>(device)
        .is_none_or(|d| d.nav_map_blip.is_none())
    {
        return;
    }
    let consoles: Vec<(Entity, Option<Entity>)> = world
        .query::<(Entity, &AtmosMonitoringConsole, &Transform)>()
        .iter(world)
        .map(|(e, _, xform)| (e, xform.grid()))
        .collect();
    for (console, console_grid) in consoles {
        let data = grid
            .filter(|g| Some(*g) == console_grid)
            .and_then(|g| device_nav_map_data(world, device, g));
        if let Some(mut comp) = world.get_mut::<AtmosMonitoringConsole>(console) {
            comp.atmos_devices.remove(&device.to_bits());
            if let Some(data) = data {
                comp.atmos_devices.insert(device.to_bits(), data);
            }
        }
    }
}

/// Устройство удаляется (`ShutDownAtmosMonitoringEntity`).
fn shut_down_device(world: &mut World, device: Entity) {
    if let Some(grid) = grid_of(world, device)
        && world.get::<MapGrid>(grid).is_some()
        && let Some(tile) = tile_of(world, device, grid)
    {
        rebuild_single_tile(world, grid, tile);
    }
    if world
        .get::<AtmosMonitoringConsoleDevice>(device)
        .is_none_or(|d| d.nav_map_blip.is_none())
    {
        return;
    }
    let consoles: Vec<Entity> = world
        .query::<(Entity, &AtmosMonitoringConsole)>()
        .iter(world)
        .map(|(e, _)| e)
        .collect();
    for console in consoles {
        if let Some(mut comp) = world.get_mut::<AtmosMonitoringConsole>(console)
            && comp.atmos_devices.contains_key(&device.to_bits())
        {
            comp.atmos_devices.remove(&device.to_bits());
        }
    }
}

/// Строка датчика (`CreateAtmosMonitoringConsoleEntry`).
fn create_entry(
    world: &World,
    sensor: Entity,
    grid: Entity,
) -> Option<AtmosMonitoringConsoleEntry> {
    let net_entity = *world.get::<NetEntity>(sensor)?;
    let (node, net_id) = first_pipe_node(world, sensor)?;
    let color = pipe_color(world, sensor).to_bytes();
    let mut name = world.entity_name(sensor);
    let mut address = String::new();
    match world
        .get::<crate::labels::Label>(sensor)
        .and_then(|l| l.current_label.clone())
    {
        Some(label) => name = label,
        None => {
            if world
                .get::<crate::device_network::DeviceNetwork>(sensor)
                .is_some()
            {
                address = crate::device_network::address_of(world, sensor);
            }
        }
    }
    let position = grid_position(world, sensor, grid)?;
    let mut entry = AtmosMonitoringConsoleEntry {
        net_entity,
        position,
        net_id,
        entity_name: name,
        address,
        temperature: 0.0,
        pressure: 0.0,
        total_mol: 0.0,
        gas_data: BTreeMap::new(),
        color,
        is_powered: true,
    };
    if !crate::power::is_powered(world, sensor) {
        entry.is_powered = false;
        return Some(entry);
    }
    let air = crate::pipes::pipe_air(world, sensor, &node)?;
    let total = air.total_moles();
    let present = total > 0.0;
    if present {
        for (name, moles) in GAS_NAMES.iter().zip(air.moles) {
            if moles > 0.0 {
                entry.gas_data.insert((*name).to_owned(), moles / total);
            }
        }
    }
    entry.temperature = if present { air.temperature() } else { 0.0 };
    entry.pressure = air.pressure();
    entry.total_mol = total;
    Some(entry)
}

#[cfg(test)]
pub(super) fn create_entry_for_test(
    world: &World,
    sensor: Entity,
    grid: Entity,
) -> Option<AtmosMonitoringConsoleEntry> {
    create_entry(world, sensor, grid)
}

/// Состояние окна, если оно открыто (`UpdateUIState`).
fn update_ui_state(world: &mut World, console: Entity, grid: Entity) {
    let open = world
        .get::<UserInterface>(console)
        .is_some_and(|ui| !ui.actors(ATMOS_MONITORING_UI_KEY).is_empty());
    if !open || world.get::<MapGrid>(grid).is_none() {
        return;
    }
    if world
        .get::<crate::atmos::grid::GridAtmosphere>(grid)
        .is_none()
    {
        return;
    }
    if world.get::<NavMap>(grid).is_none() {
        crate::nav_map::server::refresh_grid(world, grid);
    }
    let sensors: Vec<Entity> = world
        .query::<(Entity, &GasPipeSensor)>()
        .iter(world)
        .map(|(e, _)| e)
        .collect();
    let atmos_networks = sensors
        .into_iter()
        .filter(|s| grid_of(world, *s) == Some(grid) && anchored(world, *s))
        .filter_map(|s| create_entry(world, s, grid))
        .collect();
    world.set_ui_state(
        console,
        ATMOS_MONITORING_UI_KEY,
        &AtmosMonitoringConsoleState { atmos_networks },
    );
}

/// Раз в секунду — окна; после пересборки групп узлов — карты труб (`Update`).
pub(super) fn update(world: &mut World) {
    let generation = world
        .get_resource::<NodeGroups>()
        .map_or(0, |g| g.generation);
    let known = world
        .get_resource_or_insert_with(GridPipeChunks::default)
        .generation;
    if generation != known {
        world.resource_mut::<GridPipeChunks>().generation = generation;
        let grids: Vec<Entity> = world
            .resource::<GridPipeChunks>()
            .grids
            .keys()
            .copied()
            .collect();
        for grid in grids {
            if world.get::<MapGrid>(grid).is_some() {
                rebuild_atmos_pipe_grid(world, grid);
            }
        }
        let consoles: Vec<Entity> = world
            .query::<(Entity, &AtmosMonitoringConsole)>()
            .iter(world)
            .map(|(e, _)| e)
            .collect();
        for console in consoles {
            if let Some(grid) = grid_of(world, console) {
                let devices = all_device_nav_map_data(world, grid);
                if let Some(mut comp) = world.get_mut::<AtmosMonitoringConsole>(console) {
                    comp.atmos_devices = devices;
                }
            }
        }
    }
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
        .query::<(Entity, &AtmosMonitoringConsole, &Transform)>()
        .iter(world)
        .filter_map(|(e, _, xform)| Some((e, xform.grid()?)))
        .collect();
    for (console, grid) in consoles {
        update_ui_state(world, console, grid);
    }
}

/// Пометить чанки консоли изменёнными: клиент получит их все (`ForceFullUpdate`).
fn force_full_update(world: &mut World, console: Entity) {
    let tick = now(world);
    if let Some(mut comp) = world.get_mut::<AtmosMonitoringConsole>(console) {
        for chunk in comp.atmos_pipe_chunks.values_mut() {
            chunk.last_update = tick;
        }
    }
}

pub(super) fn install(world: &mut World) {
    world.init_resource::<UpdateTimer>();
    world.init_resource::<GridPipeChunks>();
    world.subscribe::<AtmosMonitoringConsole, ComponentInit>(|world, console, _| {
        initialize_console(world, console);
    });
    world.subscribe::<AtmosMonitoringConsole, AnchorStateChanged>(|world, console, _| {
        initialize_console(world, console);
    });
    world.subscribe::<AtmosMonitoringConsole, EntParentChanged>(|world, console, _| {
        initialize_console(world, console);
        force_full_update(world, console);
    });
    world.subscribe::<AtmosMonitoringConsoleDevice, AtmosPipeColorChanged>(|world, device, _| {
        initialize_device(world, device);
    });
    world.subscribe::<AtmosMonitoringConsoleDevice, EntityTerminating>(|world, device, _| {
        shut_down_device(world, device);
    });
    world.subscribe_broadcast::<astrocore_physics::GridSplit>(|world, event| {
        let mut grids = event.new_grids.clone();
        if !grids.contains(&event.grid) {
            grids.push(event.grid);
        }
        for grid in &grids {
            if world.get::<MapGrid>(*grid).is_some() {
                rebuild_atmos_pipe_grid(world, *grid);
            }
        }
        let consoles: Vec<Entity> = world
            .query::<(Entity, &AtmosMonitoringConsole, &Transform)>()
            .iter(world)
            .filter(|(_, _, xform)| xform.grid().is_some_and(|g| grids.contains(&g)))
            .map(|(e, _, _)| e)
            .collect();
        for console in consoles {
            initialize_console(world, console);
        }
    });
    world.subscribe::<MapGrid, EntityTerminating>(|world, grid, _| {
        if let Some(mut chunks) = world.get_resource_mut::<GridPipeChunks>() {
            chunks.grids.remove(&grid);
        }
    });
}
