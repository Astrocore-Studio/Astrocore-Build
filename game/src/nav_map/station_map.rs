//! Карта станции: предмет или стенной экран с окном навигационной карты; грид карты —
//! выбранный при появлении (у карты оперативников — самый большой грид станции-цели,
//! иначе — станции на этой же карте мира) или грид, на котором стоит карта; открытие тратит
//! заряд батареи; окно закрывается, когда смотрящий сменил родителя. Образец —
//! `StationMapSystem` (сервер), `StationMapComponent`, `StationMapUserComponent`,
//! `NukeopsStationMapComponent`, `ChooseStationMapEvent` SS14 @ 2f4a2aad.
//!
//! Как в SS14: окно открывается и без заряда — заряд лишь не тратится и смотрящий не
//! запоминается.

use astrocore_ecs::{EventWorldExt, MapInit};
use astrocore_map::{EntParentChanged, Map, Transform};
use astrocore_net::{NetComponent, NetEntities, NetEntity, NetError, WriteContext};
use astrocore_ui::{BoundUiClosed, BoundUiOpened, UiWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

/// Ключ окна карты (`StationMapUiKey.Key`).
pub const STATION_MAP_UI_KEY: &str = "enum.StationMapUiKey.Key";
/// Вид окна карты на клиенте.
pub const STATION_MAP_UI_KIND: &str = "StationMapBoundUserInterface";

fn yes() -> bool {
    true
}

/// Карта станции (`StationMapComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StationMap {
    /// Показывать ли место самой карты.
    #[serde(default = "yes")]
    pub show_location: bool,
    /// Выбрать грид при появлении на карте мира.
    #[serde(default)]
    pub initialize_with_station: bool,
    #[serde(skip)]
    pub target_grid: Option<Entity>,
}

impl Default for StationMap {
    fn default() -> Self {
        Self {
            show_location: true,
            initialize_with_station: false,
            target_grid: None,
        }
    }
}

impl NetComponent for StationMap {
    const NAME: &'static str = "StationMap";
    const DEFERRED: bool = true;

    fn write(&self, world: &World, _: Entity, _: &WriteContext, out: &mut Vec<u8>) {
        let target = self
            .target_grid
            .and_then(|grid| world.get::<NetEntity>(grid).copied());
        if let Ok(bytes) = postcard::to_extend(&(self.show_location, target), std::mem::take(out)) {
            *out = bytes;
        }
    }

    fn apply(world: &mut World, entity: Entity, bytes: &[u8]) -> Result<(), NetError> {
        let (show_location, target): (bool, Option<NetEntity>) = postcard::from_bytes(bytes)?;
        let target_grid = target.and_then(|net| world.get_resource::<NetEntities>()?.entity(net));
        let mut comp = world.get::<StationMap>(entity).cloned().unwrap_or_default();
        comp.show_location = show_location;
        comp.target_grid = target_grid;
        world.entity_mut(entity).insert(comp);
        Ok(())
    }
}

/// Кто смотрит на карту (`StationMapUserComponent`).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct StationMapUser {
    pub map: Entity,
}

/// Карта оперативников показывает станцию-цель (`NukeopsStationMapComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NukeopsStationMap {}

/// Выбор грида карты (`ChooseStationMapEvent`). На карте.
#[derive(Debug, Clone, Default)]
pub struct ChooseStationMap {
    pub target_grid: Option<Entity>,
    pub handled: bool,
}

fn set_target(world: &mut World, map: Entity, grid: Option<Entity>) {
    if let Some(mut comp) = world.get_mut::<StationMap>(map) {
        comp.target_grid = grid;
    }
}

/// Грид карты при появлении (`OnMapInit`).
fn on_map_init(world: &mut World, map: Entity) {
    if !world
        .get::<StationMap>(map)
        .is_some_and(|c| c.initialize_with_station)
    {
        return;
    }
    let mut event = ChooseStationMap::default();
    world.raise(map, &mut event);
    if event.handled {
        set_target(world, map, event.target_grid);
        return;
    }
    let Some(world_map) = world.get::<Transform>(map).and_then(Transform::map) else {
        return;
    };
    if let Some(station) = crate::stations::station_in_map(world, world_map) {
        let grid = crate::emergency_shuttle::largest_grid(world, station);
        set_target(world, map, grid);
    }
}

/// Карта оперативников (`OnNukeOpsStationMap`): без цели — без запасной карты.
fn on_nukeops_choose(world: &mut World, event: &mut ChooseStationMap) {
    event.handled = true;
    for rule in crate::nukeops::rule::active_rules(world) {
        let Some(station) = world
            .get::<crate::nukeops::NukeopsRule>(rule)
            .and_then(|r| r.target_station)
        else {
            continue;
        };
        event.target_grid = crate::emergency_shuttle::largest_grid(world, station);
        return;
    }
}

/// Выбрана станция-цель (`OnNukeopsStationSelected`): карты оперативников на карте мира
/// правила показывают её.
fn on_nukeops_target_selected(world: &mut World, rule: Entity, station: Option<Entity>) {
    let Some(station) = station else {
        return;
    };
    let Some(rule_map) = world
        .get::<crate::rule_grids::RuleGrids>(rule)
        .and_then(|g| g.map)
    else {
        return;
    };
    let mut maps: Vec<Entity> = world
        .query_filtered::<Entity, (
            bevy_ecs::query::With<NukeopsStationMap>,
            bevy_ecs::query::With<StationMap>,
        )>()
        .iter(world)
        .collect();
    maps.sort();
    for map in maps {
        let on_rule_map = world
            .get::<Transform>(map)
            .and_then(Transform::map)
            .and_then(|m| world.get::<Map>(m))
            .is_some_and(|m| m.id == rule_map);
        if !on_rule_map {
            continue;
        }
        let grid = crate::emergency_shuttle::largest_grid(world, station);
        set_target(world, map, grid);
    }
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<StationMap, MapInit>(|world, map, _| on_map_init(world, map));
    world.subscribe::<StationMap, BoundUiOpened>(|world, map, event| {
        if event.key != STATION_MAP_UI_KEY {
            return;
        }
        let actor = event.actor;
        if !crate::power_cell::try_use_activatable_charge(world, map, Some(actor)) {
            return;
        }
        world.entity_mut(actor).insert(StationMapUser { map });
    });
    world.subscribe::<StationMap, BoundUiClosed>(|world, _, event| {
        if event.key != STATION_MAP_UI_KEY {
            return;
        }
        let actor = event.actor;
        if let Ok(mut actor) = world.get_entity_mut(actor) {
            actor.remove::<StationMapUser>();
        }
    });
    world.subscribe::<StationMapUser, EntParentChanged>(|world, user, _| {
        if let Some(map) = world.get::<StationMapUser>(user).map(|u| u.map) {
            world.close_ui(map, STATION_MAP_UI_KEY, user);
        }
    });
    world.subscribe::<NukeopsStationMap, ChooseStationMap>(|world, _, event| {
        on_nukeops_choose(world, event);
    });
    world.subscribe_broadcast::<crate::nukeops::NukeopsTargetStationSelected>(|world, event| {
        let (rule, station) = (event.rule, event.target_station);
        on_nukeops_target_selected(world, rule, station);
    });
}
