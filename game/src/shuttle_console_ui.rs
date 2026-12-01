//! Консоль шаттла на клиенте: пока игрок пилот, действует контекст ввода `shuttle` (клавиши
//! движения управляют шаттлом), иначе — `human`; окно консоли и радара — дальность и гриды в
//! её пределах с расстоянием на момент открытия; у консоли ещё стадия прыжка и, пока прыжок
//! доступен, кнопки прыжка к маякам. Образец — `ShuttleConsoleSystem` клиента,
//! `ShuttleConsoleBoundUserInterface`, `RadarConsoleBoundUserInterface`, `MapScreen`
//! (`UpdateState`, `IsFTLBlocked`) SS14 @ 2f4a2aad.
//!
//! Отличие: список гридов текстом вместо рисованного радара (`ShuttleNavControl`); маяки —
//! кнопками с поворотом 0 вместо выбора на карте (`ShuttleMapControl`).
//! Нет пока: радара, выбора точки и угла на карте, зон запрета на карте, экрана стыковки
//! (вместе со стыковкой).

use astrocore_client::{Bindings, Game, UiAction, UiStyle, WindowKinds, spawn_button, spawn_label};
use astrocore_loc::EntityNameWorldExt;
use astrocore_map::{MapGrid, Transform, TransformWorldExt};
use astrocore_net::ClientNet;
use astrocore_ui::{OpenUi, UiWorldExt};
use bevy::prelude::*;
use bevy_ecs::entity::Entity as GameEntity;
use bevy_ecs::world::World as GameWorld;

use crate::examine::loc;
use crate::shuttles::FtlState;
use crate::shuttles::Pilot;
use crate::shuttles::console::{
    NavUiState, RADAR_CONSOLE_UI_KIND, SHUTTLE_CONSOLE_UI_KEY, SHUTTLE_CONSOLE_UI_KIND,
    ShuttleConsoleUiState,
};
use crate::shuttles::console_ftl::ShuttleConsoleFtlBeacon;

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
        .filter_map(|grid| {
            let at = world.world_transform(grid)?;
            let distance = at.position.distance(origin.position);
            (distance <= range).then(|| (world.entity_name(grid), distance))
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
            &format!("{name} — {distance:.0} m"),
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
