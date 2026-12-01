//! Значки товаров магазина: свой значок товара, иначе значок прототипа сущности товара;
//! у действия — его спрайт, если он есть. Картинка ставится после перерисовки окна, когда
//! текстура загружена. Образец — `StoreMenu.AddListingGui` клиента SS14 @ 2f4a2aad.
//!
//! Отличие: значок прототипа — компонент `Icon`, иначе первый слой спрайта (в SS14 —
//! весь спрайт).

use astrocore_client::{GameResources, Sprite as GameSprite, SpriteLayer, Textures};
use astrocore_data::DataNode;
use astrocore_prototypes::Prototypes;
use bevy::prelude::*;
use bevy_ecs::world::World as GameWorld;

use crate::hands_hud::sprite_image;
use crate::store::data::{Listing, ListingIcon};

/// Узел значка товара: система ниже ставит картинку.
#[derive(Component, Debug, Clone)]
pub struct StoreListingIcon(pub GameSprite);

fn rsi(sprite: &str, state: &str) -> GameSprite {
    GameSprite {
        sprite: Some(sprite.to_owned()),
        state: Some(state.to_owned()),
        ..GameSprite::default()
    }
}

fn component_node<'a>(prototypes: &'a Prototypes, id: &str, name: &str) -> Option<&'a DataNode> {
    Some(&prototypes.entity(id)?.component(name)?.node)
}

/// Значок прототипа сущности (`GetPrototypeIcon`): компонент `Icon`, иначе спрайт.
pub fn prototype_sprite(world: &GameWorld, id: &str) -> Option<GameSprite> {
    let prototypes = world.get_resource::<Prototypes>()?;
    if let Some(icon) = component_node(prototypes, id, "Icon") {
        let sprite = icon.get("sprite")?.as_str()?;
        let state = icon.get("state")?.as_str()?;
        return Some(rsi(sprite, state));
    }
    astrocore_data::from_node(component_node(prototypes, id, "Sprite")?).ok()
}

/// Спрайт значка товара (`AddListingGui`).
pub fn listing_sprite(world: &GameWorld, listing: &Listing) -> Option<GameSprite> {
    let mut sprite = listing.icon.as_ref().and_then(|icon| match icon {
        ListingIcon::Rsi { sprite, state } => Some(rsi(sprite, state)),
        ListingIcon::Texture(path) => Some(GameSprite {
            layers: vec![SpriteLayer {
                texture: Some(path.clone()),
                ..SpriteLayer::default()
            }],
            ..GameSprite::default()
        }),
        ListingIcon::Entity(id) => prototype_sprite(world, id),
    });
    if let Some(entity) = &listing.product_entity {
        if sprite.is_none() {
            sprite = prototype_sprite(world, entity);
        }
    } else if let Some(action) = &listing.product_action
        && let Some(prototypes) = world.get_resource::<Prototypes>()
        && let Some(node) = component_node(prototypes, action, "Sprite")
    {
        sprite = astrocore_data::from_node(node).ok();
    }
    sprite
}

/// Поставить картинки значков, когда текстуры загружены.
pub fn load_listing_icons(
    mut commands: Commands,
    icons: Query<(Entity, &StoreListingIcon), Without<ImageNode>>,
    resources: Option<Res<GameResources>>,
    mut textures: ResMut<Textures>,
    mut images: ResMut<Assets<Image>>,
    mut layouts: ResMut<Assets<TextureAtlasLayout>>,
) {
    let Some(resources) = resources else {
        return;
    };
    for (entity, icon) in &icons {
        match sprite_image(
            &icon.0,
            &resources,
            &mut textures,
            &mut images,
            &mut layouts,
        ) {
            Some(image) => {
                commands.entity(entity).insert(image);
            }
            None => {
                commands.entity(entity).remove::<StoreListingIcon>();
            }
        }
    }
}
