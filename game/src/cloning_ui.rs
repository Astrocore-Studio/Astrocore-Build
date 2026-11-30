//! Клонирование на клиенте. Окно консоли: сканер (нет / далеко / кто внутри и состояние,
//! кнопка «клонировать» только в готовности) и капсула (нет / далеко / активность разума и
//! кто внутри). Окно согласия «Вас клонируют» с кнопками «принять» и «отказаться». Образец —
//! `CloningConsoleBoundUserInterface`, `CloningConsoleWindow`, `AcceptCloningEui`,
//! `AcceptCloningWindow` клиента SS14 @ 2f4a2aad.
//!
//! Как в SS14: при далёком сканере или капсуле окно дальше не строится (ранний `return`).

use astrocore_client::{Game, UiAction, UiStyle, WindowKinds, spawn_button, spawn_label};
use astrocore_loc::LocArg;
use astrocore_net::NetEventWorldExt;
use astrocore_ui::{OpenUi, UiWorldExt};
use bevy::prelude::*;
use bevy_ecs::world::World as GameWorld;

use crate::cargo_ui::{button, column, text};
use crate::cloning_machines::{
    AcceptCloningChoice, CONSOLE_UI_KEY, ClientAcceptCloning, ClonerStatus, CloningConsoleButton,
    CloningConsoleButtonPressed, CloningConsoleState,
};

const KIND: &str = "CloningConsoleBoundUserInterface";
const PANEL: Color = Color::srgba(0.07, 0.08, 0.11, 0.97);

/// Строки окна и доступность кнопки (`CloningConsoleWindow.Populate`).
pub fn console_lines(world: &GameWorld, state: &CloningConsoleState) -> (Vec<String>, bool) {
    let mut lines = Vec::new();
    let mut can_clone = false;
    if state.scanner_connected {
        if !state.scanner_in_range {
            lines.push(text(world, "cloning-console-window-scanner-far-label", &[]));
            return (lines, false);
        }
        can_clone = state.cloning_status == ClonerStatus::Ready;
        let key = match state.cloning_status {
            ClonerStatus::NoClonerDetected => "cloning-console-component-msg-no-cloner",
            ClonerStatus::Ready => "cloning-console-component-msg-ready",
            ClonerStatus::ClonerOccupied => "cloning-console-component-msg-occupied",
            ClonerStatus::ScannerEmpty => "cloning-console-component-msg-empty",
            ClonerStatus::ScannerOccupantAlive => {
                "cloning-console-component-msg-scanner-occupant-alive"
            }
            ClonerStatus::OccupantMetaphyiscal => "cloning-console-component-msg-already-alive",
            ClonerStatus::NoMindDetected => "cloning-console-component-msg-no-mind",
        };
        lines.push(text(world, key, &[]));
        lines.push(match &state.scanner_body_info {
            Some(name) => text(
                world,
                "cloning-console-window-scanner-id",
                &[("scannerOccupantName", LocArg::from(name.clone()))],
            ),
            None => text(world, "cloning-console-window-id-blank", &[]),
        });
    } else {
        lines.push(text(
            world,
            "cloning-console-window-no-scanner-detected-label",
            &[],
        ));
    }
    if state.cloner_connected {
        if !state.cloner_in_range {
            lines.push(text(
                world,
                "cloning-console-window-clone-pod-far-label",
                &[],
            ));
            return (lines, can_clone);
        }
        let key = if state.mind_present {
            "cloning-console-mind-present-text"
        } else {
            "cloning-console-no-mind-activity-text"
        };
        lines.push(text(world, key, &[]));
        lines.push(match &state.cloner_body_info {
            Some(name) => text(
                world,
                "cloning-console-window-pod-id",
                &[("podOccupantName", LocArg::from(name.clone()))],
            ),
            None => text(world, "cloning-console-window-id-blank", &[]),
        });
    } else {
        lines.push(text(
            world,
            "cloning-console-window-no-clone-pod-detected-label",
            &[],
        ));
    }
    (lines, can_clone)
}

fn console_window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let console = ui.entity;
    let Some(state) = ui.state::<CloningConsoleState>() else {
        return;
    };
    let (lines, can_clone) = console_lines(world, &state);
    let list = column(commands, content);
    for line in lines {
        commands.spawn((ChildOf(list), style.text(line, 13.0)));
    }
    button(
        commands,
        content,
        style,
        &text(world, "cloning-console-window-clone-button-text", &[]),
        can_clone,
        UiAction::new(move |world| {
            world.send_ui_message(
                console,
                CONSOLE_UI_KEY,
                &CloningConsoleButtonPressed(CloningConsoleButton::Clone),
            );
        }),
    );
}

/// Ответ на предложение: закрыть окно и отправить выбор.
pub fn answer(world: &mut GameWorld, accept: bool) {
    world.insert_resource(ClientAcceptCloning { open: false });
    world.send_net_event_to_server(&AcceptCloningChoice { accept });
}

#[derive(Component)]
struct AcceptPanel;

fn draw_accept(
    mut commands: Commands,
    game: Res<Game>,
    style: Res<UiStyle>,
    panels: Query<Entity, With<AcceptPanel>>,
    mut shown: Local<bool>,
) {
    let world = &game.0;
    let open = world
        .get_resource::<ClientAcceptCloning>()
        .is_some_and(|state| state.open);
    if open == *shown {
        return;
    }
    *shown = open;
    for panel in &panels {
        commands.entity(panel).despawn();
    }
    if !open {
        return;
    }
    let panel = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Percent(38.0),
                top: Val::Px(200.0),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                padding: UiRect::all(Val::Px(12.0)),
                row_gap: Val::Px(8.0),
                ..default()
            },
            BackgroundColor(PANEL),
            GlobalZIndex(40),
            AcceptPanel,
        ))
        .id();
    spawn_label(
        &mut commands,
        panel,
        &style,
        &text(world, "accept-cloning-window-title", &[]),
    );
    spawn_label(
        &mut commands,
        panel,
        &style,
        &text(world, "accept-cloning-window-prompt-text-part", &[]),
    );
    let buttons = commands
        .spawn((
            ChildOf(panel),
            Node {
                column_gap: Val::Px(20.0),
                ..default()
            },
        ))
        .id();
    spawn_button(
        &mut commands,
        buttons,
        &style,
        &text(world, "accept-cloning-window-accept-button", &[]),
        UiAction::new(|world| answer(world, true)),
    );
    spawn_button(
        &mut commands,
        buttons,
        &style,
        &text(world, "accept-cloning-window-deny-button", &[]),
        UiAction::new(|world| answer(world, false)),
    );
}

/// Окна консоли клонирования и согласия.
pub struct CloningUiPlugin;

impl Plugin for CloningUiPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .resource_mut::<WindowKinds>()
            .register(KIND, console_window);
        app.add_systems(Update, draw_accept);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(status: ClonerStatus) -> CloningConsoleState {
        CloningConsoleState {
            scanner_body_info: Some("Urist".into()),
            cloner_body_info: None,
            mind_present: false,
            cloning_status: status,
            scanner_connected: true,
            scanner_in_range: true,
            cloner_connected: true,
            cloner_in_range: true,
        }
    }

    #[test]
    fn clone_button_only_when_ready() {
        let world = crate::testing::world_with("");
        let (lines, ready) = console_lines(&world, &state(ClonerStatus::Ready));
        assert!(ready);
        assert_eq!(lines.len(), 4);
        assert!(!console_lines(&world, &state(ClonerStatus::ScannerEmpty)).1);
        // Далёкий сканер — окно дальше не строится.
        let mut far = state(ClonerStatus::Ready);
        far.scanner_in_range = false;
        let (lines, ready) = console_lines(&world, &far);
        assert_eq!(lines.len(), 1);
        assert!(!ready);
    }
}
