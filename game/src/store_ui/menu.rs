//! Окно магазина: название, баланс, кнопки «снять» и «вернуть», поиск, вкладки
//! категорий, товары (значок, название, описание, скидка, кнопка с ценой) и подвал
//! предателя. Образец — `StoreMenu`, `StoreBoundUserInterface`, `StoreListingControl`
//! клиента SS14 @ 2f4a2aad.
//!
//! Как в SS14: покупка отправляет товар и источник звука — сущность окна; кнопка
//! «вернуть» видна, только если возврат разрешён; «снять» недоступна без снимаемой
//! валюты. Отличие: поиск — поле, в которое печатают после щелчка; описание — без
//! разметки.

use astrocore_client::{UiAction, UiStyle, spawn_button, spawn_label};
use astrocore_ecs::GameTime;
use astrocore_net::NetEntity;
use astrocore_ui::{OpenUi, UiWorldExt};
use bevy::prelude::*;
use bevy::ui::DeprecatedInteraction as Interaction;
use bevy_ecs::world::World as GameWorld;

use super::icons::{StoreListingIcon, listing_sprite};
use super::listing::{
    balance_text, can_withdraw_any, categories, listing_row, search_listings, sorted_listings,
};
use super::{DIM, FIELD, FIELD_FOCUSED, SELECTED, StoreMenu, disabled_button, edit_menu};
use crate::examine::{loc, strip_markup};
use crate::game_ticker::ClientLobby;
use crate::store::components::{
    StoreBuyListingMessage, StoreRequestRefundMessage, StoreUpdateState,
};
use crate::store::{STORE_UI_KEY, Store};

const ICON: f32 = 32.0;

/// Время раунда на клиенте, секунды (`CurTime - RoundStartTimeSpan`).
pub(super) fn station_time(world: &GameWorld) -> f64 {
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
    let store = ui.entity;
    let state = ui.state::<StoreUpdateState>().unwrap_or_default();
    let menu = world
        .get_resource::<StoreMenu>()
        .filter(|m| m.store == Some(store))
        .cloned()
        .unwrap_or_default();
    let title = world
        .get::<Store>(store)
        .map_or("store-ui-default-title".to_owned(), |s| s.name.clone());
    spawn_label(commands, content, style, &loc(world, &title, &[]));

    // Баланс и кнопки.
    let top = commands
        .spawn((
            ChildOf(content),
            Node {
                column_gap: Val::Px(8.0),
                align_items: AlignItems::Center,
                ..default()
            },
        ))
        .id();
    spawn_label(commands, top, style, &balance_text(world, &state.balance));
    let withdraw = loc(world, "store-ui-default-withdraw-text", &[]);
    if can_withdraw_any(world, &state.balance) {
        spawn_button(
            commands,
            top,
            style,
            &withdraw,
            UiAction::new(move |world| {
                edit_menu(world, store, |m| m.withdraw_open = !m.withdraw_open);
            }),
        );
    } else {
        disabled_button(commands, top, style, &withdraw);
    }
    if state.allow_refund {
        spawn_button(
            commands,
            top,
            style,
            &loc(world, "store-ui-refund-text", &[]),
            UiAction::new(move |world| {
                world.send_ui_message(store, STORE_UI_KEY, &StoreRequestRefundMessage);
            }),
        );
    }
    if menu.withdraw_open {
        super::withdraw::section(
            commands,
            content,
            world,
            style,
            store,
            &state.balance,
            menu.withdraw_amount,
        );
    }

    // Поиск.
    let shown = if menu.focused {
        format!("{}_", menu.search)
    } else if menu.search.is_empty() {
        loc(world, "window-search-bar-placeholder", &[])
    } else {
        menu.search.clone()
    };
    let search = commands
        .spawn((
            ChildOf(content),
            Interaction::default(),
            Node {
                min_height: Val::Px(24.0),
                min_width: Val::Px(480.0),
                padding: UiRect::axes(Val::Px(6.0), Val::Px(4.0)),
                margin: UiRect::vertical(Val::Px(4.0)),
                ..default()
            },
            BackgroundColor(if menu.focused { FIELD_FOCUSED } else { FIELD }),
            UiAction::new(move |world| edit_menu(world, store, |m| m.focused = true)),
        ))
        .id();
    let text = commands
        .spawn((ChildOf(search), style.text(shown, 13.0)))
        .id();
    if menu.search.is_empty() && !menu.focused {
        commands.entity(text).insert(TextColor(DIM));
    }

    // Вкладки и товары.
    let found = search_listings(world, &state.listings, &menu.search);
    let (tabs, current) = categories(world, &found, &menu.category);
    let body = commands
        .spawn((
            ChildOf(content),
            Node {
                column_gap: Val::Px(8.0),
                ..default()
            },
        ))
        .id();
    let column = commands
        .spawn((
            ChildOf(body),
            Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(2.0),
                ..default()
            },
        ))
        .id();
    for category in tabs {
        let id = category.id.clone();
        let button = spawn_button(
            commands,
            column,
            style,
            &loc(world, &category.name, &[]),
            UiAction::new(move |world| {
                let id = id.clone();
                edit_menu(world, store, |m| m.category = id);
            }),
        );
        if category.id == current {
            commands.entity(button).insert(BackgroundColor(SELECTED));
        }
    }
    let list = commands
        .spawn((
            ChildOf(body),
            Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(4.0),
                min_width: Val::Px(360.0),
                max_height: Val::Px(400.0),
                overflow: Overflow::scroll_y(),
                ..default()
            },
        ))
        .id();
    let time = station_time(world);
    let source = world.get::<NetEntity>(store).copied();
    for listing in sorted_listings(&found) {
        if !listing.categories.contains(&current) {
            continue;
        }
        let row = listing_row(world, &listing, &state.balance, time);
        let line = commands
            .spawn((
                ChildOf(list),
                Node {
                    column_gap: Val::Px(8.0),
                    align_items: AlignItems::Center,
                    ..default()
                },
            ))
            .id();
        let icon = commands
            .spawn((
                ChildOf(line),
                Node {
                    width: Val::Px(ICON),
                    height: Val::Px(ICON),
                    flex_shrink: 0.0,
                    ..default()
                },
            ))
            .id();
        if let Some(sprite) = listing_sprite(world, &listing) {
            commands.entity(icon).insert(StoreListingIcon(sprite));
        }
        let text = commands
            .spawn((
                ChildOf(line),
                Node {
                    flex_direction: FlexDirection::Column,
                    flex_grow: 1.0,
                    max_width: Val::Px(300.0),
                    ..default()
                },
            ))
            .id();
        spawn_label(commands, text, style, &row.name);
        if !row.description.is_empty() {
            commands
                .spawn((
                    ChildOf(text),
                    style.text(strip_markup(&row.description), 12.0),
                ))
                .insert(TextColor(DIM));
        }
        if !row.discount.is_empty() {
            spawn_label(commands, text, style, &row.discount);
        }
        if !row.can_buy {
            disabled_button(commands, line, style, &row.button);
            continue;
        }
        let message = StoreBuyListingMessage {
            listing: listing.id.clone(),
            sound_source: source,
        };
        spawn_button(
            commands,
            line,
            style,
            &row.button,
            UiAction::new(move |world| world.send_ui_message(store, STORE_UI_KEY, &message)),
        );
    }

    // Подвал предателя.
    if state.show_footer {
        let footer = commands
            .spawn((
                ChildOf(content),
                Node {
                    column_gap: Val::Px(16.0),
                    margin: UiRect::top(Val::Px(6.0)),
                    ..default()
                },
            ))
            .id();
        for key in ["store-ui-traitor-flavor", "store-ui-traitor-warning"] {
            commands
                .spawn((ChildOf(footer), style.text(loc(world, key, &[]), 12.0)))
                .insert(TextColor(DIM));
        }
    }
}
