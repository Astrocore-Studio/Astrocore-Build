//! Окно ручного этикетировщика на клиенте: поле текста (щелчок — набор с клавиатуры, не
//! длиннее предела; каждое изменение сразу уходит на сервер), «Сброс» к тексту при открытии и
//! «Очистить». Образец — `HandLabelerBoundUserInterface`, `HandLabelerWindow` клиента SS14 @
//! 2f4a2aad.

use astrocore_client::{
    Game, KeyboardFocus, UiAction, UiStyle, WindowKinds, spawn_button, spawn_label,
};
use astrocore_ui::{OpenUi, OpenUis, UiWorldExt};
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::prelude::*;
use bevy::ui::DeprecatedInteraction as Interaction;
use bevy_ecs::world::World as GameWorld;

use crate::examine::loc;
use crate::labels::{HAND_LABELER_UI_KEY, HandLabelerLabelChanged, HandLabelerUiState};

const KIND: &str = "HandLabelerBoundUserInterface";
const FIELD: Color = Color::srgba(0.12, 0.14, 0.18, 1.0);
const FIELD_FOCUSED: Color = Color::srgba(0.20, 0.24, 0.34, 1.0);

/// Набираемый текст этикетировщика. Ресурс мира клиента.
#[derive(bevy_ecs::resource::Resource, Debug, Clone, Default)]
pub struct LabelerInput {
    pub labeler: Option<bevy_ecs::entity::Entity>,
    pub text: String,
    /// Текст при открытии (`_initialLabel`).
    pub initial: String,
    pub max: usize,
    pub focused: bool,
}

fn redraw(world: &mut GameWorld) {
    if let Some(mut open) = world.get_resource_mut::<OpenUis>() {
        open.revision += 1;
    }
}

/// Задать текст и отправить его (`OnTextChanged`).
fn set_text(world: &mut GameWorld, text: String) {
    let labeler = {
        let mut input = world.get_resource_or_insert_with(LabelerInput::default);
        input.text = text.clone();
        input.labeler
    };
    if let Some(labeler) = labeler {
        world.send_ui_message(
            labeler,
            HAND_LABELER_UI_KEY,
            &HandLabelerLabelChanged { label: text },
        );
    }
    redraw(world);
}

fn window(
    commands: &mut Commands,
    content: bevy_ecs::entity::Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let entity = ui.entity;
    let state = ui.state::<HandLabelerUiState>().unwrap_or_default();
    let input = world
        .get_resource::<LabelerInput>()
        .cloned()
        .unwrap_or_default();
    let ours = input.labeler == Some(entity);
    let text = if ours {
        input.text.clone()
    } else {
        state.assigned_label.clone()
    };
    spawn_label(
        commands,
        content,
        style,
        &loc(world, "hand-labeler-current-text-label", &[]),
    );
    let shown = if ours && input.focused {
        format!("{text}_")
    } else {
        text.clone()
    };
    let initial = state.assigned_label.clone();
    let max = state.max_label_chars;
    commands.spawn((
        ChildOf(content),
        Interaction::default(),
        Node {
            min_height: Val::Px(26.0),
            min_width: Val::Px(260.0),
            padding: UiRect::axes(Val::Px(6.0), Val::Px(4.0)),
            ..default()
        },
        BackgroundColor(if ours && input.focused {
            FIELD_FOCUSED
        } else {
            FIELD
        }),
        UiAction::new(move |world| {
            let mut input = world.get_resource_or_insert_with(LabelerInput::default);
            if input.labeler != Some(entity) {
                input.labeler = Some(entity);
                input.text = initial.clone();
                input.initial = initial.clone();
            }
            input.max = max;
            input.focused = true;
            redraw(world);
        }),
        children![style.text(shown, 14.0)],
    ));
    let buttons = commands
        .spawn((
            ChildOf(content),
            Node {
                column_gap: Val::Px(8.0),
                margin: UiRect::top(Val::Px(6.0)),
                ..default()
            },
        ))
        .id();
    let reset_to = if ours {
        input.initial.clone()
    } else {
        state.assigned_label.clone()
    };
    let initial = state.assigned_label.clone();
    spawn_button(
        commands,
        buttons,
        style,
        &loc(world, "hand-labeler-ui-reset-label-text", &[]),
        UiAction::new(move |world| {
            {
                let mut input = world.get_resource_or_insert_with(LabelerInput::default);
                if input.labeler != Some(entity) {
                    input.labeler = Some(entity);
                    input.initial = initial.clone();
                }
                input.max = max;
            }
            set_text(world, reset_to.clone());
        }),
    );
    let initial = state.assigned_label.clone();
    spawn_button(
        commands,
        buttons,
        style,
        &loc(world, "hand-labeler-ui-clear-label-text", &[]),
        UiAction::new(move |world| {
            {
                let mut input = world.get_resource_or_insert_with(LabelerInput::default);
                if input.labeler != Some(entity) {
                    input.labeler = Some(entity);
                    input.initial = initial.clone();
                }
                input.max = max;
            }
            set_text(world, String::new());
        }),
    );
}

/// Набор текста: Backspace, Escape — конец набора, Enter — тоже.
fn keys(
    mut events: MessageReader<KeyboardInput>,
    mut game: ResMut<Game>,
    mut focus: ResMut<KeyboardFocus>,
) {
    let world = &mut game.0;
    let open = world
        .get_resource::<OpenUis>()
        .is_some_and(|o| o.list.iter().any(|u| u.kind == KIND));
    let focused = world
        .get_resource::<LabelerInput>()
        .is_some_and(|i| i.focused);
    if !open || !focused {
        if focused {
            world.resource_mut::<LabelerInput>().focused = false;
            focus.0 = false;
        }
        events.read().for_each(drop);
        return;
    }
    let mut text = world.resource::<LabelerInput>().text.clone();
    let max = world.resource::<LabelerInput>().max;
    let mut changed = false;
    let mut stop = false;
    for event in events.read() {
        if event.state != ButtonState::Pressed {
            continue;
        }
        match &event.logical_key {
            Key::Escape | Key::Enter => stop = true,
            Key::Backspace => {
                changed |= text.pop().is_some();
            }
            Key::Space => {
                text.push(' ');
                changed = true;
            }
            Key::Character(typed) => {
                text.extend(typed.chars().filter(|c| !c.is_control() && *c != '`'));
                changed = true;
            }
            _ => continue,
        }
    }
    // Длиннее предела не набрать (`IsValid`).
    if max > 0 && text.chars().count() > max {
        text = text.chars().take(max).collect();
    }
    if changed {
        set_text(world, text);
    }
    if stop {
        world.resource_mut::<LabelerInput>().focused = false;
        redraw(world);
    }
    focus.0 = world
        .get_resource::<LabelerInput>()
        .is_some_and(|i| i.focused);
}

/// Окно этикетировщика.
pub struct HandLabelerUiPlugin;

impl Plugin for HandLabelerUiPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .resource_mut::<WindowKinds>()
            .register(KIND, window);
        app.add_systems(Update, keys);
    }
}
