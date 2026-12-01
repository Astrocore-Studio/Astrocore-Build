//! Экран стыковки консоли шаттла: окно получает шлюзы всех гридов (имя, место у грида,
//! поворот, с каким гридом состыкован); пилот просит состыковать шлюз своего грида с чужим
//! или расстыковать шлюз. Отказ — всплывающее «Docking failed» у курсора. Образец —
//! `DockingSystem` (`OnRequestDock`, `OnRequestUndock`), `ShuttleConsoleSystem.GetAllDocks`,
//! `GetDockState`, `SharedDockingSystem.CanShuttleDock`, `DockingInterfaceState`,
//! `DockingPortState`, `DockRequestMessage`, `UndockRequestMessage` SS14 @ 2f4a2aad.
//!
//! Как в SS14: расстыковать можно любой состыкованный шлюз, даже не своего грида и с
//! `PreventPilot` (`CanShuttleUndock` не проверяется).
//! Нет пока: цветов и категорий шлюзов на радаре (`RadarColor`, `DockLegendCategory`),
//! консоли дрона.

use std::collections::BTreeMap;

use astrocore_loc::EntityNameWorldExt;
use astrocore_map::{Transform, TransformWorldExt};
use astrocore_math::Vec2;
use astrocore_net::{NetEntities, NetEntity};
use astrocore_ui::{BoundUiMessage, UiWorldExt};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use super::console::ShuttleConsole;
use super::mover::PreventPilot;
use crate::docking::{self, Docking};
use crate::examine::loc;
use crate::popups::{PopupType, PopupWorldExt};

/// Шлюз на экране стыковки (`DockingPortState`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DockingPortState {
    pub name: String,
    /// Место у грида.
    pub position: Vec2,
    pub angle: f32,
    pub entity: Option<NetEntity>,
    /// Грид, с которым состыкован (`GridDockedWith`).
    pub grid_docked_with: Option<NetEntity>,
}

impl DockingPortState {
    /// Состыкован ли (`Connected`).
    pub fn connected(&self) -> bool {
        self.grid_docked_with.is_some()
    }
}

/// Экран стыковки (`DockingInterfaceState`): шлюзы по гридам.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DockingUiState {
    pub docks: BTreeMap<NetEntity, Vec<DockingPortState>>,
}

/// Состыковать шлюзы (`DockRequestMessage`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DockRequest {
    pub dock_entity: NetEntity,
    pub target_dock_entity: NetEntity,
}

/// Расстыковать шлюз (`UndockRequestMessage`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UndockRequest {
    pub dock_entity: NetEntity,
}

fn net_of(world: &World, entity: Entity) -> Option<NetEntity> {
    world.get::<NetEntity>(entity).copied()
}

fn local_of(world: &World, net: NetEntity) -> Option<Entity> {
    world.get_resource::<NetEntities>()?.entity(net)
}

/// Шлюзы прямо на гридах (`GetAllDocks`), по порядку сущностей.
pub fn get_dock_state(world: &mut World) -> DockingUiState {
    let mut found: Vec<(Entity, Entity, Vec2, f32, Option<Entity>)> = world
        .query::<(Entity, &Docking, &Transform)>()
        .iter(world)
        .filter_map(|(entity, docking, transform)| {
            let grid = transform.grid()?;
            (world.parent(entity) == Some(grid)).then(|| {
                (
                    entity,
                    grid,
                    transform.local_position(),
                    transform.local_rotation().0,
                    docking.docked_with,
                )
            })
        })
        .collect();
    found.sort_by_key(|(entity, ..)| *entity);
    let mut state = DockingUiState::default();
    for (entity, grid, position, angle, docked_with) in found {
        let Some(grid_net) = net_of(world, grid) else {
            continue;
        };
        let grid_docked_with = docked_with
            .and_then(|other| world.get::<Transform>(other).and_then(Transform::grid))
            .and_then(|other_grid| net_of(world, other_grid));
        let port = DockingPortState {
            name: world.entity_name(entity),
            position,
            angle,
            entity: net_of(world, entity),
            grid_docked_with,
        };
        state.docks.entry(grid_net).or_default().push(port);
    }
    state
}

/// Может ли грид стыковаться (`CanShuttleDock`).
pub fn can_shuttle_dock(world: &World, shuttle: Option<Entity>) -> bool {
    shuttle.is_some_and(|shuttle| world.get::<PreventPilot>(shuttle).is_none())
}

fn fail(world: &mut World, actor: Entity, id: &str) {
    let text = loc(world, id, &[]);
    world.popup_cursor(&text, actor, PopupType::Small);
}

/// Состыковать по просьбе с консоли (`OnRequestDock`).
fn on_dock_request(world: &mut World, console: Entity, event: &mut BoundUiMessage<DockRequest>) {
    let actor = event.actor;
    let Some(console) = super::drone::get_drone_console(world, console) else {
        fail(world, actor, "shuttle-console-dock-fail");
        return;
    };
    let shuttle = world.get::<Transform>(console).and_then(Transform::grid);
    if !can_shuttle_dock(world, shuttle) {
        fail(world, actor, "shuttle-console-dock-fail");
        return;
    }
    let ours = local_of(world, event.message.dock_entity);
    let target = local_of(world, event.message.target_dock_entity);
    let (Some(ours), Some(target)) = (ours, target) else {
        fail(world, actor, "shuttle-console-dock-fail");
        return;
    };
    if world.get::<Docking>(ours).is_none() || world.get::<Docking>(target).is_none() {
        fail(world, actor, "shuttle-console-dock-fail");
        return;
    }
    // Свой шлюз должен быть на гриде консоли.
    if world.get::<Transform>(ours).and_then(Transform::grid) != shuttle {
        fail(world, actor, "shuttle-console-dock-fail");
        return;
    }
    if !docking::can_dock_ports(world, ours, target) {
        fail(world, actor, "shuttle-console-dock-fail");
        return;
    }
    docking::dock(world, ours, target);
}

/// Расстыковать по просьбе с консоли (`OnRequestUndock`).
fn on_undock_request(world: &mut World, _: Entity, event: &mut BoundUiMessage<UndockRequest>) {
    let actor = event.actor;
    let dock = local_of(world, event.message.dock_entity)
        .filter(|dock| world.get::<Docking>(*dock).is_some());
    let Some(dock) = dock else {
        fail(world, actor, "shuttle-console-undock-fail");
        return;
    };
    if !docking::can_undock(world, dock) {
        fail(world, actor, "shuttle-console-undock-fail");
        return;
    }
    docking::undock(world, dock);
}

pub(super) fn register(world: &mut World) {
    world.register_ui_message::<DockRequest>();
    world.register_ui_message::<UndockRequest>();
}

pub(super) fn install(world: &mut World) {
    use astrocore_ecs::EventWorldExt;
    world.subscribe::<ShuttleConsole, BoundUiMessage<DockRequest>>(on_dock_request);
    world.subscribe::<ShuttleConsole, BoundUiMessage<UndockRequest>>(on_undock_request);
}
