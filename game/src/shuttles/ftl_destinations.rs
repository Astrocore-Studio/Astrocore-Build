//! Куда можно прыгнуть: карта-назначение (`FtlDestination`) с белым списком и флагами
//! «только к маякам» и «нужен диск координат», маяки (`FtlBeacon`), зоны запрета
//! (`FtlExclusion`); карты гридов станции становятся открытыми назначениями при её создании.
//! Можно ли шаттлу прыгать вообще (`CanFTL`): не в прыжке, не тяжелее предела, без запретов,
//! никто не отменил. Образец — `FTLDestinationComponent`, `FTLBeaconComponent`,
//! `FTLExclusionComponent`, `ShuttleSystem.CanFTL`, `TryAddFTLDestination`,
//! `OnStationPostInit`, `SharedShuttleSystem.CanFTLTo`, `IsBeaconMap` SS14 @ 2f4a2aad.
//!
//! Как в SS14: на свою карту прыгать можно всегда; на карту перехода — никогда.
//! Отличие: назначения добавляются на `StationInitialized` (в SS14 — `StationPostInitEvent`,
//! следующее сразу за ним).
//! Нет пока: диска координат (назначение, требующее диск, закрыто), проверки свободного места
//! (`FTLFree`) и прыжков с консоли — вместе с экраном карты.

use astrocore_ecs::{EventWorldExt, RegistryWorldExt};
use astrocore_map::{Map, Transform};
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
    true
}

/// Закрыть карту для прыжков (`RemoveFTLDestination`).
pub fn remove_ftl_destination(world: &mut World, map: Entity) {
    if world.get_entity(map).is_ok() {
        world.entity_mut(map).remove::<FtlDestination>();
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
