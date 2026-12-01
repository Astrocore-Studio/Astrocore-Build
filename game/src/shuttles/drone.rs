//! Консоль дрона: консоль, которая управляет не своим гридом, а шаттлом своей станции с
//! нужным компонентом (консоль карго — шаттлом с `CargoShuttle`). Окно, прыжки и стыковка
//! такой консоли идут через найденную консоль шаттла; пока окно открыто, консоль помнит её,
//! и пилот ведёт тот шаттл. Образец — `ShuttleConsoleSystem.Drone` (`GetDroneConsole`,
//! `RefreshDroneConsoles`, `OnDronePilotConsoleOpen`, `OnDronePilotConsoleClose`,
//! `OnCargoGetConsole`, `GetShuttleConsole`), `DroneConsoleComponent`, `ConsoleShuttleEvent`
//! SS14 @ 2f4a2aad.
//!
//! Как в SS14: подходит первая консоль шаттла на гриде станции, где есть любой из компонентов;
//! пилот ведёт шаттл только по запомненной консоли — после закрытия окна последним
//! игроком она забывается, и ввод никуда не идёт; дальность радара в окне — у найденной
//! консоли.
//! Отличие: подмена консоли — функция, а не событие `ConsoleShuttleEvent` (его слушает
//! только консоль дрона); консоли перебираются по порядку сущностей.

use astrocore_data::DataNode;
use astrocore_ecs::EventWorldExt;
use astrocore_map::Transform;
use astrocore_ui::{BoundUiClosed, UserInterface};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use super::console::{SHUTTLE_CONSOLE_UI_KEY, ShuttleConsole};
use crate::activatable_ui::AfterActivatableUiOpen;
use crate::stations::{StationMember, owning_station};
use crate::whitelist::has_component_named;

/// Консоль дрона (`DroneConsoleComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DroneConsole {
    /// Записи `- type: …` (`ComponentRegistry`): компоненты грида шаттла.
    pub components: Vec<DataNode>,
    /// Консоль шаттла, через которую работает эта (`Entity`).
    #[serde(default, skip)]
    pub entity: Option<Entity>,
}

impl DroneConsole {
    fn component_names(&self) -> impl Iterator<Item = &str> {
        self.components
            .iter()
            .filter_map(|entry| entry.get("type").and_then(DataNode::as_str))
    }
}

/// Консоль, за которую работает эта: у консоли дрона — найденная консоль шаттла, у прочих —
/// она сама (`GetDroneConsole`).
pub fn get_drone_console(world: &World, console: Entity) -> Option<Entity> {
    if world.get::<DroneConsole>(console).is_some() {
        return get_shuttle_console(world, console);
    }
    Some(console)
}

/// Запомненная консоль пилота: у консоли дрона — `Entity`, у прочих — она сама
/// (`MoverController.HandleShuttleMovement`).
pub fn piloted_console(world: &World, console: Entity) -> Option<Entity> {
    match world.get::<DroneConsole>(console) {
        Some(drone) => drone.entity,
        None => Some(console),
    }
}

/// Консоль шаттла станции с нужным компонентом грида (`GetShuttleConsole`).
fn get_shuttle_console(world: &World, console: Entity) -> Option<Entity> {
    let drone = world.get::<DroneConsole>(console)?;
    let station = owning_station(world, console)?;
    let mut consoles: Vec<(Entity, Entity)> = world
        .try_query_filtered::<(Entity, &Transform), bevy_ecs::query::With<ShuttleConsole>>()?
        .iter(world)
        .filter_map(|(entity, transform)| transform.grid().map(|grid| (entity, grid)))
        .collect();
    consoles.sort();
    consoles.into_iter().find_map(|(entity, grid)| {
        let member = world.get::<StationMember>(grid)?;
        if member.station != station {
            return None;
        }
        drone
            .component_names()
            .any(|name| has_component_named(world, grid, name))
            .then_some(entity)
    })
}

/// Обновить консоль каждой консоли дрона (`RefreshDroneConsoles`).
pub fn refresh_drone_consoles(world: &mut World) {
    let mut drones: Vec<Entity> = world
        .query_filtered::<Entity, bevy_ecs::query::With<DroneConsole>>()
        .iter(world)
        .collect();
    drones.sort();
    for drone in drones {
        let entity = get_shuttle_console(world, drone);
        if let Some(mut comp) = world.get_mut::<DroneConsole>(drone) {
            comp.entity = entity;
        }
    }
}

pub(super) fn register(world: &mut World) {
    use astrocore_ecs::RegistryWorldExt;
    world.register_data_component::<DroneConsole>();
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<DroneConsole, AfterActivatableUiOpen>(|world, console, _| {
        let entity = get_shuttle_console(world, console);
        if let Some(mut comp) = world.get_mut::<DroneConsole>(console) {
            comp.entity = entity;
        }
    });
    world.subscribe::<DroneConsole, BoundUiClosed>(|world, console, event| {
        if event.key != SHUTTLE_CONSOLE_UI_KEY {
            return;
        }
        // Только если окно закрыл последний.
        let open = world
            .get::<UserInterface>(console)
            .is_some_and(|ui| !ui.actors(&event.key).is_empty());
        if !open && let Some(mut comp) = world.get_mut::<DroneConsole>(console) {
            comp.entity = None;
        }
    });
}
