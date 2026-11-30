//! Окно консоли распределения средств на клиенте: пояснение (доля карго — меняемая или
//! нет), доля карго с обычной продажи и с запертых ящиков (если включены настройками), счета
//! отделов по алфавиту — название, код, баланс (живой), доля выручки в процентах; «сохранить»
//! доступно, только если что-то изменено и доли вместе ровно 100, иначе — сколько лишнего или
//! недостающего. Образец — `FundingAllocationConsoleBoundUserInterface`,
//! `FundingAllocationMenu` клиента SS14 @ 2f4a2aad.
//!
//! Как в SS14: в поле запертых ящиков — доля карго (100 минус доля отдела); нетронутые доли
//! уходят серверу как есть. Отличие: правки не сбрасываются, когда приходит новый баланс, —
//! только если доли станции поменялись (в SS14 состояние приходит лишь при открытии).

use std::collections::BTreeMap;

use astrocore_client::{Game, KeyboardFocus, UiAction, UiStyle, WindowKinds, spawn_label};
use astrocore_console::ConfigWorldExt;
use astrocore_loc::LocArg;
use astrocore_ui::{OpenUi, OpenUis, UiWorldExt};
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::prelude::*;
use bevy::ui::DeprecatedInteraction as Interaction;
use bevy_ecs::entity::Entity as GameEntity;
use bevy_ecs::world::World as GameWorld;

use crate::cargo::{
    ALLOW_PRIMARY_ACCOUNT_ALLOCATION, ALLOW_PRIMARY_CUT_ADJUSTMENT, FUNDING_UI_KEY,
    FundingAllocationConsoleState, LOCKBOX_CUT_ENABLED, SetFundingAllocation, cargo_account,
};
use crate::cargo_ui::{account_code, button, column, redraw, row, text};
use crate::examine::loc;

const KIND: &str = "FundingAllocationConsoleBoundUserInterface";
const DIM: Color = Color::srgb(0.6, 0.6, 0.65);
const RED: Color = Color::srgb(0.9, 0.25, 0.25);
const FIELD: Color = Color::srgba(0.12, 0.14, 0.18, 1.0);
const FIELD_FOCUSED: Color = Color::srgba(0.20, 0.24, 0.34, 1.0);

/// Поле окна.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FundingField {
    Account(String),
    PrimaryCut,
    LockboxCut,
}

/// Правки окна. Ресурс мира клиента.
#[derive(bevy_ecs::resource::Resource, Debug, Clone, Default, PartialEq)]
pub struct FundingMenu {
    pub console: Option<GameEntity>,
    /// Доли станции, с которых начаты правки.
    pub baseline: (BTreeMap<String, f64>, f64, f64),
    /// Проценты счетов по алфавиту.
    pub percents: BTreeMap<String, String>,
    /// Доля карго с обычной продажи, %; `None` — не тронута.
    pub primary: Option<String>,
    /// Доля карго с запертых ящиков, %; `None` — не тронута.
    pub lockbox: Option<String>,
    pub focus: Option<FundingField>,
}

impl FundingMenu {
    fn field_mut(&mut self, field: &FundingField) -> Option<&mut String> {
        match field {
            FundingField::Account(account) => self.percents.get_mut(account),
            FundingField::PrimaryCut => self.primary.as_mut(),
            FundingField::LockboxCut => self.lockbox.as_mut(),
        }
    }
}

fn baseline(state: &FundingAllocationConsoleState) -> (BTreeMap<String, f64>, f64, f64) {
    (
        state.revenue_distribution.clone(),
        state.primary_cut,
        state.lockbox_cut,
    )
}

/// Счета в окне (`EditableAccounts`): основной — только с настройкой; по алфавиту.
pub fn editable_accounts(
    state: &FundingAllocationConsoleState,
    allow_primary: bool,
) -> Vec<String> {
    state
        .accounts
        .keys()
        .filter(|a| allow_primary || **a != state.primary_account)
        .cloned()
        .collect()
}

/// Правки с нуля по долям станции (`BuildEntries`).
pub fn fresh(
    state: &FundingAllocationConsoleState,
    console: GameEntity,
    allow_primary: bool,
) -> FundingMenu {
    FundingMenu {
        console: Some(console),
        baseline: baseline(state),
        percents: editable_accounts(state, allow_primary)
            .into_iter()
            .map(|a| {
                let share = state.revenue_distribution.get(&a).copied().unwrap_or(0.0);
                let value = (share * 100.0) as i32;
                (a, value.to_string())
            })
            .collect(),
        primary: None,
        lockbox: None,
        focus: None,
    }
}

/// Правки окна: для другой консоли или после смены долей станции — заново.
pub fn effective(
    menu: Option<&FundingMenu>,
    state: &FundingAllocationConsoleState,
    console: GameEntity,
    allow_primary: bool,
) -> FundingMenu {
    match menu {
        Some(menu) if menu.console == Some(console) && menu.baseline == baseline(state) => {
            menu.clone()
        }
        _ => fresh(state, console, allow_primary),
    }
}

fn percent(text: &str) -> i32 {
    text.parse().unwrap_or(0)
}

/// Что уйдёт серверу (`SaveButton.OnPressed`).
pub fn message(menu: &FundingMenu, state: &FundingAllocationConsoleState) -> SetFundingAllocation {
    SetFundingAllocation {
        percents: menu
            .percents
            .iter()
            .map(|(a, v)| (a.clone(), percent(v)))
            .collect(),
        primary_cut: menu
            .primary
            .as_deref()
            .map_or(state.primary_cut, |v| f64::from(percent(v)) / 100.0),
        lockbox_cut: menu
            .lockbox
            .as_deref()
            .map_or(state.lockbox_cut, |v| 1.0 - f64::from(percent(v)) / 100.0),
    }
}

/// Можно ли сохранить (`UpdateButtonDisabled`) и на сколько сумма не сходится со 100.
pub fn save_allowed(menu: &FundingMenu, state: &FundingAllocationConsoleState) -> (bool, i32) {
    let message = message(menu, state);
    let sum: i32 = message.percents.values().sum();
    let differs = message.percents.iter().any(|(account, value)| {
        let current = state
            .revenue_distribution
            .get(account)
            .copied()
            .unwrap_or(0.0);
        *value != (current * 100.0).round_ties_even() as i32
    }) || message.primary_cut != state.primary_cut
        || message.lockbox_cut != state.lockbox_cut;
    (differs && sum == 100, sum - 100)
}

/// Правки консоли в мире клиента.
fn menu_for<'w>(
    world: &'w mut GameWorld,
    console: GameEntity,
    state: &FundingAllocationConsoleState,
) -> bevy_ecs::world::Mut<'w, FundingMenu> {
    let allow_primary = world.cvar(&ALLOW_PRIMARY_ACCOUNT_ALLOCATION);
    let current = world.get_resource::<FundingMenu>().cloned();
    let menu = effective(current.as_ref(), state, console, allow_primary);
    world.insert_resource(menu);
    world.resource_mut::<FundingMenu>()
}

#[allow(clippy::too_many_arguments)]
fn input(
    commands: &mut Commands,
    parent: Entity,
    style: &UiStyle,
    menu: &FundingMenu,
    console: GameEntity,
    state: &FundingAllocationConsoleState,
    field: FundingField,
    value: String,
) {
    let focused = menu.focus.as_ref() == Some(&field);
    let shown = if focused { format!("{value}_") } else { value };
    let state = state.clone();
    let node = commands
        .spawn((
            ChildOf(parent),
            Interaction::default(),
            Node {
                min_height: Val::Px(24.0),
                min_width: Val::Px(56.0),
                padding: UiRect::axes(Val::Px(6.0), Val::Px(4.0)),
                ..default()
            },
            BackgroundColor(if focused { FIELD_FOCUSED } else { FIELD }),
            UiAction::new(move |world| {
                let mut menu = menu_for(world, console, &state);
                // Тронутая доля начинается с того, что показано.
                match &field {
                    FundingField::PrimaryCut if menu.primary.is_none() => {
                        menu.primary = Some(((state.primary_cut * 100.0) as i32).to_string());
                    }
                    FundingField::LockboxCut if menu.lockbox.is_none() => {
                        menu.lockbox = Some((100 - (state.lockbox_cut * 100.0) as i32).to_string());
                    }
                    _ => {}
                }
                menu.focus = Some(field.clone());
                redraw(world);
            }),
        ))
        .id();
    commands.spawn((ChildOf(node), style.text(shown, 13.0)));
}

fn window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let console = ui.entity;
    let Some(state) = ui.state::<FundingAllocationConsoleState>() else {
        return;
    };
    let allow_primary = world.cvar(&ALLOW_PRIMARY_ACCOUNT_ALLOCATION);
    let adjust_primary = world.cvar(&ALLOW_PRIMARY_CUT_ADJUSTMENT);
    let lockbox = world.cvar(&LOCKBOX_CUT_ENABLED);
    let menu = effective(
        world.get_resource::<FundingMenu>(),
        &state,
        console,
        allow_primary,
    );
    if adjust_primary {
        let line = row(commands, content);
        spawn_label(
            commands,
            line,
            style,
            &loc(world, "cargo-funding-alloc-console-label-primary-cut", &[]),
        );
        let value = menu
            .primary
            .clone()
            .unwrap_or_else(|| ((state.primary_cut * 100.0) as i32).to_string());
        input(
            commands,
            line,
            style,
            &menu,
            console,
            &state,
            FundingField::PrimaryCut,
            value,
        );
    }
    if lockbox {
        let line = row(commands, content);
        spawn_label(
            commands,
            line,
            style,
            &loc(world, "cargo-funding-alloc-console-label-lockbox-cut", &[]),
        );
        let value = menu
            .lockbox
            .clone()
            .unwrap_or_else(|| (100 - (state.lockbox_cut * 100.0) as i32).to_string());
        input(
            commands,
            line,
            style,
            &menu,
            console,
            &state,
            FundingField::LockboxCut,
            value,
        );
    }
    let help = if adjust_primary {
        loc(
            world,
            "cargo-funding-alloc-console-label-help-adjustible",
            &[],
        )
    } else {
        loc(
            world,
            "cargo-funding-alloc-console-label-help-non-adjustible",
            &[(
                "percent",
                LocArg::from(i64::from((state.primary_cut * 100.0) as i32)),
            )],
        )
    };
    commands
        .spawn((ChildOf(content), style.text(help, 13.0)))
        .insert(TextColor(DIM));
    let table = column(commands, content);
    let header = row(commands, table);
    for key in [
        "cargo-funding-alloc-console-label-account",
        "cargo-funding-alloc-console-label-code",
        "cargo-funding-alloc-console-label-balance",
        "cargo-funding-alloc-console-label-cut",
    ] {
        spawn_label(commands, header, style, &text(world, key, &[]));
    }
    for (account, value) in &menu.percents {
        let line = row(commands, table);
        let name = cargo_account(world, account)
            .map_or_else(|| account.clone(), |a| loc(world, &a.name, &[]));
        let label = commands.spawn((ChildOf(line), style.text(name, 14.0))).id();
        if let Some(color) = cargo_account(world, account).and_then(|a| a.color) {
            commands
                .entity(label)
                .insert(TextColor(Color::srgba(color.r, color.g, color.b, color.a)));
        }
        spawn_label(commands, line, style, &account_code(world, account));
        let balance = state.accounts.get(account).copied().unwrap_or(0);
        spawn_label(
            commands,
            line,
            style,
            &text(
                world,
                "cargo-console-menu-points-amount",
                &[("amount", LocArg::from(balance.to_string()))],
            ),
        );
        input(
            commands,
            line,
            style,
            &menu,
            console,
            &state,
            FundingField::Account(account.clone()),
            value.clone(),
        );
    }
    let (allowed, diff) = save_allowed(&menu, &state);
    let message = message(&menu, &state);
    let footer = row(commands, content);
    button(
        commands,
        footer,
        style,
        &loc(world, "cargo-funding-alloc-console-button-save", &[]),
        allowed,
        UiAction::new(move |world| {
            world.send_ui_message(console, FUNDING_UI_KEY, &message);
        }),
    );
    if diff != 0 {
        commands
            .spawn((
                ChildOf(footer),
                style.text(
                    text(
                        world,
                        "cargo-funding-alloc-console-label-save-fail",
                        &[
                            ("pos", LocArg::from(i64::from(diff.signum()))),
                            ("val", LocArg::from(i64::from(diff.abs()))),
                        ],
                    ),
                    13.0,
                ),
            ))
            .insert(TextColor(RED));
    }
}

/// Набор процентов: только цифры (до трёх); Escape и Enter — конец набора.
fn keys(
    mut events: MessageReader<KeyboardInput>,
    mut game: ResMut<Game>,
    mut focus: ResMut<KeyboardFocus>,
) {
    let world = &mut game.0;
    let open = world
        .get_resource::<OpenUis>()
        .is_some_and(|o| o.list.iter().any(|u| u.kind == KIND));
    let field = world
        .get_resource::<FundingMenu>()
        .and_then(|m| m.focus.clone());
    let had_focus = field.is_some();
    let Some(field) = field.filter(|_| open) else {
        if had_focus {
            world.resource_mut::<FundingMenu>().focus = None;
            focus.0 = false;
        }
        events.read().for_each(drop);
        return;
    };
    let mut changed = false;
    for event in events.read() {
        if event.state != ButtonState::Pressed {
            continue;
        }
        let mut menu = world.resource_mut::<FundingMenu>();
        match &event.logical_key {
            Key::Escape | Key::Enter => menu.focus = None,
            Key::Backspace => {
                if let Some(value) = menu.field_mut(&field) {
                    value.pop();
                }
            }
            Key::Character(typed) => {
                if let Some(value) = menu.field_mut(&field) {
                    value.extend(typed.chars().filter(char::is_ascii_digit));
                    value.truncate(3);
                }
            }
            _ => continue,
        }
        changed = true;
    }
    if changed {
        redraw(world);
    }
    focus.0 = world
        .get_resource::<FundingMenu>()
        .is_some_and(|m| m.focus.is_some());
}

/// Окно распределения средств.
pub struct FundingUiPlugin;

impl Plugin for FundingUiPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .resource_mut::<WindowKinds>()
            .register(KIND, window);
        app.add_systems(PreUpdate, keys.after(bevy::input::InputSystems));
    }
}

#[cfg(test)]
mod tests;
