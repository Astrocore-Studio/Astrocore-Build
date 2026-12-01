//! Окно «вас вернули» на клиенте: заголовок, пояснение и «Понятно». Образец —
//! `DeconvertedMenu`, `DeconvertedEui` клиента SS14 @ 2f4a2aad.

use astrocore_client::{Game, UiAction, UiStyle, spawn_button, spawn_label};
use bevy::prelude::*;

use crate::examine::loc;
use crate::revolution::ClientDeconverted;

const PANEL: Color = Color::srgba(0.07, 0.08, 0.11, 0.97);

#[derive(Component)]
struct DeconvertedPanel;

fn draw(
    mut commands: Commands,
    game: Res<Game>,
    style: Res<UiStyle>,
    panels: Query<Entity, With<DeconvertedPanel>>,
    mut shown: Local<bool>,
) {
    let world = &game.0;
    let open = world
        .get_resource::<ClientDeconverted>()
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
                left: Val::Percent(36.0),
                top: Val::Px(200.0),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                padding: UiRect::all(Val::Px(12.0)),
                row_gap: Val::Px(8.0),
                ..default()
            },
            BackgroundColor(PANEL),
            GlobalZIndex(40),
            DeconvertedPanel,
        ))
        .id();
    for key in ["rev-deconverted-title", "rev-deconverted-text"] {
        spawn_label(&mut commands, panel, &style, &loc(world, key, &[]));
    }
    spawn_button(
        &mut commands,
        panel,
        &style,
        &loc(world, "rev-deconverted-confirm", &[]),
        UiAction::new(|world| {
            world.insert_resource(ClientDeconverted { open: false });
        }),
    );
}

/// Окно «вас вернули».
pub struct RevolutionUiPlugin;

impl Plugin for RevolutionUiPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, draw);
    }
}
