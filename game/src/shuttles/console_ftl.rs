//! Прыжки с консоли шаттла: окно консоли получает экран карты — стадию прыжка своего грида
//! с её началом и концом, маяки FTL и зоны запрета; пилот выбирает маяк или точку на карте
//! и угол, консоль проверяет, можно ли прыгать, можно ли на эту карту, свободно ли место, и
//! запускает прыжок так, чтобы в выбранную точку встал центр масс шаттла. Окна консолей
//! обновляются при каждой смене стадии и появлении назначений, маяков, зон запрета. Образец —
//! `ShuttleConsoleSystem.FTL` (`OnBeaconFTLMessage`, `OnPositionFTLMessage`, `GetBeacons`,
//! `GetExclusions`, `ConsoleFTL`), `ShuttleConsoleSystem.GetMapState`,
//! `RefreshShuttleConsoles`, `ShuttleMapInterfaceState`, `ShuttleBeaconObject`,
//! `ShuttleExclusionObject`, `ShuttleConsoleFTLBeaconMessage`,
//! `ShuttleConsoleFTLPositionMessage`, `ShuttleConsoleFTLTravelStartEvent` SS14 @ 2f4a2aad.
//!
//! Как в SS14: к маяку прыгают, только если он стоит прямо на карте; в точку — только на
//! карту, где можно не только к маякам; причина отказа никому не показывается.
//! Отличие: карта в сообщении — сетевой номер сущности карты (в SS14 — `MapId`).
//! Нет пока: консоли дрона (`GetDroneConsole`), метки шаттла прибытия (`FTLTagEvent`).

use astrocore_ecs::{ComponentStartup, EventWorldExt};
use astrocore_loc::EntityNameWorldExt;
use astrocore_map::{AnchorStateChanged, EntityCoordinates, Map, Transform, TransformWorldExt};
use astrocore_math::{Angle, Vec2};
use astrocore_net::{NetEntities, NetEntity};
use astrocore_physics::Physics;
use astrocore_ui::{BoundUiMessage, UiWorldExt};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use super::console::{self, ShuttleConsole};
use super::drone::DroneConsole;
use super::ftl::{self, Ftl, FtlState};
use super::ftl_destinations::{self, FtlBeacon, FtlDestination, FtlExclusion};
use super::shuttle::Shuttle;
use crate::examine::loc;

/// Маяк на экране карты (`ShuttleBeaconObject`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShuttleBeaconObject {
    pub entity: Option<NetEntity>,
    /// Родитель маяка и место у него.
    pub parent: Option<NetEntity>,
    pub position: Vec2,
    pub name: String,
}

/// Зона запрета на экране карты (`ShuttleExclusionObject`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShuttleExclusionObject {
    pub parent: Option<NetEntity>,
    pub position: Vec2,
    pub range: f32,
    pub name: String,
}

/// Экран карты (`ShuttleMapInterfaceState`): стадия прыжка, её начало и конец (секунды
/// игрового времени), маяки, зоны запрета.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MapUiState {
    pub ftl_state: FtlState,
    pub ftl_start: f64,
    pub ftl_end: f64,
    pub destinations: Vec<ShuttleBeaconObject>,
    pub exclusions: Vec<ShuttleExclusionObject>,
}

impl Default for MapUiState {
    fn default() -> Self {
        Self {
            ftl_state: FtlState::Invalid,
            ftl_start: 0.0,
            ftl_end: 0.0,
            destinations: Vec::new(),
            exclusions: Vec::new(),
        }
    }
}

/// Прыжок к маяку (`ShuttleConsoleFTLBeaconMessage`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShuttleConsoleFtlBeacon {
    pub beacon: NetEntity,
    pub angle: f32,
}

/// Прыжок в точку карты (`ShuttleConsoleFTLPositionMessage`): положение центра масс.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShuttleConsoleFtlPosition {
    pub map: NetEntity,
    pub position: Vec2,
    pub angle: f32,
}

/// С консоли начат прыжок (`ShuttleConsoleFTLTravelStartEvent`). Широковещательно.
#[derive(Debug, Clone, Copy)]
pub struct ShuttleConsoleFtlTravelStart {
    pub console: Entity,
}

fn net_of(world: &World, entity: Entity) -> Option<NetEntity> {
    world.get::<NetEntity>(entity).copied()
}

fn local_of(world: &World, net: NetEntity) -> Option<Entity> {
    world.get_resource::<NetEntities>()?.entity(net)
}

/// Маяки (`GetBeacons`), по порядку сущностей.
pub fn get_beacons(world: &mut World) -> Vec<ShuttleBeaconObject> {
    let mut beacons: Vec<(Entity, Option<Entity>, Vec2)> = world
        .query_filtered::<(Entity, &Transform), bevy_ecs::query::With<FtlBeacon>>()
        .iter(world)
        .map(|(entity, transform)| (entity, world.parent(entity), transform.local_position()))
        .collect();
    beacons.sort_by_key(|(entity, ..)| *entity);
    beacons
        .into_iter()
        .map(|(entity, parent, position)| {
            let mut name = world.entity_name(entity);
            if name.is_empty() {
                name = loc(world, "shuttle-console-unknown", &[]);
            }
            ShuttleBeaconObject {
                entity: net_of(world, entity),
                parent: parent.and_then(|p| net_of(world, p)),
                position,
                name,
            }
        })
        .collect()
}

/// Зоны запрета (`GetExclusions`): включённые, с координатами у родителя.
fn exclusion_entities(world: &mut World) -> Vec<(Option<Entity>, Vec2, f32)> {
    let mut found: Vec<(Entity, Option<Entity>, Vec2, f32)> = world
        .query::<(Entity, &FtlExclusion, &Transform)>()
        .iter(world)
        .filter(|(_, exclusion, _)| exclusion.enabled)
        .map(|(entity, exclusion, transform)| {
            (
                entity,
                world.parent(entity),
                transform.local_position(),
                exclusion.range,
            )
        })
        .collect();
    found.sort_by_key(|(entity, ..)| *entity);
    found
        .into_iter()
        .map(|(_, parent, position, range)| (parent, position, range))
        .collect()
}

/// Зоны запрета для окна (`GetExclusions`).
pub fn get_exclusions(world: &mut World) -> Vec<ShuttleExclusionObject> {
    let name = loc(world, "shuttle-console-exclusion", &[]);
    exclusion_entities(world)
        .into_iter()
        .map(|(parent, position, range)| ShuttleExclusionObject {
            parent: parent.and_then(|p| net_of(world, p)),
            position,
            range,
            name: name.clone(),
        })
        .collect()
}

/// Экран карты для шаттла (`GetMapState`).
pub fn get_map_state(world: &mut World, shuttle: Entity) -> MapUiState {
    let (ftl_state, ftl_start, ftl_end) = match world.get::<Ftl>(shuttle) {
        Some(ftl) => (
            ftl.state,
            ftl.state_start.as_secs_f64(),
            ftl.state_end.as_secs_f64(),
        ),
        None => (FtlState::Available, 0.0, 0.0),
    };
    MapUiState {
        ftl_state,
        ftl_start,
        ftl_end,
        destinations: get_beacons(world),
        exclusions: get_exclusions(world),
    }
}

/// Обновить консоли на гриде (`RefreshShuttleConsoles(gridUid)`).
pub fn refresh_shuttle_consoles_for(world: &mut World, grid: Entity) {
    let consoles: Vec<Entity> = consoles(world)
        .into_iter()
        .filter(|console| {
            world.parent(*console) == Some(grid)
                || world
                    .get::<DroneConsole>(*console)
                    .and_then(|drone| drone.entity)
                    .is_some_and(|puppet| world.parent(puppet) == Some(grid))
        })
        .collect();
    for console in consoles {
        console::update_state(world, console);
    }
}

/// Обновить все консоли (`RefreshShuttleConsoles()`).
pub fn refresh_shuttle_consoles(world: &mut World) {
    for console in consoles(world) {
        console::update_state(world, console);
    }
}

fn consoles(world: &mut World) -> Vec<Entity> {
    let mut consoles: Vec<Entity> = world
        .query_filtered::<Entity, bevy_ecs::query::With<ShuttleConsole>>()
        .iter(world)
        .collect();
    consoles.sort();
    consoles
}

/// Прыжок с консоли (`ConsoleFTL`): `target` — куда встанет центр масс.
pub fn console_ftl(
    world: &mut World,
    console: Entity,
    target: EntityCoordinates,
    angle: Angle,
    target_map: Entity,
) -> bool {
    let Some(puppet) = super::drone::get_drone_console(world, console) else {
        return false;
    };
    let Some(shuttle) = world.get::<Transform>(puppet).and_then(Transform::grid) else {
        return false;
    };
    if !world.get::<Shuttle>(shuttle).is_some_and(|s| s.enabled) {
        return false;
    }
    if ftl_destinations::can_ftl(world, shuttle).is_err() {
        return false;
    }
    if !ftl_destinations::can_ftl_to(world, shuttle, target_map) {
        return false;
    }
    let exclusions = exclusion_entities(world);
    if !ftl_destinations::ftl_free(world, shuttle, target, angle, &exclusions) {
        return false;
    }
    let Some(local_center) = world.get::<Physics>(shuttle).map(|body| body.local_center) else {
        return false;
    };
    let adjusted =
        EntityCoordinates::new(target.parent, target.position + angle.rotate(-local_center));
    world.raise_broadcast(&mut ShuttleConsoleFtlTravelStart { console });
    ftl::ftl_to_coordinates(world, shuttle, adjusted, angle, None, None);
    true
}

/// Прыжок к маяку (`OnBeaconFTLMessage`).
fn on_beacon_message(
    world: &mut World,
    console: Entity,
    event: &mut BoundUiMessage<ShuttleConsoleFtlBeacon>,
) {
    let Some(beacon) = local_of(world, event.message.beacon) else {
        return;
    };
    let Some(parent) = world.parent(beacon) else {
        return;
    };
    // Только маяки прямо на карте (`CanFTLBeacon`).
    if world.get::<Map>(parent).is_none() {
        return;
    }
    let Some(at) = world.world_transform(beacon) else {
        return;
    };
    let target = EntityCoordinates::new(parent, at.position);
    let angle = Angle(event.message.angle).reduced();
    console_ftl(world, console, target, angle, parent);
}

/// Прыжок в точку (`OnPositionFTLMessage`).
fn on_position_message(
    world: &mut World,
    console: Entity,
    event: &mut BoundUiMessage<ShuttleConsoleFtlPosition>,
) {
    let Some(map) = local_of(world, event.message.map) else {
        return;
    };
    if world.get::<Map>(map).is_none() || ftl_destinations::is_beacon_map(world, map) {
        return;
    }
    let target = EntityCoordinates::new(map, event.message.position);
    let angle = Angle(event.message.angle).reduced();
    console_ftl(world, console, target, angle, map);
}

pub(super) fn register(world: &mut World) {
    world.register_ui_message::<ShuttleConsoleFtlBeacon>();
    world.register_ui_message::<ShuttleConsoleFtlPosition>();
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<ShuttleConsole, BoundUiMessage<ShuttleConsoleFtlBeacon>>(on_beacon_message);
    world.subscribe::<ShuttleConsole, BoundUiMessage<ShuttleConsoleFtlPosition>>(
        on_position_message,
    );
    world.subscribe::<FtlDestination, ComponentStartup>(|world, _, _| {
        refresh_shuttle_consoles(world);
    });
    world.subscribe::<FtlDestination, astrocore_ecs::ComponentShutdown>(|world, _, _| {
        refresh_shuttle_consoles(world);
    });
    world.subscribe::<FtlBeacon, ComponentStartup>(|world, _, _| {
        refresh_shuttle_consoles(world);
    });
    world.subscribe::<FtlBeacon, AnchorStateChanged>(|world, _, _| {
        refresh_shuttle_consoles(world);
    });
    world.subscribe::<FtlExclusion, ComponentStartup>(|world, _, _| {
        refresh_shuttle_consoles(world);
    });
}
