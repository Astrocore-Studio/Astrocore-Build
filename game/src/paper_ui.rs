//! Лист бумаги на клиенте: окно с текстом и печатями; в режиме письма — набор с клавиатуры
//! (Enter — новая строка, Backspace — стереть, Escape — конец набора) со счётчиком знаков и
//! кнопкой «Сохранить». Вид листа: слой надписи виден у исписанного, слой печати — с первой
//! печатью. Образец — `PaperBoundUserInterface`, `PaperWindow`, `StampWidget`,
//! `PaperVisualizerSystem` клиента SS14 @ 2f4a2aad.
//!
//! Нет пока: оформления листа по прототипу (`PaperVisualsComponent`: фон, поля, цвет
//! шрифта), курсора внутри текста и разметки в тексте — текст показывается без тегов.

use astrocore_client::RichText;
use astrocore_client::{
    Game, KeyboardFocus, Sprite, UiAction, UiStyle, WindowKinds, spawn_button, spawn_label,
};
use astrocore_ecs::EventWorldExt;
use astrocore_net::{AppearanceChange, AppearanceValue, AppearanceWorldExt};
use astrocore_ui::{OpenUi, OpenUis, UiWorldExt};
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::prelude::*;
use bevy_ecs::world::World as GameWorld;

use crate::examine::loc;
use crate::paper::{
    PaperAction, PaperInputText, PaperUiState, PaperVisualizer, STAMP_VISUALS, STATUS_VISUALS,
    UI_KEY, WRITTEN,
};

const KIND: &str = "PaperBoundUserInterface";
const PAGE: Color = Color::srgb(0.93, 0.91, 0.84);
const INK: Color = Color::srgb(0.10, 0.10, 0.12);
const FIELD: Color = Color::srgba(0.20, 0.24, 0.34, 1.0);

/// Слои листа (`PaperVisualLayers`).
pub const WRITING_LAYER: &str = "enum.PaperVisualLayers.Writing";
pub const STAMP_LAYER: &str = "enum.PaperVisualLayers.Stamp";

/// Набираемый текст листа. Ресурс мира клиента.
#[derive(bevy_ecs::resource::Resource, Debug, Clone, Default)]
pub struct PaperInput {
    /// Лист, текст которого набирается.
    pub paper: Option<bevy_ecs::entity::Entity>,
    pub text: String,
    pub focused: bool,
}

fn redraw(world: &mut GameWorld) {
    if let Some(mut open) = world.get_resource_mut::<OpenUis>() {
        open.revision += 1;
    }
}

/// Перевод цвета печати в цвет окна.
fn ink(color: astrocore_math::Color) -> Color {
    Color::srgba(color.r, color.g, color.b, color.a)
}

fn window(
    commands: &mut Commands,
    content: bevy_ecs::entity::Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let entity = ui.entity;
    let state = ui.state::<PaperUiState>().unwrap_or_default();
    let input = world
        .get_resource::<PaperInput>()
        .cloned()
        .unwrap_or_default();
    let writing = state.mode == PaperAction::Write;
    let page = commands
        .spawn((
            ChildOf(content),
            Node {
                flex_direction: FlexDirection::Column,
                min_width: Val::Px(360.0),
                min_height: Val::Px(260.0),
                padding: UiRect::all(Val::Px(12.0)),
                row_gap: Val::Px(6.0),
                ..default()
            },
            BackgroundColor(PAGE),
        ))
        .id();
    // Написанное показывается разметкой (`WrittenTextLabel`), набираемое — как есть.
    let plain = if writing && input.paper == Some(entity) {
        Some(if input.focused {
            format!("{}_", input.text)
        } else {
            input.text.clone()
        })
    } else if state.text.is_empty() {
        Some(loc(world, "paper-ui-blank-page-message", &[]))
    } else {
        None
    };
    let body = match plain {
        Some(text) => commands
            .spawn((ChildOf(page), style.text(text, 14.0), TextColor(INK)))
            .id(),
        None => commands
            .spawn((
                ChildOf(page),
                RichText::new(state.text.clone(), 14.0).with_color(INK),
            ))
            .id(),
    };
    if writing {
        commands.entity(body).insert((
            bevy::ui::DeprecatedInteraction::default(),
            UiAction::new(move |world| {
                let current = world
                    .get_resource::<OpenUis>()
                    .and_then(|open| open.list.iter().find(|u| u.entity == entity).cloned())
                    .and_then(|u| u.state::<PaperUiState>())
                    .map(|s| s.text)
                    .unwrap_or_default();
                let mut input = world.get_resource_or_insert_with(PaperInput::default);
                if input.paper != Some(entity) {
                    input.paper = Some(entity);
                    input.text = current;
                }
                input.focused = true;
                redraw(world);
            }),
        ));
    }
    // Печати внизу листа (`StampWidget`).
    for stamp in &state.stamped_by {
        let name = loc(world, &stamp.stamped_name, &[]);
        commands
            .spawn((ChildOf(page), style.text(name.to_uppercase(), 16.0)))
            .insert(TextColor(ink(stamp.stamped_color)));
    }
    if !writing {
        return;
    }
    let footer = commands
        .spawn((
            ChildOf(content),
            Node {
                column_gap: Val::Px(10.0),
                margin: UiRect::top(Val::Px(6.0)),
                ..default()
            },
            BackgroundColor(FIELD),
        ))
        .id();
    let length = if input.paper == Some(entity) {
        input.text.chars().count()
    } else {
        state.text.chars().count()
    };
    let fill = loc(
        world,
        "paper-ui-fill-level",
        &[
            ("currentLength", (length as i64).into()),
            ("maxLength", (state.content_size as i64).into()),
        ],
    );
    spawn_label(commands, footer, style, &fill);
    spawn_button(
        commands,
        footer,
        style,
        &loc(world, "paper-ui-save-button", &[("keybind", "".into())]),
        UiAction::new(move |world| {
            let typed = world
                .get_resource::<PaperInput>()
                .filter(|i| i.paper == Some(entity))
                .map(|i| i.text.clone());
            if let Some(text) = typed {
                world.send_ui_message(entity, UI_KEY, &PaperInputText { text });
            }
            let mut input = world.get_resource_or_insert_with(PaperInput::default);
            input.paper = None;
            input.text.clear();
            input.focused = false;
            redraw(world);
        }),
    );
}

/// Набор текста листа.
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
        .get_resource::<PaperInput>()
        .is_some_and(|i| i.focused);
    if !open || !focused {
        if focused {
            world.resource_mut::<PaperInput>().focused = false;
            focus.0 = false;
        }
        events.read().for_each(drop);
        return;
    }
    let mut changed = false;
    for event in events.read() {
        if event.state != ButtonState::Pressed {
            continue;
        }
        let mut typed = world.resource_mut::<PaperInput>();
        match &event.logical_key {
            Key::Escape => typed.focused = false,
            Key::Enter => typed.text.push('\n'),
            Key::Backspace => {
                typed.text.pop();
            }
            Key::Space => typed.text.push(' '),
            Key::Character(text) => typed
                .text
                .extend(text.chars().filter(|c| !c.is_control() && *c != '`')),
            _ => continue,
        }
        changed = true;
    }
    focus.0 = world
        .get_resource::<PaperInput>()
        .is_some_and(|i| i.focused);
    if changed {
        redraw(world);
    }
}

/// Вид листа по внешнему виду (`PaperVisualizerSystem.OnAppearanceChange`).
pub fn update_visuals(world: &mut GameWorld, paper: bevy_ecs::entity::Entity) {
    let written = world.appearance(paper, STATUS_VISUALS).cloned();
    let stamp = world.appearance(paper, STAMP_VISUALS).cloned();
    let Some(mut sprite) = world.get::<Sprite>(paper).cloned() else {
        return;
    };
    if let Some(AppearanceValue::Text(status)) = written
        && let Some(index) = sprite.layer_index(WRITING_LAYER)
    {
        sprite.layers[index].visible = status == WRITTEN;
    }
    if let Some(AppearanceValue::Text(state)) = stamp
        && let Some(index) = sprite.layer_index(STAMP_LAYER)
    {
        let layer = &mut sprite.layers[index];
        if state.is_empty() {
            layer.visible = false;
        } else {
            layer.state = Some(state);
            layer.visible = true;
        }
    }
    if world.get::<Sprite>(paper) != Some(&sprite) {
        world.entity_mut(paper).insert(sprite);
    }
}

/// Подписка вида листа (клиентский `World`).
pub fn install(world: &mut GameWorld) {
    world.subscribe::<PaperVisualizer, AppearanceChange>(|world, paper, _| {
        update_visuals(world, paper);
    });
}

/// Окно листа.
pub struct PaperUiPlugin;

impl Plugin for PaperUiPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .resource_mut::<WindowKinds>()
            .register(KIND, window);
        app.add_systems(Update, keys);
    }
}

#[cfg(test)]
mod tests {
    use astrocore_client::SpriteLayer;

    use super::*;

    #[test]
    fn writing_and_stamp_layers_follow_the_paper_state() {
        let mut world = crate::testing::world_with("");
        install(&mut world);
        let sprite = Sprite {
            layers: vec![
                SpriteLayer::default(),
                SpriteLayer {
                    map: vec![WRITING_LAYER.into()],
                    visible: false,
                    ..SpriteLayer::default()
                },
                SpriteLayer {
                    map: vec![STAMP_LAYER.into()],
                    visible: false,
                    ..SpriteLayer::default()
                },
            ],
            ..Sprite::default()
        };
        let paper = world
            .spawn((
                PaperVisualizer,
                sprite,
                astrocore_net::Appearance::default(),
            ))
            .id();
        world.set_appearance(paper, STATUS_VISUALS, WRITTEN);
        world.set_appearance(paper, STAMP_VISUALS, "paper_stamp-cap");
        let sprite = world.get::<Sprite>(paper).unwrap();
        assert!(sprite.layers[1].visible);
        assert!(sprite.layers[2].visible);
        assert_eq!(sprite.layers[2].state.as_deref(), Some("paper_stamp-cap"));
    }
}
