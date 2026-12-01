//! Ящик излишков Синдиката: при появлении наполняется случайными товарами магазина на
//! заданную сумму. Образец — `SurplusBundleSystem`, `SurplusBundleComponent`
//! SS14 @ 2f4a2aad.
//!
//! Как в SS14: покупатель для условий — сам ящик; товары упорядочены по возрастанию
//! цены, но выбор идёт от первого подходящего до конца списка, поэтому последний товар
//! может выйти за сумму; если доступных товаров нет — пусто.

use astrocore_ecs::{EventWorldExt, MapInit, RegistryWorldExt};
use astrocore_map::{SpawnWorldExt, TransformWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::entity_storage::EntityStorageWorldExt;
use crate::store::Store;
use crate::store::data::Listing;
use crate::store::listings::get_available_from;

fn twenty() -> i32 {
    20
}

/// Ящик излишков (`SurplusBundleComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurplusBundle {
    #[serde(default = "twenty")]
    pub total_price: i32,
}

fn total_cost(listing: &Listing) -> i32 {
    listing.cost().values().map(|c| c.0).sum()
}

/// Случайное содержимое (`GetRandomContent`).
pub fn random_content(world: &mut World, bundle: Entity) -> Vec<Listing> {
    let Some(total_price) = world
        .get::<SurplusBundle>(bundle)
        .map(|b| b.total_price * 100)
    else {
        return Vec::new();
    };
    let Some(categories) = world.get::<Store>(bundle).map(|s| s.categories.clone()) else {
        return Vec::new();
    };
    let mut listings = get_available_from(world, bundle, None, &categories, None);
    listings.sort_by_key(total_cost);
    let mut chosen = Vec::new();
    if listings.is_empty() {
        return chosen;
    }
    let mut spent = 0;
    let mut index = 0;
    while spent < total_price {
        let remaining = total_price - spent;
        while total_cost(&listings[index]) > remaining {
            index += 1;
            if index >= listings.len() {
                return chosen;
            }
        }
        let pick = crate::random::random(world).range(index as i32, listings.len() as i32) as usize;
        let item = listings[pick].clone();
        spent += total_cost(&item);
        chosen.push(item);
    }
    chosen
}

/// Наполнить ящик (`FillStorage`).
fn fill(world: &mut World, bundle: Entity) {
    if world.get::<Store>(bundle).is_none() {
        return;
    }
    let Some(at) = world.coordinates(bundle) else {
        return;
    };
    for listing in random_content(world, bundle) {
        let Some(prototype) = listing.product_entity else {
            continue;
        };
        if let Ok(item) = world.spawn_attached(&prototype, at) {
            world.entity_storage_insert(item, bundle);
        }
    }
}

pub(super) fn register(world: &mut World) {
    world.register_data_component::<SurplusBundle>();
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<SurplusBundle, MapInit>(|world, bundle, _| fill(world, bundle));
}
