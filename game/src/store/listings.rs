//! Каталог магазина: обновить из прототипов с сохранением поправок цены, добавить товар,
//! выбрать доступные покупателю. Образец — `SharedStoreSystem.Listings` SS14 @ 2f4a2aad.
//!
//! Как в SS14: товар доступен, если у него есть категория магазина и условия выполнены;
//! проверка условий останавливается на первом невыполненном — если оно «запирающее»,
//! товар показан запертым, иначе скрыт; покупатель — разум сущности, если он есть.

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::Store;
use super::conditions::ConditionArgs;
use super::data::{Listing, all_listings, listing_prototype};
use crate::mind::Mind;

/// Обновить каталог из прототипов (`RefreshAllListings`): поправки цены переносятся.
pub fn refresh_all_listings(world: &mut World, store: Entity) {
    let mut new_state = all_listings(world);
    let Some(mut comp) = world.get_mut::<Store>(store) else {
        return;
    };
    for previous in &comp.full_listings_catalog {
        if !previous.is_cost_modified() {
            continue;
        }
        let Some(found) = new_state.iter_mut().find(|l| l.id == previous.id) else {
            continue;
        };
        for (source, modifier) in &previous.cost_modifiers {
            found.add_cost_modifier(source, modifier.clone());
        }
    }
    comp.full_listings_catalog = new_state;
}

/// Добавить товар из прототипа (`TryAddListing`).
pub fn try_add_listing(world: &mut World, store: Entity, listing: &str) -> bool {
    let Some(listing) = listing_prototype(world, listing) else {
        eprintln!("магазин: нет товара {listing}");
        return false;
    };
    let Some(mut comp) = world.get_mut::<Store>(store) else {
        return false;
    };
    comp.full_listings_catalog.push(listing);
    true
}

/// Покупатель для условий (`GetBuyerMind`): разум сущности, если она сама не разум.
pub fn buyer_mind(world: &World, buyer: Entity) -> Entity {
    if world.get::<Mind>(buyer).is_none()
        && let Some(mind) = crate::mind::mind_of(world, buyer)
    {
        return mind;
    }
    buyer
}

/// Есть ли у товара категория из списка (`ListingHasCategory`).
pub fn listing_has_category(listing: &Listing, categories: &[String]) -> bool {
    categories.iter().any(|c| listing.categories.contains(c))
}

/// Проверить условия товара и отметить запертость; `false` — товар скрыт.
fn filter_listing(
    world: &World,
    buyer: Entity,
    store: Option<Entity>,
    listing: &mut Listing,
) -> bool {
    let Some(conditions) = &listing.conditions else {
        return true;
    };
    let args = ConditionArgs {
        buyer: buyer_mind(world, buyer),
        store,
        listing,
    };
    let mut locked = false;
    let mut failed = false;
    for condition in conditions {
        if !condition.check(world, &args) {
            if condition.lock {
                locked = true;
            } else {
                failed = true;
            }
            break;
        }
    }
    listing.locked = locked && !failed;
    !failed
}

/// Доступные покупателю товары магазина (`GetAvailableListings`): отметка запертости
/// сохраняется в каталоге.
pub fn get_available_listings(world: &mut World, buyer: Entity, store: Entity) -> Vec<Listing> {
    let Some(comp) = world.get::<Store>(store) else {
        return Vec::new();
    };
    let mut catalog = comp.full_listings_catalog.clone();
    let categories = comp.categories.clone();
    let mut available = Vec::new();
    for listing in &mut catalog {
        if !listing_has_category(listing, &categories) {
            continue;
        }
        if filter_listing(world, buyer, Some(store), listing) {
            available.push(listing.clone());
        }
    }
    if let Some(mut comp) = world.get_mut::<Store>(store) {
        for (stored, updated) in comp.full_listings_catalog.iter_mut().zip(&catalog) {
            stored.locked = updated.locked;
        }
    }
    available
}

/// Доступные товары из готового списка без магазина (`GetAvailableListings` со списком).
pub fn get_available_from(
    world: &World,
    buyer: Entity,
    listings: Option<Vec<Listing>>,
    categories: &[String],
    store: Option<Entity>,
) -> Vec<Listing> {
    let listings = listings.unwrap_or_else(|| all_listings(world));
    listings
        .into_iter()
        .filter_map(|mut listing| {
            if !listing_has_category(&listing, categories) {
                return None;
            }
            filter_listing(world, buyer, store, &mut listing).then_some(listing)
        })
        .collect()
}
