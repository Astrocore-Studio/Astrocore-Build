//! Окно микроволновки на клиенте: слева — содержимое (нажатие вынимает предмет), подсвечено,
//! пока печь греет непустая; справа — время готовки (отсчёт, пока греет), кнопки «мгновенно»
//! и 5–30 с, «Старт» и «Выгрузить всё» (недоступны, пока греет или пусто); внизу — надписи
//! на корпусе. Образец — `MicrowaveBoundUserInterface`, `MicrowaveMenu`,
//! `MicrowaveCookTimeButton` клиента SS14 @ 2f4a2aad.
//!
//! У предметов содержимого — значок их спрайта (`GetEntityIcon`; компонента `Icon` у
//! сущностей клиента нет — всегда первый слой спрайта).
//!
//! Как в SS14: кнопки 5–30 с отсылают номер кнопки 7 (общая переменная цикла в замыкании),
//! поэтому подпись времени у них — число секунд, а подсвечивается нажатая по времени.

use astrocore_client::{Game, UiAction, UiStyle, WindowKinds, spawn_button, spawn_label};
use astrocore_ecs::GameTime;
use astrocore_net::{ClientNet, NetEntities};
use astrocore_ui::{OpenUi, OpenUis, UiWorldExt};
use bevy::prelude::*;
use bevy_ecs::world::World as GameWorld;

use crate::cargo_ui::spawn_icon;
use crate::examine::loc;
use crate::hands_hud::entity_texture;
use crate::microwave::{
    MicrowaveEject, MicrowaveEjectSolidIndexed, MicrowaveSelectCookTime, MicrowaveStartCook,
    MicrowaveUiState, UI_KEY,
};

const KIND: &str = "MicrowaveBoundUserInterface";
const SELECTED: Color = Color::srgb(0.30, 0.45, 0.65);
const DISABLED: Color = Color::srgba(0.12, 0.12, 0.14, 1.0);
const DIM: Color = Color::srgb(0.6, 0.6, 0.65);
/// Подсветка содержимого, пока греет (`Color.DarkGoldenrod`).
const LIT: Color = Color::srgb(0.722, 0.525, 0.043);
const UNLIT: Color = Color::srgb(0.106, 0.106, 0.118);

fn server_now(world: &GameWorld) -> f64 {
    let Some(time) = world.get_resource::<GameTime>() else {
        return 0.0;
    };
    match world.get_resource::<ClientNet>() {
        Some(net) => time.time_of(net.applied).as_secs_f64(),
        None => time.cur_time().as_secs_f64(),
    }
}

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

/// Подпись времени (`microwave-bound-user-interface-cook-time-label`).
pub fn cook_time_label(world: &GameWorld, state: &MicrowaveUiState, now: f64) -> String {
    let time = if state.active && state.cook_time_end > now {
        (state.cook_time_end - now).ceil().to_string()
    } else if state.current_cook_time_button_index == 0 {
        loc(world, "microwave-menu-instant-button", &[])
    } else {
        state.current_cook_timer_time.to_string()
    };
    loc(
        world,
        "microwave-bound-user-interface-cook-time-label",
        &[("time", time.into())],
    )
}

fn window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let entity = ui.entity;
    let state = ui.state::<MicrowaveUiState>().unwrap_or_default();
    let empty = state.contents.is_empty();
    let body = commands
        .spawn((
            ChildOf(content),
            Node {
                column_gap: Val::Px(12.0),
                ..default()
            },
        ))
        .id();
    let ingredients = column(commands, body, 220.0);
    commands
        .entity(ingredients)
        .insert(BackgroundColor(if state.active && !empty {
            LIT
        } else {
            UNLIT
        }));
    for (net, name) in &state.contents {
        let net = *net;
        let texture = world
            .get_resource::<NetEntities>()
            .and_then(|n| n.entity(net))
            .and_then(|e| entity_texture(world, e));
        let button = if state.active {
            disabled_button(commands, ingredients, style, name)
        } else {
            spawn_button(
                commands,
                ingredients,
                style,
                name,
                UiAction::new(move |world| {
                    world.send_ui_message(
                        entity,
                        UI_KEY,
                        &MicrowaveEjectSolidIndexed { entity_id: net },
                    );
                }),
            )
        };
        if let Some(texture) = texture {
            spawn_icon(commands, button, texture, true);
        }
    }
    let controls = column(commands, body, 180.0);
    spawn_label(
        commands,
        controls,
        style,
        &cook_time_label(world, &state, server_now(world)),
    );
    let times: Vec<(i32, u32, String)> =
        std::iter::once((0, 0, loc(world, "microwave-menu-instant-button", &[])))
            .chain((1..=6).map(|i| (7, i * 5, (i * 5).to_string())))
            .collect();
    for (index, time, text) in times {
        if state.active {
            disabled_button(commands, controls, style, &text);
            continue;
        }
        let node = spawn_button(
            commands,
            controls,
            style,
            &text,
            UiAction::new(move |world| {
                world.send_ui_message(
                    entity,
                    UI_KEY,
                    &MicrowaveSelectCookTime {
                        button_index: index,
                        new_cook_time: time,
                    },
                );
            }),
        );
        if time == state.current_cook_timer_time {
            commands.entity(node).insert(BackgroundColor(SELECTED));
        }
    }
    let start = loc(world, "microwave-menu-start-button", &[]);
    let eject = loc(world, "microwave-menu-eject-all-text", &[]);
    if state.active || empty {
        disabled_button(commands, controls, style, &start);
        disabled_button(commands, controls, style, &eject);
    } else {
        spawn_button(
            commands,
            controls,
            style,
            &start,
            UiAction::new(move |world| world.send_ui_message(entity, UI_KEY, &MicrowaveStartCook)),
        );
        spawn_button(
            commands,
            controls,
            style,
            &eject,
            UiAction::new(move |world| world.send_ui_message(entity, UI_KEY, &MicrowaveEject)),
        );
    }
    let footer = commands
        .spawn((
            ChildOf(content),
            Node {
                column_gap: Val::Px(12.0),
                margin: UiRect::top(Val::Px(6.0)),
                ..default()
            },
        ))
        .id();
    for key in [
        "microwave-menu-footer-flavor-left",
        "microwave-menu-footer-flavor-right",
    ] {
        commands
            .spawn((ChildOf(footer), style.text(loc(world, key, &[]), 12.0)))
            .insert(TextColor(DIM));
    }
}

/// Пока печь греет, отсчёт перерисовывается каждую секунду (`FrameUpdate`).
fn tick(mut game: ResMut<Game>, mut shown: Local<u64>) {
    let world = &mut game.0;
    let active = world.get_resource::<OpenUis>().is_some_and(|open| {
        open.list
            .iter()
            .any(|ui| ui.kind == KIND && ui.state::<MicrowaveUiState>().is_some_and(|s| s.active))
    });
    if !active {
        return;
    }
    let step = server_now(world) as u64;
    if *shown != step {
        *shown = step;
        if let Some(mut open) = world.get_resource_mut::<OpenUis>() {
            open.revision += 1;
        }
    }
}

/// Окно микроволновки.
pub struct MicrowaveUiPlugin;

impl Plugin for MicrowaveUiPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .resource_mut::<WindowKinds>()
            .register(KIND, window);
        app.add_systems(Update, tick);
    }
}
