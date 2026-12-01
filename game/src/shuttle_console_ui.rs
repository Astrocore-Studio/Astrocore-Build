//! Консоль шаттла на клиенте: пока игрок пилот, действует контекст ввода `shuttle` (клавиши
//! движения управляют шаттлом), иначе — `human`; окно консоли и радара — дальность и гриды в
//! её пределах с расстоянием на момент открытия; у консоли ещё стадия прыжка и, пока прыжок
//! доступен, кнопки прыжка к маякам. Образец — `ShuttleConsoleSystem` клиента,
//! `ShuttleConsoleBoundUserInterface`, `RadarConsoleBoundUserInterface`, `MapScreen`
//! (`UpdateState`, `IsFTLBlocked`), `DockingScreen` SS14 @ 2f4a2aad.
//!
//! Шлюзы своего грида — кнопками «Undock» у состыкованных и «Dock» к чужим шлюзам, к
//! которым можно пристыковаться (`DockingScreen`).
//! Гриды, скрытые IFF совсем, в списке не видны, без метки — без имени (`GetIFFLabel`).
//! Отличие: список гридов текстом вместо рисованного радара (`ShuttleNavControl`); лёгкие
//! гриды не отбрасываются (масса гридов считается на сервере); маяки —
//! кнопками с поворотом 0 вместо выбора на карте (`ShuttleMapControl`); шлюзы — кнопками
//! вместо выбора на рисунке стыковки (`ShuttleDockControl`).
//! Нет пока: радара, выбора точки и угла на карте, зон запрета на карте.

use astrocore_client::{Bindings, Game, UiAction, UiStyle, WindowKinds, spawn_button, spawn_label};
use astrocore_map::{MapGrid, Transform, TransformWorldExt};
use astrocore_net::ClientNet;
use astrocore_ui::{OpenUi, UiWorldExt};
use bevy::prelude::*;
use bevy_ecs::entity::Entity as GameEntity;
use bevy_ecs::world::World as GameWorld;

use crate::docking::can_dock_at;
use crate::examine::loc;
use crate::shuttles::FtlState;
use crate::shuttles::Pilot;
use crate::shuttles::console::{
    NavUiState, RADAR_CONSOLE_UI_KIND, SHUTTLE_CONSOLE_UI_KEY, SHUTTLE_CONSOLE_UI_KIND,
    ShuttleConsoleUiState,
};
use crate::shuttles::console_dock::{DockRequest, DockingPortState, DockingUiState, UndockRequest};
use crate::shuttles::console_ftl::ShuttleConsoleFtlBeacon;
use crate::shuttles::iff::{Iff, flags as iff_flags, get_iff_label};
use astrocore_math::{Angle, Vec2};
use astrocore_net::{NetEntities, NetEntity};

/// Контекст ввода по пилоту (`OnHandleState`, `HandlePilotShutdown`).
fn switch_context(game: Res<Game>, mut bindings: ResMut<Bindings>) {
    let world = &game.0;
    let piloting = world
        .resource::<ClientNet>()
        .attached
        .is_some_and(|entity| world.get::<Pilot>(entity).is_some());
    let active = bindings.contexts.active().to_owned();
    if piloting && active != "shuttle" {
        bindings.contexts.set_active("shuttle");
    } else if !piloting && active == "shuttle" {
        bindings.contexts.set_active("human");
    }
}

/// Гриды в пределах дальности от консоли: имя и расстояние, ближние первыми.
pub fn grids_in_range(world: &GameWorld, console: GameEntity, range: f32) -> Vec<(String, f32)> {
    let Some(origin) = world.world_transform(console) else {
        return Vec::new();
    };
    let own = world.get::<Transform>(console).and_then(Transform::grid);
    let mut grids: Vec<(String, f32)> = world
        .try_query::<(GameEntity, &MapGrid)>()
        .map(|mut q| q.iter(world).map(|(e, _)| e).collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .filter(|grid| Some(*grid) != own)
        // Скрытые совсем не видны, без метки — без имени (`CanDraw`, `GetIFFLabel`).
        .filter(|grid| {
            world
                .get::<Iff>(*grid)
                .is_none_or(|iff| iff.flags & iff_flags::HIDE == 0)
        })
        .filter_map(|grid| {
            let at = world.world_transform(grid)?;
            let distance = at.position.distance(origin.position);
            let label = get_iff_label(world, grid, false).unwrap_or_default();
            (distance <= range).then_some((label, distance))
        })
        .collect();
    grids.sort_by(|a, b| a.1.total_cmp(&b.1));
    grids
}

fn radar_window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let state = ui.state::<NavUiState>().unwrap_or_default();
    nav_lines(commands, content, ui, world, style, &state);
}

fn console_window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let state = ui.state::<ShuttleConsoleUiState>().unwrap_or_default();
    nav_lines(commands, content, ui, world, style, &state.nav);
    dock_lines(commands, content, ui, world, style, &state.dock);
    let map = &state.map;
    let label = loc(world, "shuttle-console-ftl-label", &[]);
    let ftl_state = loc(
        world,
        &format!("shuttle-console-ftl-state-{:?}", map.ftl_state),
        &[],
    );
    spawn_label(commands, content, style, &format!("{label}: {ftl_state}"));
    // Прыгать можно только из доступного состояния (`IsFTLBlocked`).
    if map.ftl_state != FtlState::Available {
        return;
    }
    let uid = ui.entity;
    let button = loc(world, "shuttle-console-ftl-button", &[]);
    for beacon in &map.destinations {
        let Some(target) = beacon.entity else {
            continue;
        };
        let message = ShuttleConsoleFtlBeacon {
            beacon: target,
            angle: 0.0,
        };
        spawn_button(
            commands,
            content,
            style,
            &format!("{button}: {}", beacon.name),
            UiAction::new(move |world| {
                world.send_ui_message(uid, SHUTTLE_CONSOLE_UI_KEY, &message);
            }),
        );
    }
}

/// Место и поворот шлюза на карте по его записи (`DockingPortState`).
fn port_placement(
    world: &GameWorld,
    grid: NetEntity,
    port: &DockingPortState,
) -> Option<(GameEntity, Vec2, Angle)> {
    let grid = world.get_resource::<NetEntities>()?.entity(grid)?;
    let map = world.get::<Transform>(grid)?.map()?;
    let at = world.world_transform(grid)?;
    Some((
        map,
        at.to_world(port.position),
        Angle(at.rotation.0 + port.angle),
    ))
}

/// Экран стыковки (`DockingScreen`): шлюзы своего грида, расстыковка, стыковка с чужими
/// шлюзами, к которым можно пристыковаться (`CanDock`).
fn dock_lines(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
    state: &DockingUiState,
) {
    let uid = ui.entity;
    let Some(own_grid) = world
        .get::<Transform>(ui.entity)
        .and_then(Transform::grid)
        .and_then(|grid| world.get::<NetEntity>(grid).copied())
    else {
        return;
    };
    let Some(own) = state.docks.get(&own_grid) else {
        return;
    };
    let label = loc(world, "shuttle-console-docks-label", &[]);
    spawn_label(commands, content, style, &label);
    let dock_text = loc(world, "shuttle-console-dock", &[]);
    let undock_text = loc(world, "shuttle-console-undock", &[]);
    for port in own {
        let Some(port_entity) = port.entity else {
            continue;
        };
        if port.connected() {
            let message = UndockRequest {
                dock_entity: port_entity,
            };
            spawn_button(
                commands,
                content,
                style,
                &format!("{undock_text}: {}", port.name),
                UiAction::new(move |world| {
                    world.send_ui_message(uid, SHUTTLE_CONSOLE_UI_KEY, &message);
                }),
            );
            continue;
        }
        let Some((map, position, rotation)) = port_placement(world, own_grid, port) else {
            continue;
        };
        for (grid, ports) in &state.docks {
            if *grid == own_grid {
                continue;
            }
            for other in ports.iter().filter(|other| !other.connected()) {
                let (Some(target), Some((other_map, other_position, other_rotation))) =
                    (other.entity, port_placement(world, *grid, other))
                else {
                    continue;
                };
                if !can_dock_at(
                    map,
                    position,
                    rotation,
                    other_map,
                    other_position,
                    other_rotation,
                ) {
                    continue;
                }
                let message = DockRequest {
                    dock_entity: port_entity,
                    target_dock_entity: target,
                };
                spawn_button(
                    commands,
                    content,
                    style,
                    &format!("{dock_text}: {} — {}", port.name, other.name),
                    UiAction::new(move |world| {
                        world.send_ui_message(uid, SHUTTLE_CONSOLE_UI_KEY, &message);
                    }),
                );
            }
        }
    }
}

fn nav_lines(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
    state: &NavUiState,
) {
    let range = state.max_range;
    spawn_label(commands, content, style, &format!("{range:.0} m"));
    for (name, distance) in grids_in_range(world, ui.entity, range) {
        spawn_label(
            commands,
            content,
            style,
            format!("{name} — {distance:.0} m").trim_start_matches(" — "),
        );
    }
}

/// Консоль шаттла и радар.
pub struct ShuttleConsoleUiPlugin;

impl Plugin for ShuttleConsoleUiPlugin {
    fn build(&self, app: &mut App) {
        let mut kinds = app.world_mut().resource_mut::<WindowKinds>();
        kinds.register(SHUTTLE_CONSOLE_UI_KIND, console_window);
        kinds.register(RADAR_CONSOLE_UI_KIND, radar_window);
        app.add_systems(Update, switch_context);
    }
}
