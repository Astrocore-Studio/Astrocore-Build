//! Магазин: баланс по валютам, каталог товаров из прототипов с условиями и скидками,
//! покупка, снятие наличных, возврат покупок, копилки валюты, удалённый доступ (КПК с
//! аплинком). Образец — `SharedStoreSystem`, `StoreSystem`, `StoreDiscountSystem`
//! SS14 @ 2f4a2aad; подмодули повторяют их части (partial-классы).
//!
//! Как в SS14: ядро общее для аплинка предателя, книги волшебника, магазина ревенанта и
//! генокрада; окно открывается через `ActivatableUI`, действие встроенного магазина
//! или удалённый доступ. Нет пока: окна магазина на клиенте, аплинка (выдача магазина
//! предателю, кодовый замок КПК), имплантов, фракций NPC и щита разума в журнале,
//! улучшений действий.

pub mod balance;
pub mod command;
pub mod components;
pub mod conditions;
pub mod data;
pub mod discounts;
pub mod generator;
pub mod listings;
pub mod purchase;
pub mod refund;
pub mod ui;

pub use balance::{get_store, try_add_currency, try_add_currency_entity};
pub use components::{
    Currency, RemoteStore, STORE_UI_KEY, Store, StoreBuyFinished, StoreCurrencyGenerator,
    StoreDiscount, StoreInitialized, StoreRefund, StoreUpdateState,
};
pub use data::{Currencies, Listing};
pub use listings::{get_available_listings, refresh_all_listings};
pub use ui::{toggle_ui, update_user_interface};

use astrocore_ecs::RegistryWorldExt;
use astrocore_ui::UiWorldExt;
use bevy_ecs::world::World;

use crate::Side;

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Store>();
    world.register_data_component::<Currency>();
    world.register_data_component::<RemoteStore>();
    world.register_data_component::<StoreCurrencyGenerator>();
    world.register_data_component::<StoreDiscount>();
    world.register_data_component::<StoreRefund>();
    if !side.is_server() {
        return;
    }
    world.register_ui_message::<components::StoreBuyListingMessage>();
    world.register_ui_message::<components::StoreRequestWithdrawMessage>();
    world.register_ui_message::<components::StoreRequestRefundMessage>();
    world.register_ui_message::<components::StoreRequestUpdateInterfaceMessage>();
    balance::install(world);
    ui::install(world);
    purchase::install(world);
    refund::install(world);
    generator::install(world);
    discounts::install(world);
    command::install(world);
}

#[cfg(test)]
mod tests;
