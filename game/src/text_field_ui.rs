//! Многострочное поле ввода текста в окнах: щелчок — набор с клавиатуры (буквы, пробел,
//! Backspace, Enter — новая строка, Escape — конец набора); у поля свой идентификатор
//! (обычно — вид окна), набор кончается, когда окно поля закрыто. Образец — `TextEdit` Robust @ 1afd692 (по
//! назначению; у нас — свой набор в окнах).
//!
//! Отличие: курсора и выделения нет — текст набирается в конец.

use std::collections::HashMap;

use astrocore_client::{Game, KeyboardFocus, UiAction, UiStyle};
use astrocore_ui::OpenUis;
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::prelude::*;
use bevy::ui::DeprecatedInteraction as Interaction;
use bevy_ecs::world::World as GameWorld;

const FIELD: Color = Color::srgba(0.05, 0.06, 0.08, 1.0);
const FIELD_FOCUSED: Color = Color::srgba(0.10, 0.12, 0.18, 1.0);

/// Поле окна.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TextField {
    pub text: String,
    pub focused: bool,
    /// Вид окна поля: закрылось — набор кончается.
    pub window: &'static str,
}

/// Поля окон по видам окон.
#[derive(bevy_ecs::resource::Resource, Debug, Clone, Default)]
pub struct TextFields(HashMap<&'static str, TextField>);

/// Поле окна (пустое, если не набиралось).
pub fn field(world: &GameWorld, kind: &str) -> TextField {
    world
        .get_resource::<TextFields>()
        .and_then(|f| f.0.get(kind).cloned())
        .unwrap_or_default()
}

fn field_mut<'w>(world: &'w mut GameWorld, kind: &'static str) -> Mut<'w, TextField> {
    world
        .get_resource_or_insert_with(TextFields::default)
        .map_unchanged(|f| f.0.entry(kind).or_default())
}

/// Перерисовать окна.
fn redraw(world: &mut GameWorld) {
    if let Some(mut open) = world.get_resource_mut::<OpenUis>() {
        open.revision += 1;
    }
}

/// Забрать набранный текст и закончить набор.
pub fn take_text(world: &mut GameWorld, kind: &'static str) -> String {
    let mut field = field_mut(world, kind);
    field.focused = false;
    std::mem::take(&mut field.text)
}

/// Поставить текст поля (черновик из состояния окна).
pub fn set_text(world: &mut GameWorld, kind: &'static str, text: &str) {
    field_mut(world, kind).text = text.to_owned();
}

/// Поле в окне вида `kind` (поле зовётся так же, как вид окна).
pub fn spawn_text_field(
    commands: &mut Commands,
    parent: Entity,
    world: &GameWorld,
    style: &UiStyle,
    kind: &'static str,
    placeholder: &str,
) -> Entity {
    spawn_text_field_in(commands, parent, world, style, kind, kind, placeholder)
}

/// Поле `id` в окне вида `window`: набранный текст с «курсором», без текста — подсказка.
pub fn spawn_text_field_in(
    commands: &mut Commands,
    parent: Entity,
    world: &GameWorld,
    style: &UiStyle,
    id: &'static str,
    window: &'static str,
    placeholder: &str,
) -> Entity {
    let kind = id;
    let typed = field(world, kind);
    let shown = if typed.focused {
        format!("{}_", typed.text)
    } else if typed.text.is_empty() {
        placeholder.to_owned()
    } else {
        typed.text.clone()
    };
    commands
        .spawn((
            ChildOf(parent),
            Interaction::default(),
            Node {
                min_width: Val::Px(400.0),
                min_height: Val::Px(100.0),
                padding: UiRect::all(Val::Px(6.0)),
                margin: UiRect::top(Val::Px(6.0)),
                ..default()
            },
            BackgroundColor(if typed.focused { FIELD_FOCUSED } else { FIELD }),
            UiAction::new(move |world| {
                // Набирается одно поле.
                if let Some(mut fields) = world.get_resource_mut::<TextFields>() {
                    for field in fields.0.values_mut() {
                        field.focused = false;
                    }
                }
                let mut field = field_mut(world, kind);
                field.focused = true;
                field.window = window;
                redraw(world);
            }),
            children![style.text(shown, 14.0)],
        ))
        .id()
}

/// Изменить текст по нажатой клавише; `false` — клавиша не для поля.
pub fn apply_key(field: &mut TextField, key: &Key) -> bool {
    match key {
        Key::Escape => field.focused = false,
        Key::Enter => field.text.push('\n'),
        Key::Backspace => {
            field.text.pop();
        }
        Key::Space => field.text.push(' '),
        Key::Character(text) => field
            .text
            .extend(text.chars().filter(|c| !c.is_control() && *c != '`')),
        _ => return false,
    }
    true
}

/// Набор в поле окна, которое сейчас набирается.
fn keys(
    mut events: MessageReader<KeyboardInput>,
    mut game: ResMut<Game>,
    mut focus: ResMut<KeyboardFocus>,
    mut had_focus: Local<bool>,
) {
    let world = &mut game.0;
    let open: Vec<String> = world
        .get_resource::<OpenUis>()
        .map(|o| o.list.iter().map(|ui| ui.kind.clone()).collect())
        .unwrap_or_default();
    let focused = world
        .get_resource_mut::<TextFields>()
        .and_then(|mut fields| {
            // Окно закрыто — набор кончается.
            for field in fields.0.values_mut() {
                if field.focused && !open.iter().any(|k| k == field.window) {
                    field.focused = false;
                }
            }
            fields
                .0
                .iter()
                .find(|(_, f)| f.focused)
                .map(|(kind, _)| *kind)
        });
    let Some(kind) = focused else {
        events.read().for_each(drop);
        if *had_focus {
            focus.0 = false;
            *had_focus = false;
            redraw(world);
        }
        return;
    };
    let mut changed = false;
    for event in events.read() {
        if event.state == ButtonState::Pressed {
            changed |= apply_key(&mut field_mut(world, kind), &event.logical_key);
        }
    }
    let still = field(world, kind).focused;
    focus.0 = still;
    *had_focus = still;
    if changed {
        redraw(world);
    }
}

/// Поля ввода окон.
pub struct TextFieldPlugin;

impl Plugin for TextFieldPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreUpdate, keys.after(bevy::input::InputSystems));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_edit_the_end_of_the_text() {
        let mut field = TextField {
            focused: true,
            ..TextField::default()
        };
        for key in [
            Key::Character("a`b".into()),
            Key::Space,
            Key::Enter,
            Key::Character("c".into()),
            Key::Backspace,
        ] {
            assert!(apply_key(&mut field, &key));
        }
        assert_eq!(field.text, "ab \n");
        assert!(!apply_key(&mut field, &Key::Tab));
        assert!(apply_key(&mut field, &Key::Escape));
        assert!(!field.focused);
    }
}
