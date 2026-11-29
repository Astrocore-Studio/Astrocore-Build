//! Окно гриндера на клиенте: слева — автоматический режим (кнопка перебирает «выкл»,
//! «измельчить», «выжать») и ручной запуск (недоступен, пока машина работает, без питания,
//! без мензурки или если что-то в камере не подходит; идущая программа подсвечена), посередине
//! — камера (нажатие вынимает предмет) с кнопкой выгрузки, справа — содержимое мензурки с
//! кнопкой «вынуть мензурку». Образец — `ReagentGrinderBoundUserInterface`, `GrinderMenu`
//! клиента SS14 @ 2f4a2aad.

use astrocore_client::{UiAction, UiStyle, WindowKinds, spawn_button, spawn_label};
use astrocore_ui::{OpenUi, UiWorldExt};
use bevy::prelude::*;
use bevy_ecs::world::World as GameWorld;

use crate::chem_master_ui::reagent_name;
use crate::examine::loc;
use crate::item_slots::ItemSlotButtonPressed;
use crate::reagent_grinder::{
    BEAKER_SLOT, GrinderAutoMode, GrinderProgram, ReagentGrinderEjectChamberAll,
    ReagentGrinderEjectChamberContent, ReagentGrinderStart, ReagentGrinderToggleAutoMode,
    ReagentGrinderUiState, UI_KEY,
};

const KIND: &str = "ReagentGrinderBoundUserInterface";
const DISABLED: Color = Color::srgba(0.12, 0.12, 0.14, 1.0);
const DIM: Color = Color::srgb(0.6, 0.6, 0.65);
/// Идущая программа (`Color.Green`).
const RUNNING: Color = Color::srgb(0.0, 0.5, 0.0);
const BOX: Color = Color::srgb(0.106, 0.106, 0.118);

fn disabled_button(commands: &mut Commands, parent: Entity, style: &UiStyle, text: &str) -> Entity {
    let node = commands
        .spawn((
            ChildOf(parent),
            Node {
                padding: UiRect::axes(Val::Px(10.0), Val::Px(4.0)),
                margin: UiRect::top(Val::Px(6.0)),
                ..default()
            },
            BackgroundColor(DISABLED),
        ))
        .id();
    commands
        .spawn((ChildOf(node), style.text(text, 14.0)))
        .insert(TextColor(DIM));
    node
}

/// Кнопка: доступная или серая.
fn button(
    commands: &mut Commands,
    parent: Entity,
    style: &UiStyle,
    text: &str,
    enabled: bool,
    action: UiAction,
) -> Entity {
    if enabled {
        spawn_button(commands, parent, style, text, action)
    } else {
        disabled_button(commands, parent, style, text)
    }
}

fn column(commands: &mut Commands, parent: Entity, width: f32) -> Entity {
    commands
        .spawn((
            ChildOf(parent),
            Node {
                flex_direction: FlexDirection::Column,
                min_width: Val::Px(width),
                row_gap: Val::Px(4.0),
                padding: UiRect::all(Val::Px(6.0)),
                ..default()
            },
        ))
        .id()
}

/// Подпись кнопки автоматического режима.
pub fn auto_mode_text(world: &GameWorld, mode: GrinderAutoMode) -> String {
    let key = match mode {
        GrinderAutoMode::Grind => "grinder-menu-grind-button",
        GrinderAutoMode::Juice => "grinder-menu-juice-button",
        GrinderAutoMode::Off => "grinder-menu-auto-button-off",
    };
    loc(world, key, &[])
}

/// Строки мензурки: «количество название» или «пусто»; без мензурки — ничего.
pub fn beaker_lines(world: &GameWorld, state: &ReagentGrinderUiState) -> Vec<String> {
    let Some(reagents) = &state.beaker else {
        return Vec::new();
    };
    if reagents.is_empty() {
        return vec![loc(world, "grinder-menu-beaker-content-box-is-empty", &[])];
    }
    reagents
        .iter()
        .map(|(id, quantity)| format!("{quantity} {}", reagent_name(world, id)))
        .collect()
}

fn window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let entity = ui.entity;
    let state = ui.state::<ReagentGrinderUiState>().unwrap_or_default();
    let has_beaker = state.beaker.is_some();
    let body = commands
        .spawn((
            ChildOf(content),
            Node {
                column_gap: Val::Px(12.0),
                ..default()
            },
        ))
        .id();
    let controls = column(commands, body, 100.0);
    spawn_label(
        commands,
        controls,
        style,
        &loc(world, "grinder-menu-auto-label", &[]),
    );
    spawn_button(
        commands,
        controls,
        style,
        &auto_mode_text(world, state.auto_mode),
        UiAction::new(move |world| {
            world.send_ui_message(entity, UI_KEY, &ReagentGrinderToggleAutoMode);
        }),
    );
    spawn_label(
        commands,
        controls,
        style,
        &loc(world, "grinder-menu-manual-label", &[]),
    );
    let runs = [
        (
            GrinderProgram::Grind,
            "grinder-menu-grind-button",
            state.can_grind,
        ),
        (
            GrinderProgram::Juice,
            "grinder-menu-juice-button",
            state.can_juice,
        ),
    ];
    for (program, key, can) in runs {
        let enabled = !state.active && can && state.powered && has_beaker;
        let node = button(
            commands,
            controls,
            style,
            &loc(world, key, &[]),
            enabled,
            UiAction::new(move |world| {
                world.send_ui_message(entity, UI_KEY, &ReagentGrinderStart { program });
            }),
        );
        if state.program == Some(program) {
            commands.entity(node).insert(BackgroundColor(RUNNING));
        }
    }

    let chamber = column(commands, body, 220.0);
    commands.entity(chamber).insert(BackgroundColor(BOX));
    spawn_label(
        commands,
        chamber,
        style,
        &loc(world, "grinder-menu-chamber-content-box-label", &[]),
    );
    for (net, name) in &state.chamber {
        let net = *net;
        spawn_button(
            commands,
            chamber,
            style,
            name,
            UiAction::new(move |world| {
                world.send_ui_message(
                    entity,
                    UI_KEY,
                    &ReagentGrinderEjectChamberContent { entity_id: net },
                );
            }),
        );
    }
    button(
        commands,
        chamber,
        style,
        &loc(world, "grinder-menu-chamber-content-box-button", &[]),
        !state.active && !state.chamber.is_empty(),
        UiAction::new(move |world| {
            world.send_ui_message(entity, UI_KEY, &ReagentGrinderEjectChamberAll);
        }),
    );

    let beaker = column(commands, body, 220.0);
    commands.entity(beaker).insert(BackgroundColor(BOX));
    spawn_label(
        commands,
        beaker,
        style,
        &loc(world, "grinder-menu-beaker-content-box-label", &[]),
    );
    for line in beaker_lines(world, &state) {
        spawn_label(commands, beaker, style, &line);
    }
    button(
        commands,
        beaker,
        style,
        &loc(world, "grinder-menu-beaker-content-box-button", &[]),
        !state.active && has_beaker,
        UiAction::new(move |world| {
            world.send_ui_message(entity, UI_KEY, &ItemSlotButtonPressed::new(BEAKER_SLOT));
        }),
    );
}

/// Окно гриндера.
pub struct ReagentGrinderUiPlugin;

impl Plugin for ReagentGrinderUiPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .resource_mut::<WindowKinds>()
            .register(KIND, window);
    }
}
