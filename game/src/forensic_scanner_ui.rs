//! Окно сканера криминалиста на клиенте: имя последнего снятия, списки следов, «распечатать»
//! (не раньше готовности принтера) и «очистить»; без снятия обе кнопки выключены. Образец —
//! `ForensicScannerMenu`, `ForensicScannerBoundUserInterface` клиента SS14 @ 2f4a2aad.

use astrocore_client::{Game, UiAction, UiStyle, WindowKinds, spawn_button, spawn_label};
use astrocore_ecs::GameTime;
use astrocore_net::ClientNet;
use astrocore_ui::{OpenUi, OpenUis, UiWorldExt};
use bevy::prelude::*;
use bevy_ecs::world::World as GameWorld;

use crate::examine::loc;
use crate::forensic_scanner::{
    FORENSIC_SCANNER_UI_KEY, ForensicScannerMessage, ForensicScannerState, report_text,
};

const KIND: &str = "ForensicScannerBoundUserInterface";
const DISABLED: Color = Color::srgb(0.45, 0.45, 0.5);

/// Время сервера на клиенте, с (по последнему применённому такту).
pub(crate) fn server_now(world: &GameWorld) -> f64 {
    let Some(time) = world.get_resource::<GameTime>() else {
        return 0.0;
    };
    match world.get_resource::<ClientNet>() {
        Some(net) => time.time_of(net.applied).as_secs_f64(),
        None => time.cur_time().as_secs_f64(),
    }
}

/// Можно ли печатать и очищать (`Update`, `FrameUpdate`).
pub fn buttons_enabled(world: &GameWorld, state: &ForensicScannerState) -> (bool, bool) {
    if state.last_scanned_name.is_empty() {
        return (false, false);
    }
    (state.print_ready_at <= server_now(world), true)
}

fn button(
    commands: &mut Commands,
    parent: Entity,
    style: &UiStyle,
    text: &str,
    enabled: bool,
    action: UiAction,
) {
    if enabled {
        spawn_button(commands, parent, style, text, action);
    } else {
        commands
            .spawn((ChildOf(parent), style.text(text, 14.0)))
            .insert(TextColor(DISABLED));
    }
}

fn window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let state = ui.state::<ForensicScannerState>().unwrap_or_default();
    let entity = ui.entity;
    let (print, clear) = buttons_enabled(world, &state);
    let row = commands
        .spawn((
            ChildOf(content),
            Node {
                column_gap: Val::Px(8.0),
                ..default()
            },
        ))
        .id();
    let send = |message: ForensicScannerMessage| {
        UiAction::new(move |world| {
            world.send_ui_message(entity, FORENSIC_SCANNER_UI_KEY, &message);
        })
    };
    button(
        commands,
        row,
        style,
        &loc(world, "forensic-scanner-interface-print", &[]),
        print,
        send(ForensicScannerMessage::Print),
    );
    button(
        commands,
        row,
        style,
        &loc(world, "forensic-scanner-interface-clear", &[]),
        clear,
        send(ForensicScannerMessage::Clear),
    );
    if state.last_scanned_name.is_empty() {
        spawn_label(
            commands,
            content,
            style,
            &loc(world, "forensic-scanner-interface-no-data", &[]),
        );
        return;
    }
    spawn_label(commands, content, style, &state.last_scanned_name);
    for line in report_text(world, &state).lines() {
        spawn_label(commands, content, style, line);
    }
}

/// Готовность принтера проверяется раз в секунду.
fn tick(mut game: ResMut<Game>, mut shown: Local<u64>) {
    let world = &mut game.0;
    let open = world
        .get_resource::<OpenUis>()
        .is_some_and(|o| o.list.iter().any(|ui| ui.kind == KIND));
    if !open {
        return;
    }
    let second = server_now(world) as u64;
    if *shown != second {
        *shown = second;
        if let Some(mut open) = world.get_resource_mut::<OpenUis>() {
            open.revision += 1;
        }
    }
}

/// Окно сканера криминалиста.
pub struct ForensicScannerUiPlugin;

impl Plugin for ForensicScannerUiPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .resource_mut::<WindowKinds>()
            .register(KIND, window);
        app.add_systems(Update, tick);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_wait_for_a_scan_and_the_printer() {
        let mut world = GameWorld::new();
        world.insert_resource(GameTime::default());
        let mut state = ForensicScannerState::default();
        assert_eq!(buttons_enabled(&world, &state), (false, false));
        state.last_scanned_name = "knife".into();
        assert_eq!(buttons_enabled(&world, &state), (true, true));
        state.print_ready_at = server_now(&world) + 5.0;
        assert_eq!(buttons_enabled(&world, &state), (false, true));
    }
}
