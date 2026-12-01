//! Гриды правила раунда: правило, загрузившее карту, запоминает её и гриды; выбор
//! антагонистов ищет места появления на этих гридах — точки появления по белому списку
//! правила, а точки для антагонистов — только для своих. Образец — `RuleGridsSystem`,
//! `RuleGridsComponent`, `RuleLoadedGridsEvent`, `AntagGridSpawnPointComponent` SS14 @ 2f4a2aad.
//!
//! Как в SS14: гриды второй карты того же правила не запоминаются.

use std::collections::BTreeSet;

use astrocore_ecs::{EventWorldExt, RegistryWorldExt};
use astrocore_map::{MapId, Transform, TransformWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::antag_selection::AntagSelectLocation;
use crate::station_spawning::SpawnPoint;
use crate::whitelist::EntityWhitelist;

/// Гриды, загруженные правилом (`RuleGridsComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RuleGrids {
    #[serde(skip)]
    pub map: Option<MapId>,
    #[serde(skip)]
    pub map_grids: Vec<Entity>,
    /// Какие точки появления подходят антагонистам.
    pub spawner_whitelist: Option<EntityWhitelist>,
}

/// Точка появления только для своих антагонистов (`AntagGridSpawnPointComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AntagGridSpawnPoint {
    pub whitelist: BTreeSet<String>,
}

/// Правило загрузило гриды (`RuleLoadedGridsEvent`). На правиле.
#[derive(Debug, Clone)]
pub struct RuleLoadedGrids {
    pub map: MapId,
    pub grids: Vec<Entity>,
}

fn on_loaded_grids(world: &mut World, rule: Entity, event: &mut RuleLoadedGrids) {
    let Some(mut comp) = world.get_mut::<RuleGrids>(rule) else {
        return;
    };
    if comp.map.is_some_and(|map| map != event.map) {
        eprintln!(
            "правило загрузило гриды на второй карте {:?}: пропущены",
            event.map
        );
        return;
    }
    comp.map = Some(event.map);
    comp.map_grids.extend(event.grids.iter().copied());
}

/// Места антагонистов на гридах правила (`OnSelectLocation`).
fn on_select_location(world: &mut World, rule: Entity, event: &mut AntagSelectLocation) {
    let Some(comp) = world.get::<RuleGrids>(rule).cloned() else {
        return;
    };
    let points: Vec<Entity> = world
        .query::<(Entity, &SpawnPoint)>()
        .iter(world)
        .map(|(e, _)| e)
        .collect();
    for point in points {
        let Some(transform) = world.get::<Transform>(point) else {
            continue;
        };
        let map = transform
            .map()
            .and_then(|m| world.get::<astrocore_map::Map>(m));
        if map.map(|m| m.id) != comp.map {
            continue;
        }
        if !transform
            .grid()
            .is_some_and(|g| comp.map_grids.contains(&g))
        {
            continue;
        }
        if comp
            .spawner_whitelist
            .as_ref()
            .is_some_and(|w| !w.is_valid(world, point))
        {
            continue;
        }
        if let Some(own) = world.get::<AntagGridSpawnPoint>(point)
            && !own.whitelist.contains(&event.antag.id)
        {
            continue;
        }
        if let Some(at) = world.map_coordinates(point) {
            event.coordinates.push(at);
        }
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<RuleGrids>();
    world.register_data_component::<AntagGridSpawnPoint>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<RuleGrids, RuleLoadedGrids>(on_loaded_grids);
    world.subscribe::<RuleGrids, AntagSelectLocation>(on_select_location);
}
