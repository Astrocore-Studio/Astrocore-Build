//! Скидки магазина: при выдаче магазина разыгрываются шесть скидок по весам категорий
//! скидок, скидочный товар попадает в категорию «Скидки»; купленный — теряет скидку.
//! Образец — `StoreDiscountSystem`, `StoreDiscountComponent` SS14 @ 2f4a2aad.
//!
//! Как в SS14: категория выбирается по накопленным весам; дошедшая до предела —
//! выбывает (без предела — никогда); в категории выбираются разные товары; новая цена —
//! целая часть случайного числа между нижней ценой скидки и исходной; если скидочного
//! товара нет в списке, применение скидок прерывается целиком.

use astrocore_ecs::EventWorldExt;
use bevy_ecs::world::World;

use super::components::{
    Store, StoreBuyFinished, StoreDiscount, StoreDiscountData, StoreInitialized,
};
use super::data::{Currencies, DiscountCategory, Listing, discount_categories};
use crate::fixed_point::FixedPoint2;

/// Категория магазина для скидочных товаров.
pub const DISCOUNTED_CATEGORY: &str = "DiscountedItems";
/// Сколько скидок разыгрывается.
pub const TOTAL_DISCOUNTS: usize = 6;

/// Категории с накопленными весами (`CategoriesWithCumulativeWeightMap`).
struct CumulativeWeights {
    categories: Vec<DiscountCategory>,
    weights: Vec<i32>,
    total: i32,
}

impl CumulativeWeights {
    fn new(prototypes: Vec<DiscountCategory>) -> Self {
        let mut categories = Vec::new();
        let mut weights = Vec::new();
        let mut total = 0;
        for category in prototypes {
            if category.max_items.is_some_and(|m| m <= 0) || category.weight <= 0 {
                continue;
            }
            total += category.weight;
            weights.push(total);
            categories.push(category);
        }
        Self {
            categories,
            weights,
            total,
        }
    }

    fn remove(&mut self, id: &str) {
        let Some(index) = self.categories.iter().position(|c| c.id == id) else {
            return;
        };
        let weight = self.categories[index].weight;
        for w in &mut self.weights[index + 1..] {
            *w -= weight;
        }
        self.total -= weight;
        self.categories.remove(index);
        self.weights.remove(index);
    }

    fn roll(&self, world: &mut World) -> Option<DiscountCategory> {
        let roll = crate::random::random(world).range(0, self.total);
        self.weights
            .iter()
            .position(|w| roll < *w)
            .map(|i| self.categories[i].clone())
    }
}

/// Сколько товаров со скидкой в каждой категории (`PickCategoriesToRoll`).
fn pick_categories(world: &mut World, total: usize) -> Vec<(String, i32)> {
    let mut weights = CumulativeWeights::new(discount_categories(world));
    let mut chosen: Vec<(String, i32)> = Vec::new();
    for _ in 0..total {
        let Some(category) = weights.roll(world) else {
            break;
        };
        let count = match chosen.iter_mut().find(|(id, _)| *id == category.id) {
            Some((_, count)) => {
                *count += 1;
                *count
            }
            None => {
                chosen.push((category.id.clone(), 1));
                1
            }
        };
        if category.max_items.is_some_and(|m| count >= m) {
            weights.remove(&category.id);
        }
    }
    chosen
}

/// Разные случайные элементы (`GetItems` без повторов): если просят не меньше, чем
/// есть, — все в случайном порядке.
fn pick_unique<T: Clone>(world: &mut World, items: &[T], count: usize) -> Vec<T> {
    let mut pool = items.to_vec();
    crate::random::shuffle(world, &mut pool);
    pool.truncate(count);
    pool
}

/// Скидка товара по валютам (`RollItemCost`): отрицательная поправка.
fn roll_item_cost(world: &mut World, listing: &Listing) -> Currencies {
    let mut discount = Currencies::new();
    for (currency, amount) in &listing.original_cost {
        let Some(down_to) = listing.discount_down_to.get(currency) else {
            continue;
        };
        let (min, max) = (down_to.double(), amount.double());
        let rolled = min + crate::random::random(world).next_f64() * (max - min);
        let discounted = *amount - FixedPoint2::from_f64(rolled.floor());
        discount.insert(currency.clone(), -discounted);
    }
    discount
}

/// Разыграть скидки (`InitializeDiscounts`, `RollItems`).
pub fn roll_discounts(
    world: &mut World,
    listings: &[Listing],
    total: usize,
) -> Vec<StoreDiscountData> {
    let chosen = pick_categories(world, total);
    let mut result = Vec::new();
    for (category, count) in chosen {
        let items: Vec<&Listing> = listings
            .iter()
            .filter(|l| {
                l.discount_category.as_deref() == Some(category.as_str())
                    && !l.discount_down_to.is_empty()
            })
            .collect();
        if items.is_empty() {
            continue;
        }
        for listing in pick_unique(world, &items, count.max(0) as usize) {
            let amount = roll_item_cost(world, listing);
            result.push(StoreDiscountData {
                listing_id: listing.id.clone(),
                count: 1,
                discount_category: category.clone(),
                discount_amount_by_currency: amount,
            });
        }
    }
    result
}

/// Применить скидки к каталогу (`ApplyDiscounts`).
fn apply_discounts(catalog: &mut [Listing], discounts: &[StoreDiscountData]) {
    for discount in discounts {
        if discount.count <= 0 {
            continue;
        }
        let Some(found) = catalog.iter_mut().find(|l| l.id == discount.listing_id) else {
            eprintln!("скидка на товар {}: товара нет", discount.listing_id);
            return;
        };
        found.add_cost_modifier(
            &discount.discount_category,
            discount.discount_amount_by_currency.clone(),
        );
        if !found.categories.iter().any(|c| c == DISCOUNTED_CATEGORY) {
            found.categories.push(DISCOUNTED_CATEGORY.to_owned());
        }
    }
}

fn on_store_initialized(world: &mut World, event: &StoreInitialized) {
    if !event.use_discounts {
        return;
    }
    let Some(catalog) = world
        .get::<Store>(event.store)
        .map(|s| s.full_listings_catalog.clone())
    else {
        return;
    };
    let listings: Vec<Listing> = event
        .listings
        .iter()
        .filter_map(|id| catalog.iter().find(|l| &l.id == id).cloned())
        .collect();
    let discounts = roll_discounts(world, &listings, TOTAL_DISCOUNTS);
    if let Some(mut store) = world.get_mut::<Store>(event.store) {
        apply_discounts(&mut store.full_listings_catalog, &discounts);
    }
    let mut entity = world.entity_mut(event.store);
    match entity.get_mut::<StoreDiscount>() {
        Some(mut comp) => comp.discounts = discounts,
        None => {
            entity.insert(StoreDiscount { discounts });
        }
    }
}

fn on_buy_finished(world: &mut World, event: &StoreBuyFinished) {
    let Some(mut comp) = world.get_mut::<StoreDiscount>(event.store) else {
        return;
    };
    let Some(discount) = comp
        .discounts
        .iter_mut()
        .find(|d| d.listing_id == event.listing)
    else {
        return;
    };
    if discount.count == 0 {
        return;
    }
    discount.count -= 1;
    if discount.count > 0 {
        return;
    }
    let source = discount.discount_category.clone();
    if let Some(mut store) = world.get_mut::<Store>(event.store)
        && let Some(listing) = store
            .full_listings_catalog
            .iter_mut()
            .find(|l| l.id == event.listing)
    {
        listing.remove_cost_modifier(&source);
        listing.categories.retain(|c| c != DISCOUNTED_CATEGORY);
    }
}

pub(super) fn install(world: &mut World) {
    world
        .subscribe_broadcast::<StoreInitialized>(|world, event| on_store_initialized(world, event));
    world.subscribe_broadcast::<StoreBuyFinished>(|world, event| on_buy_finished(world, event));
}
