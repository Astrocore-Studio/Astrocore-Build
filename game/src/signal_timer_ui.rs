//! Окно таймера сигналов на клиенте: надпись (если таймер позволяет), время «мм:сс» двумя
//! полями (только цифры, не больше двух) и кнопка запуска — во время отсчёта на ней
//! оставшееся время, нажатие завершает отсчёт. Каждая правка сразу уходит серверу. Образец —
//! `SignalTimerWindow`, `SignalTimerBoundUserInterface` клиента SS14 @ 2f4a2aad.
//!
//! В SS14 поля и кнопка выключены без доступа; здесь доступ проверяет только сервер.

use astrocore_client::{
    Game, KeyboardFocus, UiAction, UiStyle, WindowKinds, spawn_button, spawn_label,
};
use astrocore_ecs::GameTime;
use astrocore_net::ClientNet;
use astrocore_ui::{OpenUi, OpenUis, UiWorldExt};
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::prelude::*;
use bevy::ui::DeprecatedInteraction as Interaction;
use bevy_ecs::world::World as GameWorld;

use crate::examine::loc;
use crate::signal_timer::{SIGNAL_TIMER_UI_KEY, SignalTimerMessage, SignalTimerState};
use crate::text_screen_view::convert_time_to_display_value;

const KIND: &str = "SignalTimerBoundUserInterface";
const FIELD: Color = Color::srgba(0.05, 0.06, 0.08, 1.0);
const FIELD_FOCUSED: Color = Color::srgba(0.10, 0.12, 0.18, 1.0);
/// Длина надписи (`MaxTextLength`).
const MAX_TEXT_LENGTH: usize = 16;

/// Поле окна.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimerField {
    Label,
    Minutes,
    Seconds,
}

/// Набор в поле окна. Ресурс мира клиента.
#[derive(bevy_ecs::resource::Resource, Debug, Clone, Default)]
pub struct SignalTimerInput {
    pub target: Option<bevy_ecs::entity::Entity>,
    pub field: Option<TimerField>,
    pub label: String,
    pub minutes: String,
    pub seconds: String,
}

fn redraw(world: &mut GameWorld) {
    if let Some(mut open) = world.get_resource_mut::<OpenUis>() {
        open.revision += 1;
    }
}

fn server_now(world: &GameWorld) -> f64 {
    let Some(time) = world.get_resource::<GameTime>() else {
        return 0.0;
    };
    match world.get_resource::<ClientNet>() {
        Some(net) => time.time_of(net.applied).as_secs_f64(),
        None => time.cur_time().as_secs_f64(),
    }
}

/// Поле минут или секунд: только цифры, без лишних ведущих нулей, не больше двух
/// (`OnCurrentDelayMinutesChange`).
pub fn digits_field(text: &str) -> String {
    let mut text: String = text.chars().filter(char::is_ascii_digit).collect();
    while text.starts_with('0') && text.len() > 2 {
        text.remove(0);
    }
    text.truncate(2);
    text
}

/// Пауза из полей, с (`GetDelay`): нечисло — ноль.
pub fn delay_from(minutes: &str, seconds: &str) -> f64 {
    minutes.parse::<f64>().unwrap_or(0.0) * 60.0 + seconds.parse::<f64>().unwrap_or(0.0)
}

/// Поля из паузы (`SetCurrentDelay`): минуты и секунды часа.
pub fn delay_fields(delay: f64) -> (String, String) {
    let total = delay.max(0.0) as u64;
    (
        format!("{:02}", total / 60 % 60),
        format!("{:02}", total % 60),
    )
}

/// Текст кнопки: оставшееся время во время отсчёта.
pub fn start_button_text(world: &GameWorld, state: &SignalTimerState) -> String {
    match state.trigger_time {
        Some(at) if server_now(world) < at => {
            convert_time_to_display_value(at - server_now(world), true).to_string()
        }
        _ => loc(world, "signal-timer-menu-start", &[]),
    }
}

fn input(world: &mut GameWorld) -> bevy_ecs::world::Mut<'_, SignalTimerInput> {
    world.get_resource_or_insert_with(SignalTimerInput::default)
}

fn field_box(
    commands: &mut Commands,
    parent: Entity,
    style: &UiStyle,
    shown: String,
    focused: bool,
    width: f32,
    action: UiAction,
) {
    commands.spawn((
        ChildOf(parent),
        Interaction::default(),
        Node {
            min_width: Val::Px(width),
            padding: UiRect::all(Val::Px(4.0)),
            ..default()
        },
        BackgroundColor(if focused { FIELD_FOCUSED } else { FIELD }),
        action,
        children![style.text(shown, 14.0)],
    ));
}

fn focus_action(
    entity: bevy_ecs::entity::Entity,
    field: TimerField,
    state: SignalTimerState,
) -> UiAction {
    UiAction::new(move |world| {
        let (minutes, seconds) = delay_fields(state.delay);
        let mut typed = input(world);
        typed.target = Some(entity);
        typed.field = Some(field);
        typed.label = state.label.clone();
        typed.minutes = minutes;
        typed.seconds = seconds;
        redraw(world);
    })
}

fn window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let state = ui.state::<SignalTimerState>().unwrap_or_default();
    let entity = ui.entity;
    let typed = world
        .get_resource::<SignalTimerInput>()
        .filter(|i| i.target == Some(entity))
        .cloned()
        .unwrap_or_default();
    let (minutes, seconds) = delay_fields(state.delay);
    let shown = |field: TimerField, value: &str| {
        if typed.field == Some(field) {
            let text = match field {
                TimerField::Label => &typed.label,
                TimerField::Minutes => &typed.minutes,
                TimerField::Seconds => &typed.seconds,
            };
            format!("{text}_")
        } else {
            value.to_owned()
        }
    };
    let row = |commands: &mut Commands| {
        commands
            .spawn((
                ChildOf(content),
                Node {
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(6.0),
                    margin: UiRect::top(Val::Px(4.0)),
                    ..default()
                },
            ))
            .id()
    };
    if state.can_edit_label {
        let label_row = row(commands);
        spawn_label(
            commands,
            label_row,
            style,
            &loc(world, "signal-timer-menu-label", &[]),
        );
        field_box(
            commands,
            label_row,
            style,
            shown(TimerField::Label, &state.label),
            typed.field == Some(TimerField::Label),
            80.0,
            focus_action(entity, TimerField::Label, state.clone()),
        );
    }
    let delay_row = row(commands);
    spawn_label(
        commands,
        delay_row,
        style,
        &loc(world, "signal-timer-menu-delay", &[]),
    );
    field_box(
        commands,
        delay_row,
        style,
        shown(TimerField::Minutes, &minutes),
        typed.field == Some(TimerField::Minutes),
        32.0,
        focus_action(entity, TimerField::Minutes, state.clone()),
    );
    spawn_label(commands, delay_row, style, ":");
    field_box(
        commands,
        delay_row,
        style,
        shown(TimerField::Seconds, &seconds),
        typed.field == Some(TimerField::Seconds),
        32.0,
        focus_action(entity, TimerField::Seconds, state.clone()),
    );
    spawn_label(commands, delay_row, style, " (mm:ss)");
    spawn_button(
        commands,
        content,
        style,
        &start_button_text(world, &state),
        UiAction::new(move |world| {
            world.send_ui_message(entity, SIGNAL_TIMER_UI_KEY, &SignalTimerMessage::Start);
        }),
    );
}

fn window_open(world: &GameWorld) -> Option<bevy_ecs::entity::Entity> {
    world
        .get_resource::<OpenUis>()?
        .list
        .iter()
        .find(|ui| ui.kind == KIND)
        .map(|ui| ui.entity)
}

/// Изменение поля уходит серверу сразу (`OnTextChanged`, `OnDelayChanged`).
fn send_field(world: &mut GameWorld) {
    let Some(typed) = world.get_resource::<SignalTimerInput>().cloned() else {
        return;
    };
    let (Some(target), Some(field)) = (typed.target, typed.field) else {
        return;
    };
    let message = match field {
        TimerField::Label => SignalTimerMessage::TextChanged(typed.label),
        TimerField::Minutes | TimerField::Seconds => {
            SignalTimerMessage::DelayChanged(delay_from(&typed.minutes, &typed.seconds))
        }
    };
    world.send_ui_message(target, SIGNAL_TIMER_UI_KEY, &message);
}

/// Набор в выбранном поле: Backspace стирает, Enter и Escape заканчивают.
fn keys(
    mut events: MessageReader<KeyboardInput>,
    mut game: ResMut<Game>,
    mut focus: ResMut<KeyboardFocus>,
) {
    let world = &mut game.0;
    let open = window_open(world);
    let focused = world
        .get_resource::<SignalTimerInput>()
        .and_then(|i| i.field.is_some().then_some(i.target).flatten());
    if focused.is_none() || focused != open {
        if focused.is_some() {
            input(world).field = None;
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
        let mut typed = input(world);
        let Some(field) = typed.field else {
            break;
        };
        let text = match field {
            TimerField::Label => &mut typed.label,
            TimerField::Minutes => &mut typed.minutes,
            TimerField::Seconds => &mut typed.seconds,
        };
        match &event.logical_key {
            Key::Escape | Key::Enter => {
                typed.field = None;
                continue;
            }
            Key::Backspace => {
                text.pop();
            }
            Key::Space => text.push(' '),
            Key::Character(chars) => {
                text.extend(chars.chars().filter(|c| !c.is_control() && *c != '`'))
            }
            _ => continue,
        }
        match field {
            TimerField::Label => {
                if text.chars().count() > MAX_TEXT_LENGTH {
                    *text = text.chars().take(MAX_TEXT_LENGTH).collect();
                }
            }
            TimerField::Minutes | TimerField::Seconds => *text = digits_field(text),
        }
        changed = true;
    }
    if changed {
        send_field(world);
    }
    focus.0 = world
        .get_resource::<SignalTimerInput>()
        .is_some_and(|i| i.field.is_some());
    redraw(world);
}

/// Пока идёт отсчёт, кнопка перерисовывается десять раз в секунду.
fn tick(mut game: ResMut<Game>, mut shown: Local<u64>) {
    let world = &mut game.0;
    if window_open(world).is_none() {
        return;
    }
    let step = (server_now(world) * 10.0) as u64;
    if *shown != step {
        *shown = step;
        redraw(world);
    }
}

/// Окно таймера сигналов.
pub struct SignalTimerUiPlugin;

impl Plugin for SignalTimerUiPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .resource_mut::<WindowKinds>()
            .register(KIND, window);
        app.add_systems(PreUpdate, keys.after(bevy::input::InputSystems));
        app.add_systems(Update, tick);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delay_fields_keep_two_digits() {
        assert_eq!(digits_field("0a5"), "05");
        assert_eq!(digits_field("0007"), "07");
        assert_eq!(digits_field("123"), "12");
        assert_eq!(delay_from("02", "30"), 150.0);
        assert_eq!(delay_from("", "x"), 0.0);
        assert_eq!(delay_fields(3599.0), ("59".into(), "59".into()));
        assert_eq!(delay_fields(65.0), ("01".into(), "05".into()));
    }

    #[test]
    fn start_button_shows_time_left_while_running() {
        let mut world = GameWorld::new();
        world.insert_resource(GameTime::default());
        world.insert_resource(astrocore_loc::Loc::default());
        let mut state = SignalTimerState::default();
        assert_eq!(start_button_text(&world, &state), "signal-timer-menu-start");
        state.trigger_time = Some(server_now(&world) + 75.5);
        assert_eq!(start_button_text(&world, &state), "75:50");
        state.trigger_time = Some(server_now(&world) + 150.0);
        assert_eq!(start_button_text(&world, &state), "02:30");
    }
}
