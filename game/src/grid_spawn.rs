//! Гриды при создании станции: группы `GridSpawn` (торговая станция, руины) — по случайному
//! числу гридов из файлов, имя по файлу или из набора, гриды станции, добавленные компоненты;
//! шаттл карго (`StationCargoShuttle`). Каждый грузится на временную карту; шаттл переносится
//! к самому большому гриду станции (`TryFTLProximity`), прочее исчезает вместе с картой — как в
//! SS14. Настройка `shuttle.grid_fill`. Образец — `ShuttleSystem.GridFill` (`GridSpawns`,
//! `TryGridSpawn`, `CargoSpawn`), `GridSpawnComponent`, `GridSpawnGroup`,
//! `StationCargoShuttleComponent`, `GridFillComponent` SS14 @ 2f4a2aad.
//!
//! Как в SS14: «по кругу без повторов» на деле — случайный файл каждый раз (список собирается
//! заново).
//!
//! Шлюз с `GridFill` при появлении карты пристыковывает к себе грид из файла (капсулу):
//! грид грузится на временную карту, стыкуется по своему первому шлюзу, становится гридом
//! станции и получает добавленные компоненты (`OnGridFillMapInit`, `GetSingleDock`).
//!
//! Как в SS14: компоненты `GridFill` добавляются, только если их ещё нет, даже если
//! пристыковать не удалось.
//! Скрытая группа (`Hide`) получает флаг IFF «скрыть метку».
//! Нет пока: подземелий (`DungeonSpawnGroup`) — вместе с утилем.

use astrocore_console::{CVarDef, CVarFlags, ConfigWorldExt};
use astrocore_data::DataNode;
use astrocore_ecs::{EventWorldExt, LifecycleWorldExt, RegistryWorldExt};
use astrocore_map::{MapPreserved, MapWorldExt};
use astrocore_math::{Angle, Vec2};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;

pub const GRID_FILL: CVarDef<bool> = CVarDef::new(
    "shuttle.grid_fill",
    true,
    CVarFlags::SERVERONLY,
    "Загружать ли при создании станции дополнительные гриды и шаттл карго.",
);

/// Гриды при создании станции (`GridSpawnComponent`): группы в данных как есть.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GridSpawn {
    pub groups: DataNode,
}

/// Группа гридов (`GridSpawnGroup`).
#[derive(Debug, Clone, PartialEq)]
pub struct GridSpawnGroup {
    pub paths: Vec<String>,
    pub name_dataset: Option<String>,
    pub min_count: i32,
    pub max_count: i32,
    pub add_components: Vec<DataNode>,
    pub hide: bool,
    pub name_grid: bool,
    pub station_grid: bool,
}

/// Шлюз, к которому при появлении карты пристыковывается грид из файла
/// (`GridFillComponent`), — например, спасательная капсула.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GridFill {
    pub path: String,
    pub add_components: Vec<DataNode>,
}

impl Default for GridFill {
    fn default() -> Self {
        Self {
            path: "/Maps/Shuttles/escape_pod_small.yml".into(),
            add_components: Vec::new(),
        }
    }
}

/// Шаттл карго станции (`StationCargoShuttleComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StationCargoShuttle {
    pub path: String,
}

fn flag(node: &DataNode, key: &str, default: bool) -> bool {
    node.get(key)
        .and_then(DataNode::as_str)
        .map_or(default, |v| v.eq_ignore_ascii_case("true"))
}

fn int(node: &DataNode, key: &str, default: i32) -> i32 {
    node.get(key)
        .and_then(DataNode::as_str)
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

/// Группы гридов по порядку записи; подземелья пропускаются.
pub fn grid_groups(component: &GridSpawn) -> Vec<GridSpawnGroup> {
    let Some(groups) = component.groups.as_map() else {
        return Vec::new();
    };
    groups
        .iter()
        .filter(|(_, node)| node.type_tag() == Some("GridSpawnGroup"))
        .map(|(_, node)| GridSpawnGroup {
            paths: node
                .get("paths")
                .and_then(DataNode::as_seq)
                .map(|list| {
                    list.iter()
                        .filter_map(|p| p.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default(),
            name_dataset: node
                .get("nameDataset")
                .and_then(DataNode::as_str)
                .map(str::to_owned),
            min_count: int(node, "minCount", 1),
            max_count: int(node, "maxCount", 1),
            add_components: node
                .get("addComponents")
                .and_then(DataNode::as_seq)
                .map(<[DataNode]>::to_vec)
                .unwrap_or_default(),
            hide: flag(node, "hide", false),
            name_grid: flag(node, "nameGrid", false),
            station_grid: flag(node, "stationGrid", true),
        })
        .collect()
}

/// Есть ли у грида компонент шаттла: по реестру или в сохранённых данных карты.
fn is_shuttle(world: &World, grid: Entity) -> bool {
    if crate::whitelist::has_component_named(world, grid, "Shuttle") {
        return true;
    }
    world.get::<MapPreserved>(grid).is_some_and(|p| {
        p.components
            .iter()
            .any(|c| c.get("type").and_then(DataNode::as_str) == Some("Shuttle"))
    })
}

/// Имя файла без расширения (`FilenameWithoutExtension`).
fn file_stem(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rsplit_once('.')
        .map_or(name, |(stem, _)| stem)
        .to_owned()
}

/// Загрузить грид на временную карту; шаттл — к цели (`TryGridSpawn`).
fn load_near(
    world: &mut World,
    map_id: astrocore_map::MapId,
    path: &str,
    target: Entity,
) -> Option<Entity> {
    let resource = crate::stations::resource_path(path);
    match crate::map_commands::load_grid_file(world, map_id, &resource, Vec2::ZERO, Angle::ZERO) {
        Ok((grid, _)) => {
            if is_shuttle(world, grid) {
                crate::shuttles::try_ftl_proximity(world, grid, target);
            }
            Some(grid)
        }
        Err(error) => {
            eprintln!("загрузка грида {path}: {error}");
            None
        }
    }
}

/// Гриды станции (`GridSpawns`).
pub fn grid_spawns(world: &mut World, station: Entity) {
    if !world.cvar(&GRID_FILL) {
        return;
    }
    let Some(component) = world.get::<GridSpawn>(station).cloned() else {
        return;
    };
    let Some(target) = crate::emergency_shuttle::largest_grid(world, station) else {
        return;
    };
    let (map, map_id) = world.create_map(true);
    for group in grid_groups(&component) {
        let count = crate::random::random(world).range(group.min_count, group.max_count + 1);
        for _ in 0..count {
            if group.paths.is_empty() {
                eprintln!("нет файлов для GridSpawn");
                continue;
            }
            let mut paths = group.paths.clone();
            crate::random::random(world).shuffle(&mut paths);
            let path = paths.pop().unwrap_or_default();
            let Some(grid) = load_near(world, map_id, &path, target) else {
                continue;
            };
            if group.name_grid {
                crate::stations::set_name(world, grid, &file_stem(&path));
            }
            if let Some(dataset) = &group.name_dataset
                && let Some(key) = crate::paper::random_dataset_key(world, dataset)
            {
                let name = crate::examine::loc(world, &key, &[]);
                crate::stations::set_name(world, grid, &name);
            }
            if group.hide {
                crate::shuttles::iff::add_iff_flag(
                    world,
                    grid,
                    crate::shuttles::iff::flags::HIDE_LABEL,
                );
            }
            if group.station_grid {
                crate::stations::add_grid_to_station(world, station, grid, None);
            }
            for node in &group.add_components {
                crate::job_specials::add_component_from_node(world, grid, node, true);
            }
        }
    }
    world.delete_entity(map);
}

/// Шаттл карго (`CargoSpawn`).
pub fn cargo_spawn(world: &mut World, station: Entity) {
    if !world.cvar(&GRID_FILL) {
        return;
    }
    let Some(component) = world.get::<StationCargoShuttle>(station).cloned() else {
        return;
    };
    let Some(target) = crate::emergency_shuttle::largest_grid(world, station) else {
        return;
    };
    let (map, map_id) = world.create_map(true);
    if let Some(grid) = load_near(world, map_id, &component.path, target) {
        crate::stations::add_grid_to_station(world, station, grid, None);
    }
    world.delete_entity(map);
}

/// Первый шлюз прямо на гриде (`GetSingleDock`).
fn single_dock(world: &World, grid: Entity) -> Option<Entity> {
    let mut docks: Vec<Entity> = world
        .get::<bevy_ecs::hierarchy::Children>(grid)
        .map(|children| children.iter().copied().collect())
        .unwrap_or_default();
    docks.sort();
    docks
        .into_iter()
        .find(|child| world.get::<crate::docking::Docking>(*child).is_some())
}

/// Пристыковать грид из файла к шлюзу (`OnGridFillMapInit`).
pub fn grid_fill(world: &mut World, dock: Entity) {
    if !world.cvar(&GRID_FILL) {
        return;
    }
    let Some(fill) = world.get::<GridFill>(dock).cloned() else {
        return;
    };
    if world.get::<crate::docking::Docking>(dock).is_none() {
        return;
    }
    let Some(target) = world
        .get::<astrocore_map::Transform>(dock)
        .and_then(astrocore_map::Transform::grid)
    else {
        return;
    };
    let (map, map_id) = world.create_map(true);
    let mut valid = false;
    let resource = crate::stations::resource_path(&fill.path);
    match crate::map_commands::load_grid_file(world, map_id, &resource, Vec2::ZERO, Angle::ZERO) {
        Ok((grid, _)) => {
            if let Some(escape) = single_dock(world, grid)
                && let Some(config) =
                    crate::docking::get_docking_config_for(world, grid, target, escape, dock)
            {
                crate::shuttles::ftl_dock(world, grid, &config);
                if let Some(station) = world
                    .get::<crate::stations::StationMember>(target)
                    .map(|member| member.station)
                {
                    crate::stations::add_grid_to_station(world, station, grid, None);
                }
                valid = true;
            }
            for node in &fill.add_components {
                crate::job_specials::add_component_from_node(world, grid, node, false);
            }
        }
        Err(error) => eprintln!("загрузка грида {}: {error}", fill.path),
    }
    if !valid {
        eprintln!(
            "не удалось пристыковать грид {} к шлюзу {dock:?}",
            fill.path
        );
    }
    world.delete_entity(map);
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<GridFill>();
    world.register_data_component::<GridSpawn>();
    world.register_data_component::<StationCargoShuttle>();
    if !side.is_server() {
        return;
    }
    world.register_cvar(&GRID_FILL);
    world.subscribe_broadcast::<crate::stations::StationInitialized>(|world, event| {
        let station = event.station;
        grid_spawns(world, station);
        cargo_spawn(world, station);
    });
    world.subscribe::<GridFill, astrocore_ecs::MapInit>(|world, dock, _| {
        grid_fill(world, dock);
    });
}

#[cfg(test)]
mod tests;
