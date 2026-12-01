//! Карта камер: на гриде хранятся метки его камер — положение в координатах грида,
//! включена ли (и с питанием), адрес, подсеть, видна ли на карте; метка обновляется при
//! появлении камеры на карте, движении, смене частоты приёма и адреса, включении и
//! выключении; без сети или подсети метка убирается; гриды с изменёнными метками в конце
//! такта получают событие. Провод «карта камер» прячет и показывает метку. Образец —
//! `SurveillanceCameraMapSystem`, `SurveillanceCameraMapComponent`, `CameraMarker`,
//! `CameraMapVisibilityWireAction` SS14 @ 2f4a2aad.
//!
//! Как в SS14: подсеть метки — исходная частота приёма из прототипа (`ReceiveFrequencyId`),
//! её не меняет выбор сети в окне настройки; спрятанная метка остаётся спрятанной при
//! обновлении.
//! Отличие: метки на сервере — по сущности камеры, в сообщение окну — по `NetEntity`.

use std::collections::{BTreeMap, BTreeSet};

use astrocore_ecs::{EventWorldExt, LifeStage, MapInit, MetaData};
use astrocore_map::{MoveEvent, Transform, TransformWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use super::components::SurveillanceCamera;
use crate::device_network::{DeviceAddressChanged, DeviceNetwork, DeviceReceiveFrequencyChanged};

/// Метка камеры (`CameraMarker`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraMarker {
    /// Положение в координатах грида.
    pub position: (f32, f32),
    pub active: bool,
    pub address: i32,
    pub subnet: String,
    pub visible: bool,
}

/// Метки камер грида (`SurveillanceCameraMapComponent`). Только на сервере.
#[derive(Component, Debug, Clone, Default, PartialEq)]
pub struct SurveillanceCameraMap {
    pub cameras: BTreeMap<Entity, CameraMarker>,
}

/// Метки грида изменились (`SurveillanceCameraMapMarkersChangedEvent`). На гриде.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SurveillanceCameraMapMarkersChanged;

/// Гриды с изменёнными метками (`_dirtyGrids`).
#[derive(Resource, Debug, Default)]
struct DirtyCameraGrids(BTreeSet<Entity>);

fn terminating_or_deleted(world: &World, entity: Entity) -> bool {
    world
        .get::<MetaData>(entity)
        .is_none_or(|m| m.stage >= LifeStage::Terminating)
}

fn mark_dirty(world: &mut World, grid: Entity) {
    world
        .get_resource_or_insert_with(DirtyCameraGrids::default)
        .0
        .insert(grid);
}

fn grid_of(world: &World, entity: Entity) -> Option<Entity> {
    world.get::<Transform>(entity)?.grid()
}

/// Обновить метку камеры (`UpdateCameraMarker`).
pub fn update_camera_marker(world: &mut World, camera: Entity) {
    if terminating_or_deleted(world, camera) {
        return;
    }
    let Some(active) = world.get::<SurveillanceCamera>(camera).map(|c| c.active) else {
        return;
    };
    let Some(grid) = grid_of(world, camera) else {
        return;
    };
    let Some((address, Some(subnet))) = world
        .get::<DeviceNetwork>(camera)
        .map(|d| (d.address, d.receive_frequency_id.clone()))
    else {
        remove_camera_marker(world, camera, grid);
        return;
    };
    let (Some(camera_xform), Some(grid_xform)) =
        (world.world_transform(camera), world.world_transform(grid))
    else {
        return;
    };
    let local = grid_xform.to_local(camera_xform.position);
    let active = active && crate::power::is_powered(world, camera);
    let existing = world
        .get::<SurveillanceCameraMap>(grid)
        .and_then(|m| m.cameras.get(&camera).cloned());
    if let Some(existing) = &existing
        && existing.position == (local.x, local.y)
        && existing.active == active
        && existing.address == address
        && existing.subnet == subnet
    {
        return;
    }
    let marker = CameraMarker {
        position: (local.x, local.y),
        active,
        address,
        subnet,
        visible: existing.is_none_or(|e| e.visible),
    };
    if world.get::<SurveillanceCameraMap>(grid).is_none() {
        world
            .entity_mut(grid)
            .insert(SurveillanceCameraMap::default());
    }
    if let Some(mut map) = world.get_mut::<SurveillanceCameraMap>(grid) {
        map.cameras.insert(camera, marker);
    }
    mark_dirty(world, grid);
}

/// Убрать метку камеры с грида (`RemoveCameraMarker`).
fn remove_camera_marker(world: &mut World, camera: Entity, grid: Entity) {
    let removed = world
        .get_mut::<SurveillanceCameraMap>(grid)
        .is_some_and(|mut m| m.cameras.remove(&camera).is_some());
    if removed {
        mark_dirty(world, grid);
    }
}

/// Показать или спрятать метку камеры (`SetCameraVisibility`).
pub fn set_camera_visibility(world: &mut World, camera: Entity, visible: bool) {
    let Some(grid) = grid_of(world, camera) else {
        return;
    };
    let changed = world
        .get_mut::<SurveillanceCameraMap>(grid)
        .is_some_and(|mut map| match map.cameras.get_mut(&camera) {
            Some(marker) if marker.visible != visible => {
                marker.visible = visible;
                true
            }
            _ => false,
        });
    if changed {
        mark_dirty(world, grid);
    }
}

/// Видна ли метка камеры (`IsCameraVisible`).
pub fn is_camera_visible(world: &World, camera: Entity) -> bool {
    grid_of(world, camera)
        .and_then(|grid| world.get::<SurveillanceCameraMap>(grid))
        .and_then(|map| map.cameras.get(&camera))
        .is_some_and(|marker| marker.visible)
}

/// Разослать события изменённым гридам (`Update`).
pub(super) fn update(world: &mut World) {
    let Some(mut dirty) = world.get_resource_mut::<DirtyCameraGrids>() else {
        return;
    };
    if dirty.0.is_empty() {
        return;
    }
    let grids = std::mem::take(&mut dirty.0);
    for grid in grids {
        if !terminating_or_deleted(world, grid) {
            world.raise(grid, &mut SurveillanceCameraMapMarkersChanged);
        }
    }
}

pub(super) fn install(world: &mut World) {
    world.init_resource::<DirtyCameraGrids>();
    world.subscribe::<SurveillanceCamera, MapInit>(|world, camera, _| {
        update_camera_marker(world, camera);
    });
    world.subscribe::<SurveillanceCamera, MoveEvent>(|world, camera, event| {
        if !event.parent_changed() {
            update_camera_marker(world, camera);
            return;
        }
        let old_grid = event.old_parent.and_then(|parent| {
            if world.get::<astrocore_map::MapGrid>(parent).is_some() {
                Some(parent)
            } else {
                grid_of(world, parent)
            }
        });
        let new_grid = grid_of(world, camera);
        if old_grid != new_grid
            && let Some(old) = old_grid
            && !terminating_or_deleted(world, old)
        {
            remove_camera_marker(world, camera, old);
        }
        if new_grid.is_some_and(|g| !terminating_or_deleted(world, g)) {
            update_camera_marker(world, camera);
        }
    });
    world.subscribe::<SurveillanceCamera, DeviceReceiveFrequencyChanged>(|world, camera, _| {
        update_camera_marker(world, camera);
    });
    world.subscribe::<SurveillanceCamera, DeviceAddressChanged>(|world, camera, _| {
        update_camera_marker(world, camera);
    });
}
