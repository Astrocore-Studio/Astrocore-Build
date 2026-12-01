//! Строки товаров окна магазина: отбор поиском, порядок, категории-вкладки, цена,
//! скидка, надпись и доступность кнопки покупки. Образец — `StoreBoundUserInterface`
//! (`UpdateListingsWithSearchFilter`), `StoreMenu` (`UpdateListing`,
//! `PopulateStoreCategoryButtons`, `GetListingPriceString`, `GetDiscountString`),
//! `StoreListingControl` клиента SS14 @ 2f4a2aad.
//!
//! Как в SS14: поиск — по названию и описанию без учёта регистра; порядок — по
//! приоритету, затем по сумме цены; вкладки — категории найденных товаров по приоритету,
//! выбранная сбрасывается на первую, если её нет; товар, который ещё пополняется, —
//! с обратным отсчётом вместо цены; в скидке на несколько валют перед первой стоит
//! запятая («(, -50% ТК)»).

use astrocore_loc::LocArg;
use bevy_ecs::world::World;

use crate::examine::loc;
use crate::fixed_point::FixedPoint2;
use crate::store::data::{
    Currencies, Listing, StoreCategory, currency_prototype, listing_description, listing_name,
    store_category,
};

/// Товары, найденные поиском (`UpdateListingsWithSearchFilter`).
pub fn search_listings(world: &World, listings: &[Listing], search: &str) -> Vec<Listing> {
    let search = search.trim().to_lowercase();
    listings
        .iter()
        .filter(|l| {
            search.is_empty()
                || listing_name(world, l)
                    .trim()
                    .to_lowercase()
                    .contains(&search)
                || listing_description(world, l)
                    .trim()
                    .to_lowercase()
                    .contains(&search)
        })
        .cloned()
        .collect()
}

/// Порядок строк (`UpdateListing`): приоритет, затем сумма цены.
pub fn sorted_listings(listings: &[Listing]) -> Vec<Listing> {
    let mut sorted = listings.to_vec();
    sorted.sort_by_key(|l| {
        let total: i32 = l.cost().values().map(|c| c.0).sum();
        (l.priority, total)
    });
    sorted
}

/// Вкладки категорий по приоритету и выбранная (`PopulateStoreCategoryButtons`).
pub fn categories(
    world: &World,
    listings: &[Listing],
    current: &str,
) -> (Vec<StoreCategory>, String) {
    let mut all: Vec<StoreCategory> = Vec::new();
    for listing in listings {
        for id in &listing.categories {
            if all.iter().any(|c| &c.id == id) {
                continue;
            }
            if let Some(category) = store_category(world, id) {
                all.push(category);
            }
        }
    }
    all.sort_by_key(|c| c.priority);
    let mut current = current.to_owned();
    if all.iter().all(|c| c.id != current) {
        current.clear();
    }
    if current.is_empty()
        && let Some(first) = all.first()
    {
        current = first.id.clone();
    }
    (all, current)
}

fn currency_name(world: &World, currency: &str, amount: LocArg) -> String {
    let display = currency_prototype(world, currency)
        .map(|p| p.display_name)
        .unwrap_or_else(|| currency.to_owned());
    loc(world, &display, &[("amount", amount)])
}

fn amount_arg(amount: FixedPoint2) -> LocArg {
    LocArg::from(amount.double())
}

/// Баланс строками (`UpdateBalance`).
pub fn balance_text(world: &World, balance: &Currencies) -> String {
    let lines: Vec<String> = balance
        .iter()
        .map(|(currency, amount)| {
            let name = currency_name(world, currency, LocArg::from(1));
            loc(
                world,
                "store-ui-balance-display",
                &[
                    ("amount", amount_arg(*amount)),
                    ("currency", LocArg::from(name)),
                ],
            )
        })
        .collect();
    lines.join("\n")
}

/// Можно ли снимать наличные (`UpdateBalance`): валюта с наличными и не нулевая.
pub fn can_withdraw_any(world: &World, balance: &Currencies) -> bool {
    balance.iter().any(|(currency, amount)| {
        currency_prototype(world, currency)
            .is_some_and(|p| p.can_withdraw && p.cash.is_some() && *amount > FixedPoint2::ZERO)
    })
}

/// Цена строкой (`GetListingPriceString`).
pub fn price_text(world: &World, listing: &Listing) -> String {
    let cost = listing.cost();
    if cost.is_empty() {
        return loc(world, "store-currency-free", &[]);
    }
    let mut text = String::new();
    for (currency, amount) in &cost {
        let name = currency_name(world, currency, amount_arg(*amount));
        text.push_str(&loc(
            world,
            "store-ui-price-display",
            &[
                ("amount", amount_arg(*amount)),
                ("currency", LocArg::from(name)),
            ],
        ));
    }
    text.trim_end().to_owned()
}

/// Доля процентом без дробной части (`ToString("P0")`).
pub fn percent(value: f32) -> String {
    format!("{}%", (f64::from(value) * 100.0).round())
}

/// Скидка строкой (`GetDiscountString`).
pub fn discount_text(world: &World, listing: &Listing) -> String {
    if !listing.is_cost_modified() {
        return String::new();
    }
    let summary = listing.modifiers_summary_relative();
    if summary.len() > 1 {
        let mut text = String::from("(");
        for (currency, amount) in &summary {
            // Как в SS14: строка уже не пуста, запятая стоит и перед первой валютой.
            text.push_str(", ");
            let name = currency_prototype(world, currency)
                .map(|p| loc(world, &p.display_name, &[]))
                .unwrap_or_else(|| currency.clone());
            text.push_str(&loc(
                world,
                "store-ui-discount-display-with-currency",
                &[
                    ("amount", LocArg::from(percent(*amount))),
                    ("currency", LocArg::from(name)),
                ],
            ));
        }
        text.push(')');
        return text;
    }
    let amount = summary.values().next().copied().unwrap_or_default();
    loc(
        world,
        "store-ui-discount-display",
        &[("amount", LocArg::from(percent(amount)))],
    )
}

/// Сколько секунд товар ещё пополняется; `None` — уже можно купить.
pub fn restock_left(listing: &Listing, station_time: f64) -> Option<f64> {
    (listing.restock_time > station_time).then_some(listing.restock_time - station_time)
}

/// Отсчёт «мм:сс».
pub fn countdown(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    format!("{:02}:{:02}", total / 60, total % 60)
}

/// Строка товара в окне (`StoreListingControl`).
#[derive(Debug, Clone, PartialEq)]
pub struct ListingRow {
    pub name: String,
    pub description: String,
    /// Надпись кнопки: цена, «заперто» или отсчёт.
    pub button: String,
    pub discount: String,
    pub can_buy: bool,
}

/// Строка товара (`UpdateBuyButtonText`, `UpdateName`, `CanBuy`).
pub fn listing_row(
    world: &World,
    listing: &Listing,
    balance: &Currencies,
    station_time: f64,
) -> ListingRow {
    let restock = restock_left(listing, station_time);
    let mut name = listing_name(world, listing);
    if restock.is_some() {
        name.push_str(&loc(world, "store-ui-button-out-of-stock", &[]));
    }
    let (button, discount) = match restock {
        Some(left) => (countdown(left), String::new()),
        None if listing.locked => (loc(world, "store-listing-locked", &[]), String::new()),
        None => (price_text(world, listing), discount_text(world, listing)),
    };
    ListingRow {
        name,
        description: listing_description(world, listing),
        button,
        discount,
        can_buy: listing.can_buy_with(balance) && restock.is_none() && !listing.locked,
    }
}
