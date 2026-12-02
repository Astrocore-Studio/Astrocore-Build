//! Окно КПК: владелец, карта и должность, станция, уровень тревоги с указаниями, время
//! станции, адрес; кнопки «вынуть карту», «вынуть ручку», «звонок», «аплинк» и «закрыть
//! аплинк» (последние две — при открытом аплинке). Образец — `PdaMenu`,
//! `PdaBoundUserInterface` клиента SS14 @ 2f4a2aad.
//!
//! Запущенная программа заменяет главную страницу; список программ — под кнопками.
//! Содержимое — в рамке цветов КПК (`frame`).
//!
//! Отличия: одна страница вместо вкладок «главная», «программы», «настройки»; строки не
//! копируются в буфер обмена; уровень тревоги — без цвета.

use astrocore_client::RichText;
use astrocore_client::{UiAction, UiStyle, spawn_button, spawn_label};
use astrocore_ecs::GameTime;
use astrocore_loc::LocArg;
use astrocore_ui::{OpenUi, UiWorldExt};
use bevy::prelude::*;
use bevy_ecs::world::World as GameWorld;

use crate::access::{PDA_ID_SLOT, PDA_PEN_SLOT};
use crate::alert_level::alert_level_data;
use crate::examine::loc;
use crate::game_ticker::ClientLobby;
use crate::item_slots::ItemSlotButtonPressed;
use crate::pda::PDA_UI_KEY;
use crate::pda::system::{
    PdaLockUplinkMessage, PdaShowRingtoneMessage, PdaShowUplinkMessage, PdaUpdateState,
};
use astrocore_loc::remove_markup;

/// Время станции «чч:мм:сс».
pub fn station_time_text(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    format!(
        "{:02}:{:02}:{:02}",
        total / 3600,
        total / 60 % 60,
        total % 60
    )
}

/// Строки главной страницы (`UpdateState`).
pub fn home_lines(world: &GameWorld, state: &PdaUpdateState, station_time: f64) -> Vec<String> {
    let info = &state.pda_owner_info;
    let mut lines = Vec::new();
    if let Some(owner) = &info.actual_owner_name {
        lines.push(loc(
            world,
            "comp-pda-ui-owner",
            &[("actualOwnerName", LocArg::from(remove_markup(owner)))],
        ));
    }
    if info.id_owner.is_some() || info.job_title.is_some() {
        let owner = info
            .id_owner
            .clone()
            .unwrap_or_else(|| loc(world, "comp-pda-ui-unknown", &[]));
        let job = info
            .job_title
            .clone()
            .unwrap_or_else(|| loc(world, "comp-pda-ui-unassigned", &[]));
        lines.push(loc(
            world,
            "comp-pda-ui",
            &[
                ("owner", LocArg::from(remove_markup(&owner))),
                ("jobTitle", LocArg::from(remove_markup(&job))),
            ],
        ));
    } else {
        lines.push(loc(world, "comp-pda-ui-blank", &[]));
    }
    let station = state
        .station_name
        .clone()
        .unwrap_or_else(|| loc(world, "comp-pda-ui-unknown", &[]));
    lines.push(loc(
        world,
        "comp-pda-ui-station",
        &[("station", LocArg::from(station))],
    ));
    let (level, instructions) = alert_level_data(world, info.station_alert_level.as_deref());
    lines.push(loc(
        world,
        "comp-pda-ui-station-alert-level",
        &[
            (
                "color",
                LocArg::from(info.station_alert_color.clone().unwrap_or_default()),
            ),
            ("level", LocArg::from(level)),
        ],
    ));
    lines.push(loc(
        world,
        "comp-pda-ui-station-time",
        &[("time", LocArg::from(station_time_text(station_time)))],
    ));
    lines.push(loc(
        world,
        "comp-pda-ui-station-alert-level-instructions",
        &[("instructions", LocArg::from(instructions))],
    ));
    lines
}

fn station_time(world: &GameWorld) -> f64 {
    let now = world
        .get_resource::<GameTime>()
        .map(|t| t.cur_time())
        .unwrap_or_default();
    world
        .get_resource::<ClientLobby>()
        .map_or(0.0, |l| f64::from(l.round_time(now)))
}

pub(super) fn window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let pda = ui.entity;
    let content = super::frame::pda_frame(commands, content, world, style, pda);
    let state: PdaUpdateState =
        crate::cartridge_loader_ui::host_state(world, pda).unwrap_or_default();
    // Запущенная программа заменяет главную страницу (`ToProgramView`).
    if crate::cartridge_loader_ui::spawn_active_program(
        commands,
        content,
        world,
        style,
        pda,
        PDA_UI_KEY,
        &state.loader,
    ) {
        return;
    }
    for line in home_lines(world, &state, station_time(world)) {
        commands.spawn((ChildOf(content), RichText::new(line, 14.0)));
    }
    let address = state
        .address
        .as_deref()
        .map_or(" - ".to_owned(), str::to_uppercase);
    spawn_label(commands, content, style, &format!("Robust#OS ™  {address}"));

    let row = commands
        .spawn((
            ChildOf(content),
            Node {
                column_gap: Val::Px(6.0),
                flex_wrap: FlexWrap::Wrap,
                ..default()
            },
        ))
        .id();
    let has_id =
        state.pda_owner_info.id_owner.is_some() || state.pda_owner_info.job_title.is_some();
    let mut buttons: Vec<(String, UiAction)> = Vec::new();
    if has_id {
        buttons.push((
            loc(world, "comp-pda-ui-eject-id-button", &[]),
            UiAction::new(move |world| {
                world.send_ui_message(pda, PDA_UI_KEY, &ItemSlotButtonPressed::new(PDA_ID_SLOT));
            }),
        ));
    }
    if state.has_pen {
        buttons.push((
            loc(world, "comp-pda-ui-eject-pen-button", &[]),
            UiAction::new(move |world| {
                world.send_ui_message(pda, PDA_UI_KEY, &ItemSlotButtonPressed::new(PDA_PEN_SLOT));
            }),
        ));
    }
    buttons.push((
        loc(world, "comp-pda-ui-ringtone-button", &[]),
        UiAction::new(move |world| {
            world.send_ui_message(pda, PDA_UI_KEY, &PdaShowRingtoneMessage);
        }),
    ));
    if state.has_uplink {
        buttons.push((
            loc(world, "pda-bound-user-interface-show-uplink-title", &[]),
            UiAction::new(move |world| {
                world.send_ui_message(pda, PDA_UI_KEY, &PdaShowUplinkMessage);
            }),
        ));
        buttons.push((
            loc(world, "pda-bound-user-interface-lock-uplink-title", &[]),
            UiAction::new(move |world| {
                world.send_ui_message(pda, PDA_UI_KEY, &PdaLockUplinkMessage);
            }),
        ));
    }
    for (text, action) in buttons {
        spawn_button(commands, row, style, &text, action);
    }
    // Программы (`ProgramList`).
    if !state.loader.programs.is_empty() {
        spawn_label(
            commands,
            content,
            style,
            &loc(world, "comp-pda-io-program-list-button", &[]),
        );
        crate::cartridge_loader_ui::spawn_programs(
            commands,
            content,
            world,
            style,
            pda,
            PDA_UI_KEY,
            &state.loader,
        );
    }
}
