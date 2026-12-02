//! Консоль мониторинга энергосети на сервере: устройства грида консоли (имя, место,
//! группа, значок; одинаковые устройства одной сети — набор под главным устройством
//! «имя ×N»), кабели грида чанками 5×5 по видам, сеть выбранного устройства; раз в
//! секунду открытое окно получает суммы источников, расхода аккумуляторов и нагрузки,
//! устройства выбранной группы (мощность, заряд) и источники и нагрузки выбранного
//! устройства с долей, которая приходится на него; потребитель больше 100 кВт ставит
//! флаг «потребитель-нарушитель». Образец — `PowerMonitoringConsoleSystem`
//! SS14 @ 2f4a2aad.
//!
//! Как в SS14: устройство без сети узла становится главным своего набора, а дети уходят к
//! первому ребёнку; сеть АПЦ — не сеть питания, у неё нет источников и нагрузок.
//! Отличия: пересборка групп узлов (`NodeGroupsRebuilt`) — одна на весь мир, после неё
//! наборы назначаются заново всем устройствам.
//! Нет пока: флага сбоев сети от события `PowerGridCheck` (вместе с событием).

use std::collections::{BTreeMap, HashMap};

use astrocore_ecs::{ComponentInit, EventWorldExt, GameTime};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::{AnchorStateChanged, EntParentChanged, MapGrid, Transform, TransformWorldExt};
use astrocore_net::{NetEntities, NetEntity};
use astrocore_ui::{BoundUiMessage, BoundUiOpened, UiWorldExt, UserInterface};
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;

use super::components::{
    CABLE_CHUNK_SIZE, POWER_MONITORING_UI_KEY, PowerCableChunk, PowerMonitoringCableNetworks,
    PowerMonitoringConsole, PowerMonitoringConsoleEntry, PowerMonitoringConsoleGroup,
    PowerMonitoringConsoleMessage, PowerMonitoringConsoleState, PowerMonitoringDevice,
    PowerMonitoringDeviceMetaData, ROGUE_POWER_CONSUMER, cable_flag, cable_type_index,
};
use crate::cables::Cable;
use crate::node_container::{NodeContainer, NodeGroups, NodeKind, node_info};
use crate::power::{
    BatteryCharger, BatteryDischarger, PowerConsumer, PowerNetworkBattery, PowerSupplier,
};

/// Раз во столько секунд (`UpdateTime`).
pub const UPDATE_TIME: f32 = 1.0;
/// Порог потребителя-нарушителя, Вт (`RoguePowerConsumerThreshold`).
pub const ROGUE_POWER_CONSUMER_THRESHOLD: f32 = 100_000.0;

#[derive(Resource, Debug)]
struct UpdateTimer(f32);

impl Default for UpdateTimer {
    fn default() -> Self {
        Self(UPDATE_TIME)
    }
}

/// Кабели гридов (`_gridPowerCableChunks`) и поколение групп узлов.
#[derive(Resource, Debug, Default)]
struct GridCableChunks {
    grids: HashMap<Entity, BTreeMap<(i32, i32), PowerCableChunk>>,
    generation: u64,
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

fn tile_chunk(world: &World, entity: Entity, grid: Entity) -> Option<((i32, i32), i32)> {
    let (x, y) = grid_position(world, entity, grid)?;
    let tile = (x.floor() as i32, y.floor() as i32);
    let origin = (
        tile.0.div_euclid(CABLE_CHUNK_SIZE),
        tile.1.div_euclid(CABLE_CHUNK_SIZE),
    );
    let relative = (
        tile.0.rem_euclid(CABLE_CHUNK_SIZE),
        tile.1.rem_euclid(CABLE_CHUNK_SIZE),
    );
    Some((origin, cable_flag(relative)))
}

fn net_entity(world: &World, entity: Entity) -> Option<NetEntity> {
    world.get::<NetEntity>(entity).copied()
}

fn prototype_name(world: &World, entity: Entity) -> String {
    world
        .get::<astrocore_ecs::MetaData>(entity)
        .and_then(|m| m.prototype.clone())
        .and_then(|id| {
            world
                .get_resource::<astrocore_loc::EntityNames>()?
                .get(&id)?
                .name
                .clone()
        })
        .unwrap_or_else(|| world.entity_name(entity))
}

/// Имя набора «имя ×N» (`power-monitoring-window-object-array`).
fn collection_name(world: &World, master: Entity, count: usize) -> String {
    let name = prototype_name(world, master);
    crate::examine::loc(
        world,
        "power-monitoring-window-object-array",
        &[
            ("name", LocArg::from(name)),
            ("count", LocArg::from(count as i64)),
        ],
    )
}

// Сети.

/// Группа узла сущности.
fn node_group(world: &World, entity: Entity, node: &str) -> Option<usize> {
    world.get_resource::<NodeGroups>()?.group_of(entity, node)
}

/// Сеть питания (`PowerNet`): группа высокого или среднего напряжения.
fn is_power_net(world: &World, group: usize) -> bool {
    world
        .get_resource::<NodeGroups>()
        .and_then(|g| g.groups.get(group))
        .is_some_and(|g| g.kind == "HVPower" || g.kind == "MVPower")
}

/// Участники сети (`PowerNet.Suppliers`, `Dischargers`, `Consumers`, `Chargers`).
struct NetMembers {
    suppliers: Vec<Entity>,
    dischargers: Vec<Entity>,
    consumers: Vec<Entity>,
    chargers: Vec<Entity>,
}

fn net_members(world: &mut World, group: usize) -> NetMembers {
    let Some(groups) = world.remove_resource::<NodeGroups>() else {
        return NetMembers {
            suppliers: Vec::new(),
            dischargers: Vec::new(),
            consumers: Vec::new(),
            chargers: Vec::new(),
        };
    };
    let suppliers = world
        .query::<(Entity, &PowerSupplier)>()
        .iter(world)
        .filter(|(e, s)| {
            crate::power::net_of(world, &groups, *e, s.voltage, s.node.as_deref()) == Some(group)
        })
        .map(|(e, _)| e)
        .collect();
    let dischargers = world
        .query::<(Entity, &BatteryDischarger)>()
        .iter(world)
        .filter(|(e, d)| {
            crate::power::net_of(world, &groups, *e, d.voltage, d.node.as_deref()) == Some(group)
        })
        .map(|(e, _)| e)
        .collect();
    let consumers = world
        .query::<(Entity, &PowerConsumer)>()
        .iter(world)
        .filter(|(e, c)| {
            crate::power::net_of(world, &groups, *e, c.voltage, c.node.as_deref()) == Some(group)
        })
        .map(|(e, _)| e)
        .collect();
    let chargers = world
        .query::<(Entity, &BatteryCharger)>()
        .iter(world)
        .filter(|(e, c)| {
            crate::power::net_of(world, &groups, *e, c.voltage, c.node.as_deref()) == Some(group)
        })
        .map(|(e, _)| e)
        .collect();
    world.insert_resource(groups);
    NetMembers {
        suppliers,
        dischargers,
        consumers,
        chargers,
    }
}

/// Уровень заряда (`GetBatteryLevel`).
fn battery_level(world: &World, entity: Entity) -> Option<f32> {
    let battery = world.get::<crate::power::Battery>(entity)?;
    let max = if battery.max_charge == 0.0 {
        1.0
    } else {
        battery.max_charge
    };
    Some(crate::battery::charge(world, entity) / max)
}

fn network_battery(world: &World, entity: Entity) -> Option<&PowerNetworkBattery> {
    world.get::<PowerNetworkBattery>(entity)
}

fn device(world: &World, entity: Entity) -> Option<&PowerMonitoringDevice> {
    world.get::<PowerMonitoringDevice>(entity)
}

fn is_master(world: &World, entity: Entity) -> bool {
    device(world, entity).is_some_and(|d| d.collection_master == Some(entity))
}

/// Главное устройство, которое показывается вместо ребёнка набора.
fn shown_entity(world: &World, entity: Entity) -> Entity {
    match device(world, entity) {
        Some(d) if d.in_collection() && d.collection_master != Some(entity) => {
            d.collection_master.unwrap_or(entity)
        }
        _ => entity,
    }
}

// Показатели.

#[derive(Debug, Clone, Copy, Default)]
struct PowerStats {
    power_value: f64,
    power_supplied: f64,
    power_usage: f64,
    battery_usage: f64,
    battery_level: Option<f32>,
}

/// Показатели устройства (`GetPowerStats`).
fn power_stats(world: &World, entity: Entity) -> PowerStats {
    let mut stats = PowerStats::default();
    let Some(comp) = device(world, entity) else {
        return stats;
    };
    match comp.group {
        PowerMonitoringConsoleGroup::Generator => {
            if let Some(supplier) = world.get::<PowerSupplier>(entity) {
                stats.power_value = f64::from(supplier.current_supply);
                stats.power_supplied += stats.power_value;
            } else if world.get::<BatteryDischarger>(entity).is_some()
                && let Some(battery) = network_battery(world, entity)
            {
                stats.power_value = f64::from(battery.current_supply);
                stats.power_supplied += stats.power_value;
                stats.battery_level = battery_level(world, entity);
            }
        }
        PowerMonitoringConsoleGroup::SMES
        | PowerMonitoringConsoleGroup::Substation
        | PowerMonitoringConsoleGroup::APC => {
            if let Some(battery) = network_battery(world, entity) {
                stats.battery_level = battery_level(world, entity);
                stats.power_value = f64::from(battery.current_supply);
                stats.power_usage +=
                    f64::from((battery.current_receiving - battery.current_supply).max(0.0));
                stats.battery_usage +=
                    f64::from((battery.current_supply - battery.current_receiving).max(0.0));
                if comp.group == PowerMonitoringConsoleGroup::APC && battery.enabled {
                    stats.power_usage += f64::from(battery.loading_network_demand);
                }
            }
        }
        PowerMonitoringConsoleGroup::Consumer => {}
    }
    if comp.in_collection() && comp.collection_master == Some(entity) {
        for &child in &comp.child_devices {
            if child == entity {
                continue;
            }
            if is_master(world, child)
                && device(world, child).is_some_and(|d| d.child_devices.contains(&entity))
            {
                continue;
            }
            let child_stats = power_stats(world, child);
            stats.power_value += child_stats.power_value;
            stats.power_supplied += child_stats.power_supplied;
            stats.power_usage += child_stats.power_usage;
            stats.battery_usage += child_stats.battery_usage;
        }
    }
    stats
}

fn add_indexed(
    world: &World,
    indexed: &mut BTreeMap<Entity, PowerMonitoringConsoleEntry>,
    entity: Entity,
    value: f32,
) {
    let Some(comp) = device(world, entity) else {
        return;
    };
    let group = comp.group;
    let shown = shown_entity(world, entity);
    if let Some(entry) = indexed.get_mut(&shown) {
        entry.power_value += f64::from(value);
        return;
    }
    let Some(net) = net_entity(world, shown) else {
        return;
    };
    indexed.insert(
        shown,
        PowerMonitoringConsoleEntry {
            net_entity: net,
            group,
            power_value: f64::from(value),
            battery_level: battery_level(world, shown),
        },
    );
}

fn close_to_zero(value: f32) -> bool {
    value.abs() < 1e-7
}

/// Источники сети узла (`GetSourcesForNode`).
fn sources_for_node(
    world: &mut World,
    uid: Entity,
    group: Option<usize>,
) -> Vec<PowerMonitoringConsoleEntry> {
    let Some(group) = group.filter(|g| is_power_net(world, *g)) else {
        return Vec::new();
    };
    let members = net_members(world, group);
    let mut indexed = BTreeMap::new();
    let mut supply = 0.0f32;
    let mut demand = 0.0f32;
    for &ent in &members.suppliers {
        if ent == uid {
            continue;
        }
        let current = world
            .get::<PowerSupplier>(ent)
            .map_or(0.0, |s| s.current_supply);
        supply += current;
        add_indexed(world, &mut indexed, ent, current);
    }
    for &ent in &members.dischargers {
        if ent == uid {
            continue;
        }
        let Some(current) = network_battery(world, ent).map(|b| b.current_supply) else {
            continue;
        };
        supply += current;
        add_indexed(world, &mut indexed, ent, current);
    }
    let mut sources: Vec<PowerMonitoringConsoleEntry> = indexed.into_values().collect();
    for &ent in &members.consumers {
        demand += world
            .get::<PowerConsumer>(ent)
            .map_or(0.0, |c| c.received_power);
    }
    for &ent in &members.chargers {
        if let Some(battery) = network_battery(world, ent) {
            demand += battery.current_receiving;
        }
    }
    if close_to_zero(demand) || close_to_zero(supply) {
        return sources;
    }
    let Some(battery) = network_battery(world, uid) else {
        return sources;
    };
    let mut usage = battery.current_receiving;
    if is_master(world, uid)
        && let Some(comp) = device(world, uid)
    {
        for child in &comp.child_devices {
            if let Some(child_battery) = network_battery(world, *child) {
                usage += child_battery.current_receiving;
            }
        }
    }
    let fraction = f64::from((usage / supply).min(1.0) * (supply / demand).min(1.0));
    for entry in &mut sources {
        entry.power_value *= fraction;
    }
    sources
}

/// Нагрузки сети узла (`GetLoadsForNode`).
fn loads_for_node(
    world: &mut World,
    uid: Entity,
    group: Option<usize>,
) -> Vec<PowerMonitoringConsoleEntry> {
    let Some(group) = group.filter(|g| is_power_net(world, *g)) else {
        return Vec::new();
    };
    let members = net_members(world, group);
    let mut indexed = BTreeMap::new();
    let mut demand = 0.0f32;
    for &ent in &members.consumers {
        if ent == uid {
            continue;
        }
        let received = world
            .get::<PowerConsumer>(ent)
            .map_or(0.0, |c| c.received_power);
        demand += received;
        add_indexed(world, &mut indexed, ent, received);
    }
    for &ent in &members.chargers {
        if ent == uid {
            continue;
        }
        let Some(receiving) = network_battery(world, ent).map(|b| b.current_receiving) else {
            continue;
        };
        demand += receiving;
        add_indexed(world, &mut indexed, ent, receiving);
    }
    let mut loads: Vec<PowerMonitoringConsoleEntry> = indexed.into_values().collect();
    if close_to_zero(demand) {
        return loads;
    }
    let supplied_by = |world: &World, e: Entity| {
        network_battery(world, e)
            .map(|b| b.current_supply)
            .or_else(|| world.get::<PowerSupplier>(e).map(|s| s.current_supply))
            .unwrap_or(0.0)
    };
    let mut supplying = supplied_by(world, uid);
    if is_master(world, uid)
        && let Some(comp) = device(world, uid)
    {
        for child in &comp.child_devices {
            supplying += supplied_by(world, *child);
        }
    }
    let fraction = f64::from((supplying / demand).min(1.0));
    for entry in &mut loads {
        entry.power_value *= fraction;
    }
    loads
}

// Наборы.

/// Совпадают ли узлы и их сети (`DevicesHaveMatchingNodes`).
fn matching_nodes(world: &World, a: Entity, b: Entity) -> bool {
    let (Some(na), Some(nb)) = (world.get::<NodeContainer>(a), world.get::<NodeContainer>(b))
    else {
        return false;
    };
    na.nodes.keys().all(|name| {
        nb.nodes.contains_key(name) && node_group(world, a, name) == node_group(world, b, name)
    })
}

fn consoles_on(world: &mut World, grid: Option<Entity>) -> Vec<Entity> {
    world
        .query::<(Entity, &PowerMonitoringConsole, &Transform)>()
        .iter(world)
        .filter(|(_, _, xform)| xform.grid() == grid)
        .map(|(e, _, _)| e)
        .collect()
}

/// Ребёнок набора у консолей (`UpdateCollectionChildMetaData`).
fn update_child_meta(world: &mut World, child: Entity, master: Entity) {
    let grid = grid_of(world, child);
    for console in consoles_on(world, grid) {
        if let Some(mut comp) = world.get_mut::<PowerMonitoringConsole>(console)
            && let Some(meta) = comp.device_meta_data.get_mut(&child.to_bits())
        {
            meta.collection_master = Some(master.to_bits());
        }
    }
}

/// Главное устройство набора у консолей (`UpdateCollectionMasterMetaData`).
fn update_master_meta(world: &mut World, master: Entity, child_count: usize) {
    let grid = grid_of(world, master);
    let name = if child_count > 0 {
        collection_name(world, master, child_count + 1)
    } else {
        world.entity_name(master)
    };
    for console in consoles_on(world, grid) {
        if let Some(mut comp) = world.get_mut::<PowerMonitoringConsole>(console)
            && let Some(meta) = comp.device_meta_data.get_mut(&master.to_bits())
        {
            meta.entity_name = name.clone();
            meta.collection_master = None;
        }
    }
}

/// Сделать устройство главным в наборе (`AssignEntityAsCollectionMaster`).
fn assign_collection_master(world: &mut World, uid: Entity) {
    let Some(comp) = device(world, uid).cloned() else {
        return;
    };
    if world.get::<NodeContainer>(uid).is_none() {
        return;
    }
    let node_name = if comp.source_node.is_empty() {
        comp.load_node.clone()
    } else {
        comp.source_node.clone()
    };
    let reachable = world
        .get::<NodeContainer>(uid)
        .and_then(|c| c.nodes.get(&node_name))
        .and_then(node_info)
        .map(|info| !crate::node_container::reachable(world, uid, &node_name, &info).is_empty());
    if reachable != Some(true) {
        // Без сети: первый ребёнок становится главным остальных.
        if let Some(&new_master) = comp.child_devices.iter().next() {
            let children = comp.child_devices.clone();
            if let Some(mut d) = world.get_mut::<PowerMonitoringDevice>(new_master) {
                d.collection_master = Some(new_master);
                d.child_devices.clear();
            }
            for child in &children {
                if let Some(mut d) = world.get_mut::<PowerMonitoringDevice>(new_master) {
                    d.child_devices.insert(*child);
                }
                if let Some(mut d) = world.get_mut::<PowerMonitoringDevice>(*child) {
                    d.collection_master = Some(new_master);
                }
                update_child_meta(world, *child, new_master);
            }
            let count = device(world, new_master).map_or(0, |d| d.child_devices.len());
            update_master_meta(world, new_master, count);
        }
        if let Some(mut d) = world.get_mut::<PowerMonitoringDevice>(uid) {
            d.collection_master = Some(uid);
            d.child_devices.clear();
        }
        update_master_meta(world, uid, 0);
        return;
    }
    if comp.collection_master != Some(uid)
        && let Some(master) = comp.collection_master
        && world.get_entity(master).is_ok()
        && matching_nodes(world, uid, master)
    {
        return;
    }
    if let Some(mut d) = world.get_mut::<PowerMonitoringDevice>(uid) {
        d.collection_master = Some(uid);
        d.child_devices.clear();
    }
    let grid = grid_of(world, uid);
    let candidates: Vec<Entity> = world
        .query::<(Entity, &PowerMonitoringDevice, &NodeContainer)>()
        .iter(world)
        .filter(|(e, d, _)| *e != uid && d.collection_name == comp.collection_name)
        .map(|(e, _, _)| e)
        .collect();
    for ent in candidates {
        if grid_of(world, ent) != grid || !matching_nodes(world, uid, ent) {
            continue;
        }
        if let Some(mut d) = world.get_mut::<PowerMonitoringDevice>(uid) {
            d.child_devices.insert(ent);
        }
        if let Some(mut d) = world.get_mut::<PowerMonitoringDevice>(ent) {
            d.collection_master = Some(uid);
        }
        update_child_meta(world, ent, uid);
    }
    let count = device(world, uid).map_or(0, |d| d.child_devices.len());
    update_master_meta(world, uid, count);
}

// Кабели.

/// Кабели грида заново (`RefreshPowerCableGrid`).
fn refresh_power_cable_grid(
    world: &mut World,
    grid: Entity,
) -> BTreeMap<(i32, i32), PowerCableChunk> {
    let cables: Vec<(Entity, usize)> = world
        .query::<(Entity, &Cable)>()
        .iter(world)
        .map(|(e, c)| (e, cable_type_index(c.cable_type.as_deref())))
        .collect();
    let mut all: BTreeMap<(i32, i32), PowerCableChunk> = BTreeMap::new();
    for (cable, kind) in cables {
        if grid_of(world, cable) != Some(grid) {
            continue;
        }
        let Some((origin, flag)) = tile_chunk(world, cable, grid) else {
            continue;
        };
        all.entry(origin)
            .or_insert_with(|| PowerCableChunk::new(origin))
            .power_cable_data[kind] |= flag;
    }
    world
        .get_resource_or_insert_with(GridCableChunks::default)
        .grids
        .insert(grid, all.clone());
    all
}

/// Закрепили или открепили кабель (`OnCableAnchorStateChanged`).
fn on_cable_anchor(world: &mut World, cable: Entity, anchored: bool) {
    let Some(grid) = grid_of(world, cable) else {
        return;
    };
    if world.get::<MapGrid>(grid).is_none() {
        return;
    }
    let kind = world
        .get::<Cable>(cable)
        .map_or(0, |c| cable_type_index(c.cable_type.as_deref()));
    let Some((origin, flag)) = tile_chunk(world, cable, grid) else {
        return;
    };
    let mut chunks = world.get_resource_or_insert_with(GridCableChunks::default);
    let all = chunks.grids.entry(grid).or_default();
    let chunk = all
        .entry(origin)
        .or_insert_with(|| PowerCableChunk::new(origin));
    if anchored {
        chunk.power_cable_data[kind] |= flag;
    } else {
        chunk.power_cable_data[kind] &= !flag;
    }
    let all = all.clone();
    let holders: Vec<Entity> = world
        .query::<(Entity, &PowerMonitoringCableNetworks, &Transform)>()
        .iter(world)
        .filter(|(_, _, xform)| xform.grid() == Some(grid))
        .map(|(e, _, _)| e)
        .collect();
    for holder in holders {
        if let Some(mut comp) = world.get_mut::<PowerMonitoringCableNetworks>(holder) {
            comp.all_chunks = all.clone();
        }
    }
}

/// Сеть выбранного устройства (`UpdateFocusNetwork`).
fn update_focus_network(world: &mut World, console: Entity, grid: Entity, entities: &[Entity]) {
    let mut focus: BTreeMap<(i32, i32), PowerCableChunk> = BTreeMap::new();
    for &ent in entities {
        let Some((origin, flag)) = tile_chunk(world, ent, grid) else {
            continue;
        };
        let chunk = focus
            .entry(origin)
            .or_insert_with(|| PowerCableChunk::new(origin));
        if let Some(cable) = world.get::<Cable>(ent) {
            chunk.power_cable_data[cable_type_index(cable.cable_type.as_deref())] |= flag;
        }
    }
    if let Some(mut comp) = world.get_mut::<PowerMonitoringCableNetworks>(console) {
        comp.focus_chunks = focus;
    }
}

// Консоль.

/// Устройства грида консоли (`RefreshPowerMonitoringConsole`).
fn refresh_console(world: &mut World, console: Entity) {
    if let Some(mut comp) = world.get_mut::<PowerMonitoringConsole>(console) {
        comp.focus = None;
        comp.focus_group = PowerMonitoringConsoleGroup::Generator;
        comp.device_meta_data.clear();
        comp.flags = 0;
    }
    let Some(grid) = grid_of(world, console) else {
        return;
    };
    let devices: Vec<(Entity, PowerMonitoringDevice)> = world
        .query::<(Entity, &PowerMonitoringDevice)>()
        .iter(world)
        .map(|(e, d)| (e, d.clone()))
        .collect();
    let mut meta = BTreeMap::new();
    for (ent, comp) in devices {
        if grid_of(world, ent) != Some(grid) {
            continue;
        }
        let Some(position) = grid_position(world, ent, grid) else {
            continue;
        };
        let mut data = PowerMonitoringDeviceMetaData {
            entity_name: world.entity_name(ent),
            position,
            group: comp.group,
            sprite_path: comp.sprite_path.clone(),
            sprite_state: comp.sprite_state.clone(),
            collection_master: None,
        };
        if comp.in_collection() {
            if comp.collection_master != Some(ent) {
                data.collection_master = comp.collection_master.map(Entity::to_bits);
            } else if !comp.child_devices.is_empty() {
                data.entity_name = collection_name(world, ent, comp.child_devices.len() + 1);
            }
        }
        meta.insert(ent.to_bits(), data);
    }
    if let Some(mut comp) = world.get_mut::<PowerMonitoringConsole>(console) {
        comp.device_meta_data = meta;
    }
}

/// Кабели консоли (`RefreshPowerMonitoringCableNetworks`).
fn refresh_cable_networks(world: &mut World, holder: Entity) {
    let Some(grid) = grid_of(world, holder) else {
        return;
    };
    if world.get::<MapGrid>(grid).is_none() {
        return;
    }
    let all = match world
        .get_resource::<GridCableChunks>()
        .and_then(|c| c.grids.get(&grid).cloned())
    {
        Some(all) => all,
        None => refresh_power_cable_grid(world, grid),
    };
    if let Some(mut comp) = world.get_mut::<PowerMonitoringCableNetworks>(holder) {
        comp.all_chunks = all;
        comp.focus_chunks.clear();
    }
}

/// Устройство закрепили или открепили (`OnDeviceAnchoringChanged`).
fn on_device_anchor(world: &mut World, uid: Entity, anchored: bool) {
    let Some(grid) = grid_of(world, uid) else {
        return;
    };
    if device(world, uid).is_some_and(PowerMonitoringDevice::in_collection) {
        assign_collection_master(world, uid);
    }
    let Some(comp) = device(world, uid).cloned() else {
        return;
    };
    for console in consoles_on(world, Some(grid)) {
        if !anchored {
            if let Some(mut c) = world.get_mut::<PowerMonitoringConsole>(console) {
                c.device_meta_data.remove(&uid.to_bits());
            }
            continue;
        }
        let Some(position) = grid_position(world, uid, grid) else {
            continue;
        };
        let meta = PowerMonitoringDeviceMetaData {
            entity_name: world.entity_name(uid),
            position,
            group: comp.group,
            sprite_path: comp.sprite_path.clone(),
            sprite_state: comp.sprite_state.clone(),
            collection_master: None,
        };
        if let Some(mut c) = world.get_mut::<PowerMonitoringConsole>(console) {
            c.device_meta_data.entry(uid.to_bits()).or_insert(meta);
        }
    }
}

/// Состояние окна (`UpdateUIState`).
fn update_ui_state(world: &mut World, console: Entity) {
    let Some(grid) = grid_of(world, console) else {
        return;
    };
    if world.get::<MapGrid>(grid).is_none() {
        return;
    }
    if world.get::<crate::nav_map::NavMap>(grid).is_none() {
        crate::nav_map::server::refresh_grid(world, grid);
    }
    let Some(comp) = world.get::<PowerMonitoringConsole>(console).cloned() else {
        return;
    };
    let mut total_sources = 0.0f64;
    let mut total_battery_usage = 0.0f64;
    let mut total_loads = 0.0f64;
    let mut flags = comp.flags & !ROGUE_POWER_CONSUMER;
    let consumers: Vec<(Entity, f32, f32)> = world
        .query::<(Entity, &PowerConsumer)>()
        .iter(world)
        .map(|(e, c)| (e, c.received_power, c.draw_rate))
        .collect();
    for (ent, received, draw) in consumers {
        if !anchored(world, ent) || grid_of(world, ent) != Some(grid) {
            continue;
        }
        if world.get::<PowerMonitoringDevice>(ent).is_some() {
            continue;
        }
        if received >= ROGUE_POWER_CONSUMER_THRESHOLD {
            flags |= ROGUE_POWER_CONSUMER;
        }
        total_loads += f64::from(draw);
    }
    if flags != comp.flags
        && let Some(mut c) = world.get_mut::<PowerMonitoringConsole>(console)
    {
        c.flags = flags;
    }
    let devices: Vec<(Entity, PowerMonitoringDevice)> = world
        .query::<(Entity, &PowerMonitoringDevice)>()
        .iter(world)
        .map(|(e, d)| (e, d.clone()))
        .collect();
    let mut all_entries = Vec::new();
    for (ent, dev) in devices {
        if dev.in_collection() && dev.collection_master != Some(ent) {
            continue;
        }
        if !anchored(world, ent) || grid_of(world, ent) != Some(grid) {
            continue;
        }
        let stats = power_stats(world, ent);
        total_sources += stats.power_supplied;
        total_loads += stats.power_usage;
        total_battery_usage += stats.battery_usage;
        if dev.group != comp.focus_group {
            continue;
        }
        if let Some(net) = net_entity(world, ent) {
            all_entries.push(PowerMonitoringConsoleEntry {
                net_entity: net,
                group: dev.group,
                power_value: stats.power_value,
                battery_level: stats.battery_level,
            });
        }
    }
    let mut focus_sources = Vec::new();
    let mut focus_loads = Vec::new();
    if let Some(focus) = comp.focus
        && let (Some(container), Some(dev)) = (
            world.get::<NodeContainer>(focus).cloned(),
            device(world, focus).cloned(),
        )
    {
        let source_group = container
            .nodes
            .contains_key(&dev.source_node)
            .then(|| node_group(world, focus, &dev.source_node))
            .flatten();
        if container.nodes.contains_key(&dev.source_node) {
            focus_sources = sources_for_node(world, focus, source_group);
        }
        let mut load_name = dev.load_node.clone();
        if dev.load_nodes.is_some()
            && let Some((name, _)) = container.nodes.iter().find(|(_, node)| {
                node_info(node).is_some_and(|i| i.kind == NodeKind::CableDevice && i.enabled)
            })
        {
            load_name = name.clone();
        }
        let load_group = container
            .nodes
            .contains_key(&load_name)
            .then(|| node_group(world, focus, &load_name))
            .flatten();
        if container.nodes.contains_key(&load_name) {
            focus_loads = loads_for_node(world, focus, load_group);
        }
        let empty_focus = world
            .get::<PowerMonitoringCableNetworks>(console)
            .is_some_and(|c| c.focus_chunks.is_empty());
        if empty_focus {
            let mut reachable = Vec::new();
            if let Some(groups) = world.get_resource::<NodeGroups>() {
                for group in [source_group, load_group].into_iter().flatten() {
                    if let Some(g) = groups.groups.get(group) {
                        reachable.extend(g.nodes.iter().map(|(e, _)| *e));
                    }
                }
            }
            update_focus_network(world, console, grid, &reachable);
        }
    }
    world.set_ui_state(
        console,
        POWER_MONITORING_UI_KEY,
        &PowerMonitoringConsoleState {
            total_sources,
            total_battery_usage,
            total_loads,
            all_entries,
            focus_sources,
            focus_loads,
        },
    );
}

/// Раз в секунду — открытые окна; после пересборки групп — наборы (`Update`).
pub(super) fn update(world: &mut World) {
    let generation = world
        .get_resource::<NodeGroups>()
        .map_or(0, |g| g.generation);
    let known = world
        .get_resource_or_insert_with(GridCableChunks::default)
        .generation;
    if generation != known {
        world.resource_mut::<GridCableChunks>().generation = generation;
        let devices: Vec<Entity> = world
            .query::<(Entity, &PowerMonitoringDevice)>()
            .iter(world)
            .filter(|(_, d)| d.in_collection())
            .map(|(e, _)| e)
            .collect();
        for dev in devices {
            assign_collection_master(world, dev);
        }
        let consoles: Vec<Entity> = world
            .query::<(Entity, &PowerMonitoringConsole)>()
            .iter(world)
            .filter(|(_, c)| c.focus.is_some())
            .map(|(e, _)| e)
            .collect();
        for console in consoles {
            if let Some(mut networks) = world.get_mut::<PowerMonitoringCableNetworks>(console) {
                networks.focus_chunks.clear();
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
    let consoles: Vec<Entity> = world
        .query::<(Entity, &PowerMonitoringConsole)>()
        .iter(world)
        .map(|(e, _)| e)
        .collect();
    for console in consoles {
        let open = world
            .get::<UserInterface>(console)
            .is_some_and(|ui| !ui.actors(POWER_MONITORING_UI_KEY).is_empty());
        if open {
            update_ui_state(world, console);
        }
    }
}

fn on_message(world: &mut World, console: Entity, message: &PowerMonitoringConsoleMessage) {
    let focus = message
        .focus_device
        .and_then(|net| world.get_resource::<NetEntities>()?.entity(net));
    let Some(comp) = world.get::<PowerMonitoringConsole>(console).cloned() else {
        return;
    };
    if comp.focus != focus {
        if let Some(mut c) = world.get_mut::<PowerMonitoringConsole>(console) {
            c.focus = focus;
        }
        if let Some(mut networks) = world.get_mut::<PowerMonitoringCableNetworks>(console) {
            networks.focus_chunks.clear();
        }
    }
    if comp.focus_group != message.focus_group
        && let Some(mut c) = world.get_mut::<PowerMonitoringConsole>(console)
    {
        c.focus_group = message.focus_group;
    }
}

pub(super) fn install(world: &mut World) {
    world.init_resource::<UpdateTimer>();
    world.init_resource::<GridCableChunks>();
    world.subscribe::<PowerMonitoringConsole, ComponentInit>(|world, console, _| {
        refresh_console(world, console);
    });
    world.subscribe::<PowerMonitoringConsole, EntParentChanged>(|world, console, _| {
        refresh_console(world, console);
    });
    world.subscribe::<PowerMonitoringCableNetworks, ComponentInit>(|world, holder, _| {
        refresh_cable_networks(world, holder);
    });
    world.subscribe::<PowerMonitoringCableNetworks, EntParentChanged>(|world, holder, _| {
        refresh_cable_networks(world, holder);
    });
    world.subscribe::<PowerMonitoringConsole, BoundUiMessage<PowerMonitoringConsoleMessage>>(
        |world, console, event| {
            if event.key != POWER_MONITORING_UI_KEY {
                return;
            }
            let message = event.message.clone();
            on_message(world, console, &message);
        },
    );
    world.subscribe::<PowerMonitoringConsole, BoundUiOpened>(|world, console, event| {
        if event.key != POWER_MONITORING_UI_KEY {
            return;
        }
        if let Some(mut c) = world.get_mut::<PowerMonitoringConsole>(console) {
            c.focus = None;
            c.focus_group = PowerMonitoringConsoleGroup::Generator;
        }
        if let Some(mut networks) = world.get_mut::<PowerMonitoringCableNetworks>(console) {
            networks.focus_chunks.clear();
        }
    });
    world.subscribe_broadcast::<astrocore_physics::GridSplit>(|world, event| {
        let mut grids = event.new_grids.clone();
        if !grids.contains(&event.grid) {
            grids.push(event.grid);
        }
        for grid in &grids {
            if world.get::<MapGrid>(*grid).is_some() {
                refresh_power_cable_grid(world, *grid);
            }
        }
        let consoles: Vec<Entity> = world
            .query::<(
                Entity,
                &PowerMonitoringConsole,
                &PowerMonitoringCableNetworks,
                &Transform,
            )>()
            .iter(world)
            .filter(|(_, _, _, xform)| xform.grid().is_some_and(|g| grids.contains(&g)))
            .map(|(e, _, _, _)| e)
            .collect();
        for console in consoles {
            refresh_console(world, console);
            refresh_cable_networks(world, console);
        }
    });
    world.subscribe::<Cable, AnchorStateChanged>(|world, cable, event| {
        let anchored = event.anchored;
        on_cable_anchor(world, cable, anchored);
    });
    world.subscribe::<PowerMonitoringDevice, AnchorStateChanged>(|world, uid, event| {
        let anchored = event.anchored;
        on_device_anchor(world, uid, anchored);
    });
    world.subscribe::<MapGrid, astrocore_ecs::EntityTerminating>(|world, grid, _| {
        if let Some(mut chunks) = world.get_resource_mut::<GridCableChunks>() {
            chunks.grids.remove(&grid);
        }
    });
}

#[cfg(test)]
pub(super) fn ui_state_for_test(world: &mut World, console: Entity) {
    update_ui_state(world, console);
}
