//! Куда можно прыгнуть: карта-назначение (`FtlDestination`) с белым списком и флагами
//! «только к маякам» и «нужен диск координат», маяки (`FtlBeacon`), зоны запрета
//! (`FtlExclusion`); карты гридов станции становятся открытыми назначениями при её создании.
//! Можно ли шаттлу прыгать вообще (`CanFTL`): не в прыжке, не тяжелее предела, без запретов,
//! никто не отменил. Образец — `FTLDestinationComponent`, `FTLBeaconComponent`,
//! `FTLExclusionComponent`, `ShuttleSystem.CanFTL`, `TryAddFTLDestination`,
//! `OnStationPostInit`, `SharedShuttleSystem.CanFTLTo`, `FTLFree`, `GetFTLBufferRange`,
//! `IsBeaconMap` SS14 @ 2f4a2aad.
//!
//! Как в SS14: на свою карту прыгать можно всегда; на карту перехода — никогда.
//! Отличие: назначения добавляются на `StationInitialized` (в SS14 — `StationPostInitEvent`,
//! следующее сразу за ним).
//! Свободно ли место прибытия (`FTLFree`): в пределах дальности, вне зон запрета, без чужих
//! гридов рядом.
//! Отличие (`FTLFree`): чужой грид проверяется рамкой его тайлов, а не фикстурами.
//! Нет пока: диска координат (назначение, требующее диск, закрыто).

use astrocore_ecs::{EventWorldExt, RegistryWorldExt};
use astrocore_map::{EntityCoordinates, Map, Transform, TransformWorldExt};
use astrocore_math::{Angle, Vec2};
use astrocore_physics::Physics;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use super::ftl::{
    ConsoleFtlAttempt, FTL_MASS_LIMIT, Ftl, FtlMap, FtlSmashImmune, NoFtl, PreventFtl,
};
use super::mover::PreventPilot;
use crate::examine::loc;
use crate::whitelist::EntityWhitelist;
use astrocore_console::ConfigWorldExt;

/// Наибольшая дальность прыжка (`FTLRange`).
pub const FTL_RANGE: f32 = 256.0;
/// Запас вокруг места прибытия (`FTLBufferRange`).
pub const FTL_BUFFER_RANGE: f32 = 8.0;

/// Карта, куда можно прыгнуть (`FTLDestinationComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FtlDestination {
    pub whitelist: Option<EntityWhitelist>,
    pub enabled: bool,
    pub beacons_only: bool,
    pub require_coordinate_disk: bool,
}

impl Default for FtlDestination {
    fn default() -> Self {
        Self {
            whitelist: None,
            enabled: true,
            beacons_only: false,
            require_coordinate_disk: false,
        }
    }
}

/// Маяк на карте назначения (`FTLBeaconComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct FtlBeacon {}

/// Рядом прыгать нельзя (`FTLExclusionComponent`).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FtlExclusion {
    pub enabled: bool,
    pub range: f32,
}

impl Default for FtlExclusion {
    fn default() -> Self {
        Self {
            enabled: true,
            range: 32.0,
        }
    }
}

/// Открыть карту для прыжков (`TryAddFTLDestination`).
pub fn try_add_ftl_destination(
    world: &mut World,
    map: Entity,
    enabled: bool,
    require_disk: bool,
    beacons_only: bool,
) -> bool {
    if world.get_entity(map).is_err() {
        return false;
    }
    let mut entity = world.entity_mut(map);
    match entity.get_mut::<FtlDestination>() {
        Some(destination)
            if destination.enabled == enabled
                && destination.require_coordinate_disk == require_disk
                && destination.beacons_only == beacons_only =>
        {
            return true;
        }
        Some(mut destination) => {
            destination.enabled = enabled;
            destination.require_coordinate_disk = require_disk;
            destination.beacons_only = beacons_only;
        }
        None => {
            entity.insert(FtlDestination {
                enabled,
                require_coordinate_disk: require_disk,
                beacons_only,
                ..FtlDestination::default()
            });
        }
    }
    super::console_ftl::refresh_shuttle_consoles(world);
    true
}

/// Закрыть карту для прыжков (`RemoveFTLDestination`).
pub fn remove_ftl_destination(world: &mut World, map: Entity) {
    if world.get_entity(map).is_ok() && world.entity_mut(map).take::<FtlDestination>().is_some() {
        super::console_ftl::refresh_shuttle_consoles(world);
    }
}

/// Сущность проходит белый список или его нет (`IsWhitelistPassOrNull`).
pub fn whitelist_pass_or_null(
    world: &World,
    whitelist: Option<&EntityWhitelist>,
    entity: Entity,
) -> bool {
    whitelist.is_none_or(|list| list.is_valid(world, entity))
}

/// Можно ли прыгнуть на карту (`CanFTLTo`).
pub fn can_ftl_to(world: &World, shuttle: Entity, target_map: Entity) -> bool {
    let shuttle_map = world.get::<Transform>(shuttle).and_then(Transform::map);
    if shuttle_map == Some(target_map) {
        return true;
    }
    let Some(destination) = world.get::<FtlDestination>(target_map) else {
        return false;
    };
    if !destination.enabled || destination.require_coordinate_disk {
        return false;
    }
    if world.get::<FtlMap>(target_map).is_some() {
        return false;
    }
    whitelist_pass_or_null(world, destination.whitelist.as_ref(), shuttle)
}

/// Запас вокруг шаттла при прибытии (`GetFTLBufferRange`): половина большей стороны и
/// `FTL_BUFFER_RANGE`.
pub fn ftl_buffer_range(world: &mut World, shuttle: Entity) -> f32 {
    let Some(aabb) = crate::docking::grid_local_aabb(world, shuttle) else {
        return 0.0;
    };
    aabb.size().x.max(aabb.size().y) / 2.0 + FTL_BUFFER_RANGE
}

/// Свободно ли место прибытия (`FTLFree`): не дальше `FTL_RANGE` от центра масс шаттла
/// (даже на другую карту), не в зоне запрета и без чужих гридов в круге запаса.
/// `exclusions` — родитель, место у него и радиус зон.
pub fn ftl_free(
    world: &mut World,
    shuttle: Entity,
    coordinates: EntityCoordinates,
    angle: Angle,
    exclusions: &[(Option<Entity>, Vec2, f32)],
) -> bool {
    let Some(local_center) = world.get::<Physics>(shuttle).map(|body| body.local_center) else {
        return false;
    };
    let Some(own) = world.world_transform(shuttle) else {
        return false;
    };
    if world.get_entity(coordinates.parent).is_err() || !angle.0.is_finite() {
        eprintln!("неверная цель прыжка шаттла {shuttle:?}");
        return false;
    }
    let Some(target) = map_position(world, coordinates) else {
        return false;
    };
    let our_position = own.to_world(local_center);
    if (target.1 - our_position).length() > FTL_RANGE {
        return false;
    }
    for &(parent, position, range) in exclusions {
        let Some(parent) = parent else {
            continue;
        };
        let Some(exclusion) = map_position(world, EntityCoordinates::new(parent, position)) else {
            continue;
        };
        if exclusion.0 == target.0 && (target.1 - exclusion.1).length() <= range {
            return false;
        }
    }
    let radius = ftl_buffer_range(world, shuttle) + FTL_BUFFER_RANGE;
    let grids: Vec<Entity> = world
        .get::<Map>(target.0)
        .map(|map| map.grids().to_vec())
        .unwrap_or_default();
    for grid in grids {
        if grid == shuttle {
            continue;
        }
        let Some(local) = crate::docking::grid_local_aabb(world, grid) else {
            continue;
        };
        let Some(at) = world.world_transform(grid) else {
            continue;
        };
        let placement = crate::docking::Placement {
            position: at.position,
            rotation: at.rotation,
        };
        let bounds = placement.transform_box(local);
        let closest = target.1.clamp(
            Vec2::new(bounds.left(), bounds.bottom()),
            Vec2::new(bounds.right(), bounds.top()),
        );
        if closest.distance(target.1) <= radius {
            return false;
        }
    }
    true
}

/// Карта и место на ней.
fn map_position(world: &World, coordinates: EntityCoordinates) -> Option<(Entity, Vec2)> {
    let parent = coordinates.parent;
    let map = if world.get::<Map>(parent).is_some() {
        parent
    } else {
        world.get::<Transform>(parent)?.map()?
    };
    let position = if parent == map {
        coordinates.position
    } else {
        world
            .world_transform(parent)?
            .to_world(coordinates.position)
    };
    Some((map, position))
}

/// Карта только с маяками (`IsBeaconMap`).
pub fn is_beacon_map(world: &World, map: Entity) -> bool {
    world
        .get::<FtlDestination>(map)
        .is_some_and(|destination| destination.beacons_only)
}

/// Может ли шаттл прыгать (`CanFTL`); иначе причина.
pub fn can_ftl(world: &mut World, shuttle: Entity) -> Result<(), String> {
    if world.get::<Ftl>(shuttle).is_some() {
        return Err(loc(world, "shuttle-console-in-ftl", &[]));
    }
    let limit = world.cvar(&FTL_MASS_LIMIT);
    if let Some(body) = world.get::<Physics>(shuttle)
        && limit > 0.0
        && body.mass > limit
    {
        return Err(loc(world, "shuttle-console-mass", &[]));
    }
    if world.get::<PreventPilot>(shuttle).is_some() || world.get::<PreventFtl>(shuttle).is_some() {
        return Err(loc(world, "shuttle-console-prevent", &[]));
    }
    let mut attempt = ConsoleFtlAttempt {
        shuttle,
        cancelled: false,
        reason: String::new(),
    };
    world.raise_and_broadcast(shuttle, &mut attempt);
    if attempt.cancelled {
        return Err(attempt.reason);
    }
    Ok(())
}

/// Первая открытая карта, куда шаттл может прыгнуть: по номеру карты.
pub fn first_destination_map(world: &mut World, shuttle: Entity) -> Option<Entity> {
    let mut maps: Vec<(u32, Entity, Option<EntityWhitelist>)> = world
        .query::<(Entity, &Map, &FtlDestination)>()
        .iter(world)
        .map(|(entity, map, destination)| (map.id.0, entity, destination.whitelist.clone()))
        .collect();
    maps.sort_by_key(|(id, _, _)| *id);
    maps.into_iter()
        .find(|(_, _, whitelist)| whitelist_pass_or_null(world, whitelist.as_ref(), shuttle))
        .map(|(_, entity, _)| entity)
}

pub(super) fn register(world: &mut World) {
    world.register_data_component_as::<FtlDestination>("FTLDestination");
    astrocore_net::NetRegistryWorldExt::register_net_serde::<FtlDestination>(world);
    world.register_data_component_as::<FtlBeacon>("FTLBeacon");
    world.register_data_component_as::<FtlExclusion>("FTLExclusion");
    world.register_data_component_as::<NoFtl>("NoFTL");
    world.register_data_component_as::<FtlSmashImmune>("FTLSmashImmune");
    world.register_data_component_as::<PreventFtl>("PreventFTL");
}

pub(super) fn install(world: &mut World) {
    // Карты гридов станции открыты для всех (`OnStationPostInit`).
    world.subscribe_broadcast::<crate::stations::StationInitialized>(|world, ev| {
        let grids = world
            .get::<crate::stations::StationData>(ev.station)
            .map(|data| data.grids.clone())
            .unwrap_or_default();
        for grid in grids {
            if let Some(map) = world.get::<Transform>(grid).and_then(Transform::map) {
                try_add_ftl_destination(world, map, true, false, false);
            }
        }
    });
}
