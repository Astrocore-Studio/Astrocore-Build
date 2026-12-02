//! Значки товаров магазина: свой значок товара, иначе значок прототипа сущности товара;
//! у действия — значок его прототипа (даже поверх своего значка, как в SS14). Образец —
//! `StoreMenu.AddListingGui` клиента SS14 @ 2f4a2aad.
//!
//! Отличие: значок действия — по правилу `GetPrototypeIcon` (компонент `Icon` прототипа,
//! иначе первый слой спрайта), в SS14 — первый слой спрайта созданной сущности действия.

use astrocore_client::UiTexture;
use astrocore_prototypes::Prototypes;
use bevy_ecs::world::World as GameWorld;

use crate::store::data::Listing;

/// Картинка значка товара (`AddListingGui`).
pub fn listing_texture(world: &GameWorld, listing: &Listing) -> Option<UiTexture> {
    let mut texture = listing.icon.as_ref().map(|icon| icon.ui_texture());
    if let Some(entity) = &listing.product_entity {
        if texture.is_none() {
            texture = Some(UiTexture::prototype(entity));
        }
    } else if let Some(action) = &listing.product_action
        && world
            .get_resource::<Prototypes>()
            .and_then(|p| p.entity(action))
            .is_some_and(|p| p.component("Sprite").is_some())
    {
        texture = Some(UiTexture::prototype(action));
    }
    texture
}
