//! Снятие наличных: число от 1 до наибольшего баланса и кнопка на каждую снимаемую
//! валюту (недоступна, если её меньше выбранного числа); нажатие отправляет просьбу и
//! закрывает выбор. Образец — `StoreWithdrawWindow` клиента SS14 @ 2f4a2aad.
//!
//! Отличие: выбор — часть окна магазина, а не отдельное окно; ползунок — кнопки
//! «−10», «−1», «+1», «+10»; кнопки строятся по текущему балансу, а не по балансу на
//! момент открытия.

use astrocore_client::{UiAction, UiStyle, spawn_button, spawn_label};
use astrocore_loc::LocArg;
use astrocore_ui::UiWorldExt;
use bevy::prelude::*;
use bevy_ecs::entity::Entity as GameEntity;
use bevy_ecs::world::World as GameWorld;

use super::{disabled_button, edit_menu};
use crate::examine::loc;
use crate::store::STORE_UI_KEY;
use crate::store::components::StoreRequestWithdrawMessage;
use crate::store::data::{Currencies, currency_prototype};

/// Кнопка валюты: валюта, надпись, сколько её есть.
#[derive(Debug, Clone, PartialEq)]
pub struct WithdrawButton {
    pub currency: String,
    pub text: String,
    pub amount: i32,
}

/// Кнопки снимаемых валют (`CreateCurrencyButtons`).
pub fn withdraw_buttons(world: &GameWorld, balance: &Currencies) -> Vec<WithdrawButton> {
    balance
        .iter()
        .filter_map(|(currency, amount)| {
            let proto = currency_prototype(world, currency)?;
            if !proto.can_withdraw {
                return None;
            }
            let name = loc(
                world,
                &proto.display_name,
                &[("amount", LocArg::from(amount.double()))],
            );
            Some(WithdrawButton {
                currency: currency.clone(),
                text: loc(
                    world,
                    "store-withdraw-button-ui",
                    &[("currency", LocArg::from(name))],
                ),
                amount: amount.int(),
            })
        })
        .collect()
}

/// Наибольшее число для снятия: наибольший баланс среди всех валют.
pub fn max_withdraw(balance: &Currencies) -> i32 {
    balance.values().map(|a| a.int()).max().unwrap_or(0)
}

/// Выбранное число в пределах `1..=max`.
pub fn clamp_amount(amount: i32, max: i32) -> i32 {
    amount.min(max).max(1)
}

pub(super) fn section(
    commands: &mut Commands,
    parent: Entity,
    world: &GameWorld,
    style: &UiStyle,
    store: GameEntity,
    balance: &Currencies,
    chosen: i32,
) {
    let max = max_withdraw(balance);
    let value = clamp_amount(chosen, max);
    let row = commands
        .spawn((
            ChildOf(parent),
            Node {
                column_gap: Val::Px(4.0),
                align_items: AlignItems::Center,
                ..default()
            },
        ))
        .id();
    for step in [-10, -1] {
        spawn_button(
            commands,
            row,
            style,
            &step.to_string(),
            UiAction::new(move |world| {
                edit_menu(world, store, |m| {
                    m.withdraw_amount = clamp_amount(value + step, max)
                });
            }),
        );
    }
    spawn_label(commands, row, style, &value.to_string());
    for step in [1, 10] {
        spawn_button(
            commands,
            row,
            style,
            &format!("+{step}"),
            UiAction::new(move |world| {
                edit_menu(world, store, |m| {
                    m.withdraw_amount = clamp_amount(value + step, max)
                });
            }),
        );
    }
    for button in withdraw_buttons(world, balance) {
        if button.amount < value {
            disabled_button(commands, parent, style, &button.text);
            continue;
        }
        let message = StoreRequestWithdrawMessage {
            currency: button.currency.clone(),
            amount: value,
        };
        spawn_button(
            commands,
            parent,
            style,
            &button.text,
            UiAction::new(move |world| {
                world.send_ui_message(store, STORE_UI_KEY, &message);
                edit_menu(world, store, |m| m.withdraw_open = false);
            }),
        );
    }
}
