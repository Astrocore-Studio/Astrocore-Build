//! Стыковка гридов шлюзами: компонент шлюза `Docking`, приоритетные шлюзы `PriorityDock`,
//! подбор положения шаттла у грида (`GetDockingConfig`): все пары шлюзов шаттла и грида, где
//! шаттл встаёт впритык, не ложится тайлами на грид и не задевает чужие гриды; затем —
//! сколько ещё шлюзов совпало при том же положении. Предпочтение: шлюз с нужным тегом, больше
//! пар, угол ближе к углу грида. Стыковка сваривает гриды сочленением (`WeldJoint` с
//! жёсткостью по частоте 2 Гц и затуханию 0,7, точки крепления — на полтайла перед
//! шлюзами), открывает двери, опускает болты и выключает герметизацию, не даёт двери
//! закрыться самой; расстыковка — обратно; открепление или удаление шлюза расстыковывает,
//! сдвинутый шлюз стыкуется заново. Ручная стыковка шлюзов в пределах 1,2 м и 15° — `CanDock`.
//! Образец — `DockingSystem`, `DockingSystem.Shuttle`, `SharedDockingSystem`,
//! `DockingComponent`, `PriorityDockComponent`, `DockingConfig`, `DockEvent`, `UndockEvent`
//! SS14 @ 2f4a2aad.
//!
//! Как в SS14: из пары первым считается шлюз с меньшим номером сущности; имя сочленения —
//! `docking` и номер этого шлюза.
//! Точная форма шаттла — его тайлы (фикстуры грида SS14 покрывают те же тайлы).
//! Нет пока: посадки на гриды-планеты (`isMap`: проверка закреплённых твёрдых сущностей) —
//! вместе с планетами; порталов поиска пути (`TryCreatePortal`) — вместе с ИИ мобов.
//!
//! Подмодули: `map_file` — стыковка из файла карты и запись пар при сохранении.

use std::f32::consts::PI;

use astrocore_ecs::EventWorldExt;
use astrocore_map::{EntityCoordinates, Map, MapGrid, TileCoord, Transform, TransformWorldExt};
use astrocore_math::{Angle, Box2, Vec2};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::doors::{self, Door, DoorBolt};

pub mod map_file;

/// Знаков после запятой при сравнении положений (`DockRoundingDigits`).
const ROUNDING: f32 = 100.0;

/// Имя сочленения стыковки (`DockingJoint`).
pub const DOCKING_JOINT: &str = "docking";
/// Наибольшее расстояние между шлюзами для стыковки (`DockRange`).
pub const DOCK_RANGE: f32 = 1.0 + 0.2;
/// Наибольшее отклонение шлюза от направления на пару (`AlignmentTolerance`), 15°.
pub const ALIGNMENT_TOLERANCE: f32 = 15.0 * PI / 180.0;

/// Шлюз стыковки (`DockingComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Docking {
    /// С каким шлюзом состыкован (`DockedWith`).
    #[serde(skip)]
    pub docked_with: Option<Entity>,
    /// Имя сочленения гридов (`DockJointId`).
    #[serde(rename = "dockJointId", skip_serializing_if = "Option::is_none")]
    pub dock_joint_id: Option<String>,
}

/// Шлюзы состыкованы (`DockEvent`). На обоих шлюзах и широковещательно.
#[derive(Debug, Clone, Copy)]
pub struct DockEvent {
    pub dock_a: Entity,
    pub dock_b: Entity,
    pub grid_a: Entity,
    pub grid_b: Entity,
}

/// Шлюзы расстыкованы (`UndockEvent`). На обоих шлюзах и широковещательно.
#[derive(Debug, Clone, Copy)]
pub struct UndockEvent {
    pub dock_a: Entity,
    pub dock_b: Entity,
    pub grid_a: Option<Entity>,
    pub grid_b: Option<Entity>,
}

/// Шлюз, предпочитаемый для стыковки шаттлов с тегом (`PriorityDockComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PriorityDock {
    pub tag: Option<String>,
}

/// Положение шаттла у грида (`DockingConfig`).
#[derive(Debug, Clone, PartialEq)]
pub struct DockingConfig {
    /// Пары шлюзов: шаттла и грида.
    pub docks: Vec<(Entity, Entity)>,
    /// Начало шаттла в координатах грида.
    pub coordinates: EntityCoordinates,
    /// Место шаттла в координатах грида.
    pub area: Box2,
    /// Поворот шаттла относительно грида.
    pub angle: Angle,
    pub target_grid: Entity,
}

/// Поворот и сдвиг: из координат шаттла в координаты грида.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub position: Vec2,
    pub rotation: Angle,
}

impl Placement {
    pub fn apply(&self, point: Vec2) -> Vec2 {
        self.rotation.rotate(point) + self.position
    }

    /// Прямоугольник, вмещающий повёрнутый `area` (`TransformBox`).
    pub fn transform_box(&self, area: Box2) -> Box2 {
        let corners = [
            Vec2::new(area.left(), area.bottom()),
            Vec2::new(area.right(), area.bottom()),
            Vec2::new(area.right(), area.top()),
            Vec2::new(area.left(), area.top()),
        ]
        .map(|corner| self.apply(corner));
        corners[1..]
            .iter()
            .fold(Box2::from_corners(corners[0], corners[0]), |acc, c| {
                acc.union(&Box2::from_corners(*c, *c))
            })
    }
}

fn rounded(area: Box2) -> Box2 {
    let round = |v: f32| (v * ROUNDING).round() / ROUNDING;
    Box2::new(
        round(area.left()),
        round(area.bottom()),
        round(area.right()),
        round(area.top()),
    )
}

/// Противоположный угол (`Angle.Opposite`).
fn opposite(angle: Angle) -> Angle {
    Angle(angle.0 + PI).reduced()
}

/// Границы всех тайлов грида в его координатах (`MapGridComponent.LocalAABB`).
pub fn grid_local_aabb(world: &mut World, grid: Entity) -> Option<Box2> {
    let mut map_grid = world.get_mut::<MapGrid>(grid)?;
    let levels: Vec<i16> = map_grid.levels().collect();
    levels
        .into_iter()
        .filter_map(|z| map_grid.local_bounds(z))
        .reduce(|a, b| a.union(&b))
}

/// Тайлы грида.
pub fn grid_tiles(world: &World, grid: Entity) -> Vec<TileCoord> {
    let Some(map_grid) = world.get::<MapGrid>(grid) else {
        return Vec::new();
    };
    map_grid
        .levels()
        .flat_map(|z| map_grid.tiles_on_level(z).map(|(coord, _)| coord))
        .collect()
}

/// Шлюзы стыковки прямо на гриде (`GetDocks`), по порядку сущностей.
pub fn get_docks(world: &mut World, grid: Entity) -> Vec<Entity> {
    let mut docks: Vec<Entity> = world
        .query_filtered::<(Entity, &Transform), bevy_ecs::query::With<Docking>>()
        .iter(world)
        .filter(|(entity, _)| world.parent(*entity) == Some(grid))
        .map(|(entity, _)| entity)
        .collect();
    docks.sort();
    docks
}

fn is_docked(world: &World, dock: Entity) -> bool {
    world
        .get::<Docking>(dock)
        .is_some_and(|d| d.docked_with.is_some())
}

/// Положение шаттла, при котором шлюзы встают впритык (часть `CanDock` без проверки места).
fn dock_placement(world: &World, shuttle_dock: Entity, grid_dock: Entity) -> Option<Placement> {
    let shuttle = world.get::<Transform>(shuttle_dock)?;
    let grid = world.get::<Transform>(grid_dock)?;
    if is_docked(world, shuttle_dock)
        || is_docked(world, grid_dock)
        || !shuttle.anchored()
        || !grid.anchored()
    {
        return None;
    }
    // Точка перед шлюзом шаттла встаёт на место шлюза грида.
    let station_dock =
        shuttle.local_position() + shuttle.local_rotation().rotate(Vec2::new(0.0, -1.0));
    let offset = opposite(grid.local_rotation()) - shuttle.local_rotation();
    Some(Placement {
        position: grid.local_position() - offset.rotate(station_dock),
        rotation: offset,
    })
}

/// Тайлы шаттла не ложатся на тайлы грида (`ValidSpawn`).
fn valid_spawn(world: &World, grid: Entity, placement: Placement, tiles: &[TileCoord]) -> bool {
    let Some(target) = world.get::<MapGrid>(grid) else {
        return false;
    };
    // Тайл чуть меньше клетки (`Enlarged(-0.01)`): соседство краями не мешает.
    const INNER: f32 = 0.49;
    let probes = [
        Vec2::ZERO,
        Vec2::new(-INNER, -INNER),
        Vec2::new(INNER, -INNER),
        Vec2::new(INNER, INNER),
        Vec2::new(-INNER, INNER),
    ];
    !tiles.iter().any(|tile| {
        let center = Vec2::new(tile.x as f32 + 0.5, tile.y as f32 + 0.5);
        probes.iter().any(|probe| {
            let point = placement.apply(center + *probe);
            !target.tile(TileCoord::containing(point, tile.z)).is_empty()
        })
    })
}

/// Шлюзы можно состыковать, поставив шаттл прямо к ним (`CanDock`): положение, место шаттла в
/// координатах грида и поворот.
fn can_dock(
    world: &World,
    shuttle_dock: Entity,
    grid_dock: Entity,
    grid: Entity,
    shuttle_aabb: Box2,
    tiles: &[TileCoord],
) -> Option<(Placement, Box2, Angle)> {
    let placement = dock_placement(world, shuttle_dock, grid_dock)?;
    if !valid_spawn(world, grid, placement, tiles) {
        return None;
    }
    Some((
        placement,
        placement.transform_box(shuttle_aabb),
        placement.rotation.reduced(),
    ))
}

/// Мировые границы грида.
pub fn grid_world_aabb(world: &mut World, grid: Entity) -> Option<Box2> {
    let local = grid_local_aabb(world, grid)?;
    let placement = world.world_transform(grid)?;
    Some(
        Placement {
            position: placement.position,
            rotation: placement.rotation,
        }
        .transform_box(local),
    )
}

/// Все положения шаттла у грида (`GetDockingConfigs`).
fn get_docking_configs(
    world: &mut World,
    shuttle: Entity,
    target: Entity,
    shuttle_docks: &[Entity],
    grid_docks: &[Entity],
) -> Vec<DockingConfig> {
    let mut configs = Vec::new();
    if grid_docks.is_empty() || shuttle_docks.is_empty() {
        return configs;
    }
    let (Some(target_placement), Some(shuttle_aabb)) = (
        world.world_transform(target),
        grid_local_aabb(world, shuttle),
    ) else {
        return configs;
    };
    let target_map = world.get::<Transform>(target).and_then(Transform::map);
    let tiles = grid_tiles(world, shuttle);
    // Чужие гриды карты цели и их границы.
    let others: Vec<Box2> = target_map
        .and_then(|map| world.get::<Map>(map))
        .map(|map| map.grids().to_vec())
        .unwrap_or_default()
        .into_iter()
        .filter(|grid| *grid != target && *grid != shuttle && Some(*grid) != target_map)
        .filter_map(|grid| grid_world_aabb(world, grid))
        .collect();
    let target_world = Placement {
        position: target_placement.position,
        rotation: target_placement.rotation,
    };
    for &dock in shuttle_docks {
        for &grid_dock in grid_docks {
            let Some((placement, docked_aabb, angle)) =
                can_dock(world, dock, grid_dock, target, shuttle_aabb, &tiles)
            else {
                continue;
            };
            // Шаттл не должен задеть другой грид (`FindGridsIntersecting`).
            let world_bounds = Placement {
                position: target_world.apply(placement.position),
                rotation: Angle(target_placement.rotation.0 + angle.0).reduced(),
            }
            .transform_box(shuttle_aabb);
            if others.iter().any(|other| other.intersects(&world_bounds)) {
                continue;
            }
            // Сколько ещё пар шлюзов совпадает при том же положении.
            let docked_aabb = rounded(docked_aabb);
            let mut docks = vec![(dock, grid_dock)];
            for &other in shuttle_docks {
                if other == dock {
                    continue;
                }
                for &other_grid in grid_docks {
                    if other_grid == grid_dock {
                        continue;
                    }
                    // Совпавшие угол и место — то же положение, уже проверенное целиком.
                    let Some(other_placement) = dock_placement(world, other, other_grid) else {
                        continue;
                    };
                    if other_placement.rotation.reduced() != angle
                        || rounded(other_placement.transform_box(shuttle_aabb)) != docked_aabb
                    {
                        continue;
                    }
                    docks.push((other, other_grid));
                }
            }
            configs.push(DockingConfig {
                docks,
                coordinates: EntityCoordinates::new(target, placement.position),
                area: docked_aabb,
                angle,
                target_grid: target,
            });
        }
    }
    configs
}

/// Шлюз пары на гриде с приоритетом тега (`IsConfigPriority`).
pub fn is_config_priority(world: &World, config: &DockingConfig, tag: Option<&str>) -> bool {
    config.docks.iter().any(|(_, grid_dock)| {
        world
            .get::<PriorityDock>(*grid_dock)
            .is_some_and(|p| tag.is_some() && p.tag.as_deref() == tag)
    })
}

/// Лучшее положение шаттла у грида (`GetDockingConfig`): тег, число пар, угол.
pub fn get_docking_config(
    world: &mut World,
    shuttle: Entity,
    target: Entity,
    priority_tag: Option<&str>,
) -> Option<DockingConfig> {
    let shuttle_docks = get_docks(world, shuttle);
    let grid_docks = get_docks(world, target);
    get_docking_config_private(
        world,
        shuttle,
        target,
        &shuttle_docks,
        &grid_docks,
        priority_tag,
    )
}

/// Положение шаттла по одной паре шлюзов (`GetDockingConfig` со шлюзами).
pub fn get_docking_config_for(
    world: &mut World,
    shuttle: Entity,
    target: Entity,
    shuttle_dock: Entity,
    grid_dock: Entity,
) -> Option<DockingConfig> {
    get_docking_config_private(world, shuttle, target, &[shuttle_dock], &[grid_dock], None)
}

/// Выбор лучшего из положений (`GetDockingConfigPrivate`).
fn get_docking_config_private(
    world: &mut World,
    shuttle: Entity,
    target: Entity,
    shuttle_docks: &[Entity],
    grid_docks: &[Entity],
    priority_tag: Option<&str>,
) -> Option<DockingConfig> {
    let mut configs = get_docking_configs(world, shuttle, target, shuttle_docks, grid_docks);
    let target_angle = world.world_transform(target)?.rotation.reduced();
    let keys: Vec<(bool, usize, f32)> = configs
        .iter()
        .map(|config| {
            (
                is_config_priority(world, config, priority_tag),
                config.docks.len(),
                Angle(config.angle.0 - target_angle.0).reduced().0.abs(),
            )
        })
        .collect();
    let mut order: Vec<usize> = (0..configs.len()).collect();
    order.sort_by(|a, b| {
        let (ka, kb) = (keys[*a], keys[*b]);
        kb.0.cmp(&ka.0)
            .then(kb.1.cmp(&ka.1))
            .then(ka.2.total_cmp(&kb.2))
    });
    let best = *order.first()?;
    Some(configs.swap_remove(best))
}

/// Положение у грида в заданной точке и под заданным углом (`GetDockingConfigAt`); иначе
/// первое найденное, если `fallback`.
pub fn get_docking_config_at(
    world: &mut World,
    shuttle: Entity,
    target: Entity,
    coordinates: EntityCoordinates,
    angle: Angle,
    fallback: bool,
) -> Option<DockingConfig> {
    let shuttle_docks = get_docks(world, shuttle);
    let grid_docks = get_docks(world, target);
    let mut configs = get_docking_configs(world, shuttle, target, &shuttle_docks, &grid_docks);
    let found = configs.iter().position(|config| {
        config.coordinates.parent == coordinates.parent
            && config.coordinates.position.distance(coordinates.position) < 0.01
            && Angle(config.angle.0 - angle.0).reduced().0.abs() < 0.15
    });
    match found {
        Some(index) => Some(configs.swap_remove(index)),
        None if fallback && !configs.is_empty() => Some(configs.swap_remove(0)),
        None => None,
    }
}

/// Угол от цели к шаттлу относительно цели (`GetAngle`): по центрам гридов.
pub fn get_angle(world: &mut World, shuttle: Entity, target: Entity) -> Option<Angle> {
    let center = |world: &mut World, grid: Entity| -> Option<Vec2> {
        let local = grid_local_aabb(world, grid).map_or(Vec2::ZERO, |a| a.center());
        Some(world.world_transform(grid)?.to_world(local))
    };
    let shuttle_center = center(world, shuttle)?;
    let target_center = center(world, target)?;
    let target_rotation = world.world_transform(target)?.rotation;
    Some(Angle::from_world_vec(shuttle_center - target_center) - target_rotation)
}

/// Открыть дверь шлюза при стыковке.
fn open_dock_door(world: &mut World, dock: Entity) {
    if world.get::<Door>(dock).is_none() {
        return;
    }
    let opened = if world.get::<astrocore_ecs::Paused>(dock).is_none() {
        doors::try_open(world, dock, None, true)
    } else {
        doors::start_opening(world, dock);
        true
    };
    if opened && world.get::<DoorBolt>(dock).is_some() {
        doors::set_bolts_down(world, dock, true);
    }
    if let Some(mut door) = world.get_mut::<Door>(dock) {
        door.change_airtight = false;
    }
}

/// Сварить гриды шлюзов сочленением (часть `Dock`).
fn weld_grids(world: &mut World, dock_a: Entity, dock_b: Entity) -> Option<String> {
    use astrocore_physics::{JointWorldExt, Physics, linear_stiffness};
    let transform_a = world.get::<Transform>(dock_a)?.clone();
    let transform_b = world.get::<Transform>(dock_b)?.clone();
    let grid_a = transform_a.grid()?;
    let grid_b = transform_b.grid()?;
    let mass_a = world.get::<Physics>(grid_a)?.mass;
    let mass_b = world.get::<Physics>(grid_b)?.mass;
    let (stiffness, damping) = linear_stiffness(2.0, 0.7, mass_a, mass_b);
    let existing = world
        .get::<Docking>(dock_a)
        .and_then(|docking| docking.dock_joint_id.clone());
    let id = existing.unwrap_or_else(|| format!("{DOCKING_JOINT}{}", dock_a.to_bits()));
    world.get_or_create_weld_joint(grid_a, grid_b, &id)?;
    let anchor_a = transform_a.local_position() + transform_a.local_rotation().to_world_vec() / 2.0;
    let anchor_b = transform_b.local_position() + transform_b.local_rotation().to_world_vec() / 2.0;
    let rotation_a = world.world_transform(grid_a)?.rotation;
    let rotation_b = world.world_transform(grid_b)?.rotation;
    world.edit_joint(grid_a, &id, |joint| {
        joint.anchor_a = anchor_a;
        joint.anchor_b = anchor_b;
        joint.collide_connected = true;
        if let Some(weld) = joint.weld_mut() {
            weld.reference_angle = rotation_b.0 - rotation_a.0;
            weld.stiffness = stiffness;
            weld.damping = damping;
        }
    });
    Some(id)
}

/// Состыковать два шлюза (`Dock`): сочленение гридов, двери, событие.
pub fn dock(world: &mut World, a: Entity, b: Entity) {
    let (a, b) = if b < a { (b, a) } else { (a, b) };
    let joint = weld_grids(world, a, b);
    if let Some(mut docking) = world.get_mut::<Docking>(a) {
        docking.docked_with = Some(b);
        if joint.is_some() {
            docking.dock_joint_id = joint.clone();
        }
    }
    if let Some(mut docking) = world.get_mut::<Docking>(b) {
        docking.docked_with = Some(a);
        if joint.is_some() {
            docking.dock_joint_id = joint.clone();
        }
    }
    open_dock_door(world, a);
    open_dock_door(world, b);
    let grid_of = |world: &World, dock| world.get::<Transform>(dock).and_then(Transform::grid);
    let (Some(grid_a), Some(grid_b)) = (grid_of(world, a), grid_of(world, b)) else {
        return;
    };
    crate::shuttles::console_ftl::refresh_shuttle_consoles(world);
    let mut event = DockEvent {
        dock_a: a,
        dock_b: b,
        grid_a,
        grid_b,
    };
    world.raise(a, &mut event);
    world.raise(b, &mut event);
    world.raise_broadcast(&mut event);
}

/// Шлюз после расстыковки (`OnUndock`): болты подняты, дверь закрыта и герметична.
fn on_undock(world: &mut World, dock: Entity) {
    if world.get_entity(dock).is_err() {
        return;
    }
    if world.get::<DoorBolt>(dock).is_some() {
        doors::try_set_bolts_down(world, dock, false);
    }
    if world.get::<Door>(dock).is_some()
        && doors::try_close(world, dock, None)
        && let Some(mut door) = world.get_mut::<Door>(dock)
    {
        door.change_airtight = true;
    }
}

/// Снять стыковку пары (`Cleanup`): сочленение, связи, событие.
fn cleanup(world: &mut World, dock_a: Entity) {
    use astrocore_physics::JointWorldExt;
    let Some((dock_b, joint)) = world
        .get::<Docking>(dock_a)
        .map(|docking| (docking.docked_with, docking.dock_joint_id.clone()))
    else {
        return;
    };
    if let Some(id) = joint {
        let grid = world.get::<Transform>(dock_a).and_then(Transform::grid);
        if let Some(grid) = grid {
            world.remove_joint(grid, &id);
        }
    }
    let Some(dock_b) = dock_b else {
        eprintln!("шлюз {dock_a:?} не состыкован");
        return;
    };
    for entity in [dock_a, dock_b] {
        if let Some(mut docking) = world.get_mut::<Docking>(entity) {
            docking.docked_with = None;
            docking.dock_joint_id = None;
        }
    }
    let grid_of = |world: &World, dock| world.get::<Transform>(dock).and_then(Transform::grid);
    let mut event = UndockEvent {
        dock_a,
        dock_b,
        grid_a: grid_of(world, dock_a),
        grid_b: grid_of(world, dock_b),
    };
    world.raise(dock_a, &mut event);
    if world.get_entity(dock_b).is_ok() {
        world.raise(dock_b, &mut event);
    }
    world.raise_broadcast(&mut event);
}

/// Расстыковать шлюз (`Undock`).
pub fn undock(world: &mut World, dock: Entity) {
    let Some(other) = world.get::<Docking>(dock).and_then(|d| d.docked_with) else {
        return;
    };
    on_undock(world, dock);
    on_undock(world, other);
    cleanup(world, dock);
    crate::shuttles::console_ftl::refresh_shuttle_consoles(world);
}

/// Можно ли расстыковать (`CanUndock`).
pub fn can_undock(world: &World, dock: Entity) -> bool {
    world
        .get::<Docking>(dock)
        .is_some_and(|docking| docking.docked_with.is_some())
}

/// Шлюзы смотрят друг на друга с точностью 15° (`InAlignment`).
pub fn in_alignment(
    position_a: Vec2,
    rotation_a: Angle,
    position_b: Vec2,
    rotation_b: Angle,
) -> bool {
    let to_b = Angle::from_world_vec(position_b - position_a);
    let to_a = Angle::from_world_vec(position_a - position_b);
    let shortest = |angle: f32| {
        let wrapped = angle.rem_euclid(2.0 * PI);
        if wrapped > PI {
            wrapped - 2.0 * PI
        } else {
            wrapped
        }
    };
    shortest(rotation_a.0 - to_b.0).abs() <= ALIGNMENT_TOLERANCE
        && shortest(rotation_b.0 - to_a.0).abs() <= ALIGNMENT_TOLERANCE
}

/// Шлюзы стоят вплотную и смотрят друг на друга (`CanDock` по местам и углам).
pub fn can_dock_at(
    map_a: Entity,
    position_a: Vec2,
    rotation_a: Angle,
    map_b: Entity,
    position_b: Vec2,
    rotation_b: Angle,
) -> bool {
    if map_a != map_b || (position_a - position_b).length() > DOCK_RANGE {
        return false;
    }
    in_alignment(position_a, rotation_a, position_b, rotation_b)
}

/// Можно ли состыковать шлюзы (`CanDock`): оба свободны, на разных гридах, закреплены,
/// стоят вплотную лицом друг к другу.
pub fn can_dock_ports(world: &World, dock_a: Entity, dock_b: Entity) -> bool {
    let free = |dock| {
        world
            .get::<Docking>(dock)
            .is_some_and(|docking| docking.docked_with.is_none())
    };
    if !free(dock_a) || !free(dock_b) {
        return false;
    }
    let (Some(transform_a), Some(transform_b)) = (
        world.get::<Transform>(dock_a),
        world.get::<Transform>(dock_b),
    ) else {
        return false;
    };
    if transform_a.grid() == transform_b.grid()
        || !transform_a.anchored()
        || !transform_b.anchored()
    {
        return false;
    }
    let (Some(map_a), Some(map_b)) = (transform_a.map(), transform_b.map()) else {
        return false;
    };
    let (Some(at_a), Some(at_b)) = (world.world_transform(dock_a), world.world_transform(dock_b))
    else {
        return false;
    };
    can_dock_at(
        map_a,
        at_a.position,
        at_a.rotation,
        map_b,
        at_b.position,
        at_b.rotation,
    )
}

/// Расстыковать все шлюзы грида (`UndockDocks`).
pub fn undock_docks(world: &mut World, grid: Entity) {
    for dock in get_docks(world, grid) {
        undock(world, dock);
    }
}

/// Закрыть шлюзы грида и опустить или поднять их болты (`SetDockBolts`).
pub fn set_dock_bolts(world: &mut World, grid: Entity, enabled: bool) {
    for dock in get_docks(world, grid) {
        if world.get::<DoorBolt>(dock).is_none() {
            continue;
        }
        doors::try_close(world, dock, None);
        doors::try_set_bolts_down(world, dock, enabled);
    }
}

/// Шлюз удаляется — пара расстыковывается (`OnShutdown`).
fn on_terminating(world: &mut World, dock: Entity) {
    undock(world, dock);
}

/// Сдвинутый состыкованный шлюз стыкуется заново (`OnDockingMove`).
fn on_move(world: &mut World, uid: Entity, event: &astrocore_map::MoveEvent) {
    let only_rotation = event.old_parent == event.new_parent
        && event.old_position == event.new_position
        && event.old_level == event.new_level;
    if only_rotation {
        return;
    }
    let Some(other) = world.get::<Docking>(uid).and_then(|d| d.docked_with) else {
        return;
    };
    undock(world, uid);
    dock(world, uid, other);
    crate::shuttles::console_ftl::refresh_shuttle_consoles(world);
}

pub fn install(world: &mut World, side: Side) {
    use astrocore_ecs::{EntityTerminating, RegistryWorldExt};
    world.register_data_component::<Docking>();
    world.register_data_component::<PriorityDock>();
    if side.is_server() {
        world.subscribe::<Docking, EntityTerminating>(|world, dock, _| on_terminating(world, dock));
        // Состыкованная дверь не закрывается сама (`OnAutoClose`).
        world.subscribe::<Docking, doors::BeforeDoorAutoClose>(|world, dock, event| {
            if world
                .get::<Docking>(dock)
                .is_some_and(|docking| docking.docked_with.is_some())
            {
                event.cancelled = true;
            }
        });
        // Открепили — расстыковка (`OnAnchorChange`).
        world.subscribe::<Docking, astrocore_map::AnchorStateChanged>(|world, dock, event| {
            if !event.anchored {
                undock(world, dock);
            }
        });
        world.subscribe::<Docking, astrocore_map::MoveEvent>(|world, uid, event| {
            on_move(world, uid, event);
        });
        world.subscribe_broadcast::<astrocore_map::MapLoaded>(|world, event| {
            map_file::adopt(world, event);
        });
    }
}

#[cfg(test)]
pub(crate) mod tests;
