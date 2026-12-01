//! Окно декларатора войны на клиенте: поле текста объявления, кнопка войны (после
//! объявления выключена), строка состояния (возможно, невозможно, объявлено) и пояснение
//! или отсчёт: сколько осталось объявить войну или сколько шаттл ещё будет стоять.
//! Образец — `WarDeclaratorWindow`, `WarDeclaratorBoundUserInterface` клиента SS14 @ 2f4a2aad.
//!
//! Как в SS14: пока ответа нет, окно пусто, а кнопка зовётся «попробовать объявить войну»;
//! вышедший отсчёт показывает «время вышло».
//! Отличие: цвет состояния — зелёный, красный или жёлтый вместо классов стиля.

use astrocore_client::{Game, UiAction, UiStyle, WindowKinds, spawn_button, spawn_label};
use astrocore_loc::LocArg;
use astrocore_ui::{OpenUi, OpenUis, UiWorldExt};
use bevy::prelude::*;
use bevy_ecs::world::World as GameWorld;

use crate::examine::loc;
use crate::forensic_scanner_ui::server_now;
use crate::nukeops::war::{
    WAR_DECLARATOR_UI_KEY, WAR_DECLARATOR_UI_KIND, WarConditionStatus, WarDeclaratorActivate,
    WarDeclaratorUiState,
};

const POSITIVE: Color = Color::srgb(0.2, 0.8, 0.2);
const NEGATIVE: Color = Color::srgb(0.9, 0.2, 0.2);
const HIGHLIGHT: Color = Color::srgb(1.0, 0.85, 0.2);
const DISABLED: Color = Color::srgb(0.45, 0.45, 0.5);

/// `мм:сс`.
fn minutes_seconds(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    format!("{:02}:{:02}", total / 60, total % 60)
}

/// Состояние, его цвет, пояснение и надпись кнопки (`UpdateStatus`, `UpdateTimer`).
pub fn status_text(
    world: &GameWorld,
    state: &WarDeclaratorUiState,
    now: f64,
) -> Option<(String, Color, String, String)> {
    let status = state.status?;
    let text = |key: &str| loc(world, key, &[]);
    let timer = |seconds: f64| {
        loc(
            world,
            "war-declarator-boost-timer",
            &[("time", LocArg::from(minutes_seconds(seconds)))],
        )
    };
    let mut button = text("war-declarator-ui-try-war-button");
    let impossible = |info: &str| {
        (
            text("war-declarator-boost-impossible"),
            NEGATIVE,
            text(info),
        )
    };
    let (label, color, info) = match status {
        WarConditionStatus::WarReady => {
            let left = state.shuttle_disabled_time - now;
            let info = if left > 0.0 {
                timer(left)
            } else {
                text("war-declarator-conditions-ready")
            };
            (text("war-declarator-boost-declared"), HIGHLIGHT, info)
        }
        WarConditionStatus::YesWar => {
            button = text("war-declarator-ui-war-button");
            let left = state.end_time - now;
            if left > 0.0 {
                (text("war-declarator-boost-possible"), POSITIVE, timer(left))
            } else {
                impossible("war-declarator-conditions-time-out")
            }
        }
        WarConditionStatus::NoWarSmallCrew => impossible("war-declarator-conditions-small-crew"),
        WarConditionStatus::NoWarShuttleDeparted => {
            impossible("war-declarator-conditions-left-outpost")
        }
        WarConditionStatus::NoWarTimeout => impossible("war-declarator-conditions-time-out"),
        WarConditionStatus::NoWarUnknown => impossible("war-declarator-conditions-unknown"),
    };
    Some((label, color, info, button))
}

fn window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let state = ui.state::<WarDeclaratorUiState>().unwrap_or_default();
    let entity = ui.entity;
    spawn_label(
        commands,
        content,
        style,
        &loc(world, "war-declarator-ui-header", &[]),
    );
    crate::text_field_ui::spawn_text_field(
        commands,
        content,
        world,
        style,
        WAR_DECLARATOR_UI_KIND,
        &loc(world, "war-declarator-message-placeholder", &[]),
    );
    let shown = status_text(world, &state, server_now(world));
    let button = shown.as_ref().map_or_else(
        || loc(world, "war-declarator-ui-try-war-button", &[]),
        |s| s.3.clone(),
    );
    if state.status == Some(WarConditionStatus::WarReady) {
        commands
            .spawn((ChildOf(content), style.text(button, 14.0)))
            .insert(TextColor(DISABLED));
    } else {
        spawn_button(
            commands,
            content,
            style,
            &button,
            UiAction::new(move |world| {
                let text = crate::text_field_ui::take_text(world, WAR_DECLARATOR_UI_KIND);
                world.send_ui_message(entity, WAR_DECLARATOR_UI_KEY, &WarDeclaratorActivate(text));
            }),
        );
    }
    if let Some((label, color, info, _)) = shown {
        commands
            .spawn((ChildOf(content), style.text(label, 14.0)))
            .insert(TextColor(color));
        spawn_label(commands, content, style, &info);
    }
}

/// Отсчёт перерисовывается раз в секунду.
fn tick(mut game: ResMut<Game>, mut shown: Local<u64>) {
    let world = &mut game.0;
    let open = world
        .get_resource::<OpenUis>()
        .is_some_and(|o| o.list.iter().any(|ui| ui.kind == WAR_DECLARATOR_UI_KIND));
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

/// Окно декларатора войны.
pub struct WarDeclaratorUiPlugin;

impl Plugin for WarDeclaratorUiPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .resource_mut::<WindowKinds>()
            .register(WAR_DECLARATOR_UI_KIND, window);
        app.add_systems(Update, tick);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_status_counts_down_and_times_out() {
        let world = GameWorld::new();
        let mut state = WarDeclaratorUiState::default();
        assert!(status_text(&world, &state, 0.0).is_none());
        state.status = Some(WarConditionStatus::YesWar);
        state.end_time = 75.0;
        let (label, _, info, button) = status_text(&world, &state, 0.0).unwrap();
        assert_eq!(label, "war-declarator-boost-possible");
        assert_eq!(info, "war-declarator-boost-timer");
        assert_eq!(button, "war-declarator-ui-war-button");
        let (label, _, info, _) = status_text(&world, &state, 80.0).unwrap();
        assert_eq!(label, "war-declarator-boost-impossible");
        assert_eq!(info, "war-declarator-conditions-time-out");
        state.status = Some(WarConditionStatus::WarReady);
        state.shuttle_disabled_time = 10.0;
        let (_, _, info, _) = status_text(&world, &state, 20.0).unwrap();
        assert_eq!(info, "war-declarator-conditions-ready");
        assert_eq!(minutes_seconds(75.0), "01:15");
    }
}
