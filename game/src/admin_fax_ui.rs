//! Окно админ-факса на клиенте: выбор факса («имя (адрес)»), название листа, подпись печати,
//! текст (Enter — новая строка), выбор печати, её цвет, запрет правки, «Отправить»; закрытие
//! сообщает серверу. Образец — `AdminFaxEui`, `AdminFaxWindow` клиента SS14 @ 2f4a2aad.
//!
//! Отличия: цвет печати вводится текстом `#RRGGBB` (в SS14 — ползунки), выпадающие списки —
//! списки кнопок. Нет «Следовать» — вместе со следованием.

use astrocore_client::{Game, KeyboardFocus, UiAction, UiStyle};
use astrocore_net::NetEventWorldExt;
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::prelude::*;
use bevy::ui::DeprecatedInteraction as Interaction;
use bevy_ecs::world::World as GameWorld;

use crate::admin_fax::{AdminFaxField, AdminFaxWindow, close};
use crate::examine::loc;

const PANEL: Color = Color::srgba(0.08, 0.09, 0.11, 0.97);
const BUTTON: Color = Color::srgba(0.18, 0.20, 0.26, 1.0);
const SELECTED: Color = Color::srgba(0.20, 0.30, 0.45, 1.0);
const FIELD: Color = Color::srgba(0.12, 0.14, 0.18, 1.0);
const FIELD_FOCUSED: Color = Color::srgba(0.20, 0.24, 0.34, 1.0);
const DIM: Color = Color::srgb(0.6, 0.6, 0.65);

#[derive(Component)]
struct AdminFaxPanel;

fn redraw(world: &mut GameWorld) {
    world
        .get_resource_or_insert_with(AdminFaxWindow::default)
        .version += 1;
}

fn button(
    commands: &mut Commands,
    style: &UiStyle,
    parent: Entity,
    text: String,
    color: Color,
    action: UiAction,
) {
    let id = commands
        .spawn((
            ChildOf(parent),
            Node {
                padding: UiRect::axes(Val::Px(8.0), Val::Px(4.0)),
                ..default()
            },
            BackgroundColor(color),
            Interaction::default(),
            action,
        ))
        .id();
    commands.spawn((ChildOf(id), style.text(text, 13.0)));
}

fn row(commands: &mut Commands, parent: Entity) -> Entity {
    commands
        .spawn((
            ChildOf(parent),
            Node {
                column_gap: Val::Px(6.0),
                row_gap: Val::Px(4.0),
                flex_wrap: FlexWrap::Wrap,
                align_items: AlignItems::Center,
                ..default()
            },
        ))
        .id()
}

/// Поле ввода: щелчок — набор с клавиатуры; пустое показывает подсказку.
fn field(
    commands: &mut Commands,
    style: &UiStyle,
    parent: Entity,
    window: &AdminFaxWindow,
    kind: AdminFaxField,
    placeholder: String,
    min_height: f32,
) {
    let focused = window.focus == Some(kind);
    let mut value = match kind {
        AdminFaxField::Title => window.title.clone(),
        AdminFaxField::From => window.from.clone(),
        AdminFaxField::Content => window.content.clone(),
        AdminFaxField::Color => window.color.clone(),
    };
    let empty = value.is_empty();
    if focused {
        value.push('_');
    } else if empty {
        value = placeholder;
    }
    let id = commands
        .spawn((
            ChildOf(parent),
            Node {
                min_height: Val::Px(min_height),
                width: Val::Percent(100.0),
                padding: UiRect::axes(Val::Px(6.0), Val::Px(4.0)),
                ..default()
            },
            BackgroundColor(if focused { FIELD_FOCUSED } else { FIELD }),
            Interaction::default(),
            UiAction::new(move |world| {
                world
                    .get_resource_or_insert_with(AdminFaxWindow::default)
                    .focus = Some(kind);
                redraw(world);
            }),
        ))
        .id();
    let text = commands.spawn((ChildOf(id), style.text(value, 13.0))).id();
    if empty && !focused {
        commands.entity(text).insert(TextColor(DIM));
    }
}

fn draw_window(commands: &mut Commands, style: &UiStyle, world: &GameWorld) {
    let Some(window) = world.get_resource::<AdminFaxWindow>().cloned() else {
        return;
    };
    let root = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(160.0),
                top: Val::Px(60.0),
                width: Val::Px(440.0),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(6.0),
                padding: UiRect::all(Val::Px(10.0)),
                ..default()
            },
            BackgroundColor(PANEL),
            GlobalZIndex(73),
            Interaction::default(),
            AdminFaxPanel,
        ))
        .id();
    let header = row(commands, root);
    commands.spawn((
        ChildOf(header),
        style.text(loc(world, "admin-fax-title", &[]), 16.0),
    ));
    button(
        commands,
        style,
        header,
        "X".into(),
        BUTTON,
        UiAction::new(close),
    );

    let faxes = row(commands, root);
    commands.spawn((
        ChildOf(faxes),
        style.text(loc(world, "admin-fax-fax", &[]), 13.0),
    ));
    for (index, entry) in window.entries.iter().enumerate() {
        let color = if window.selected_fax == Some(index) {
            SELECTED
        } else {
            BUTTON
        };
        button(
            commands,
            style,
            faxes,
            format!("{} ({})", entry.name, entry.address),
            color,
            UiAction::new(move |world| {
                world
                    .get_resource_or_insert_with(AdminFaxWindow::default)
                    .selected_fax = Some(index);
                redraw(world);
            }),
        );
    }

    let title = loc(world, "admin-fax-title-placeholder", &[]);
    field(
        commands,
        style,
        root,
        &window,
        AdminFaxField::Title,
        title,
        24.0,
    );
    let from = loc(world, "admin-fax-from-placeholder", &[]);
    field(
        commands,
        style,
        root,
        &window,
        AdminFaxField::From,
        from,
        24.0,
    );
    let message = loc(world, "admin-fax-message-placeholder", &[]);
    field(
        commands,
        style,
        root,
        &window,
        AdminFaxField::Content,
        message,
        200.0,
    );

    let stamps = row(commands, root);
    commands.spawn((
        ChildOf(stamps),
        style.text(loc(world, "admin-fax-stamp", &[]), 13.0),
    ));
    for (index, stamp) in window.stamps.iter().enumerate() {
        let color = if window.selected_stamp == Some(index) {
            SELECTED
        } else {
            BUTTON
        };
        button(
            commands,
            style,
            stamps,
            stamp.clone(),
            color,
            UiAction::new(move |world| {
                world
                    .get_resource_or_insert_with(AdminFaxWindow::default)
                    .selected_stamp = Some(index);
                redraw(world);
            }),
        );
    }
    commands.spawn((
        ChildOf(root),
        style.text(loc(world, "admin-fax-stamp-color", &[]), 13.0),
    ));
    field(
        commands,
        style,
        root,
        &window,
        AdminFaxField::Color,
        "#BB3232".into(),
        24.0,
    );
    let lock = format!(
        "[{}] {}",
        if window.locked { "x" } else { " " },
        loc(world, "admin-fax-lock-page", &[])
    );
    button(
        commands,
        style,
        root,
        lock,
        BUTTON,
        UiAction::new(|world| {
            let mut window = world.get_resource_or_insert_with(AdminFaxWindow::default);
            window.locked = !window.locked;
            window.version += 1;
        }),
    );
    button(
        commands,
        style,
        root,
        loc(world, "admin-fax-send", &[]),
        BUTTON,
        UiAction::new(|world| {
            let message = world
                .get_resource::<AdminFaxWindow>()
                .and_then(AdminFaxWindow::send_message);
            if let Some(message) = message {
                world.send_net_event_to_server(&message);
            }
        }),
    );
}

fn draw(
    mut commands: Commands,
    mut game: ResMut<Game>,
    style: Res<UiStyle>,
    panels: Query<Entity, With<AdminFaxPanel>>,
    mut shown: Local<Option<u64>>,
) {
    let world = &mut game.0;
    let Some(window) = world.get_resource::<AdminFaxWindow>() else {
        return;
    };
    let (version, open) = (window.version, window.open);
    if *shown == Some(version) {
        return;
    }
    *shown = Some(version);
    for panel in &panels {
        commands.entity(panel).despawn();
    }
    if open {
        draw_window(&mut commands, &style, world);
    }
}

/// Набор в выбранное поле: Escape — конец набора, Enter — новая строка в тексте.
fn type_into(
    mut events: MessageReader<KeyboardInput>,
    mut focus: ResMut<KeyboardFocus>,
    mut game: ResMut<Game>,
) {
    let world = &mut game.0;
    let Some(field) = world
        .get_resource::<AdminFaxWindow>()
        .filter(|w| w.open)
        .and_then(|w| w.focus)
    else {
        if world
            .get_resource::<AdminFaxWindow>()
            .is_some_and(|w| w.focus.is_some())
        {
            world.resource_mut::<AdminFaxWindow>().focus = None;
            focus.0 = false;
        }
        return;
    };
    focus.0 = true;
    for event in events.read() {
        if event.state != ButtonState::Pressed {
            continue;
        }
        let mut window = world.resource_mut::<AdminFaxWindow>();
        window.version += 1;
        match &event.logical_key {
            Key::Escape => {
                window.focus = None;
                focus.0 = false;
                break;
            }
            Key::Enter if field == AdminFaxField::Content => window.field_mut(field).push('\n'),
            Key::Enter => {
                window.focus = None;
                focus.0 = false;
                break;
            }
            Key::Backspace => {
                window.field_mut(field).pop();
            }
            Key::Space => window.field_mut(field).push(' '),
            Key::Character(text) => window
                .field_mut(field)
                .extend(text.chars().filter(|c| !c.is_control())),
            _ => {}
        }
    }
}

/// Окно админ-факса.
pub struct AdminFaxUiPlugin;

impl Plugin for AdminFaxUiPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreUpdate, type_into.after(bevy::input::InputSystems));
        app.add_systems(Update, draw);
    }
}
