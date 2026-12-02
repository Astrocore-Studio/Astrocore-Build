//! Значки статуса на клиенте (`StatusIconOverlay.Draw`): каждый кадр у сущностей с
//! `StatusIcon` на карте глаза собираются значки, отбираются видимые, раскладываются по
//! рамке и ставятся движку компонентом `WorldIcons` (ADR-0026). Рамка — `bounds`
//! компонента, иначе границы спрайта. Образец — `StatusIconOverlay` клиента SS14
//! @ 2f4a2aad.
//!
//! Отличие: сущности вне видимой области не отсекаются (их значки движок не рисует, пока
//! не видно изображения).

use astrocore_client::{
    Eye, Game, GameResources, LayerSource, Sprite as GameSprite, Textures, UiTexture, WorldIcon,
    WorldIcons, prototype_icon, source_size, sprite_local_bounds,
};
use astrocore_map::Transform as GameTransform;
use astrocore_prototypes::Prototypes;
use bevy::prelude::*;
use bevy_ecs::entity::Entity as GameEntity;
use bevy_ecs::world::World as GameWorld;

use crate::sprite_specifier::SpriteSpecifier;
use crate::status_icon::{
    LaidIcon, StatusIcon, get_status_icons, icons_enabled, is_visible, layout, local_player,
};

/// Картинка значка для движка.
fn layer_source(world: &GameWorld, icon: &SpriteSpecifier) -> Option<LayerSource> {
    Some(match icon.ui_texture() {
        UiTexture::Rsi { rsi, state, .. } => LayerSource::Rsi { rsi, state },
        UiTexture::Path(path) => LayerSource::Texture(path),
        UiTexture::Prototype(id) => prototype_icon(world.get_resource::<Prototypes>()?, &id)?.0,
    })
}

/// Значки сущностей пересчитываются каждый кадр.
fn update_status_icons(
    mut game: ResMut<Game>,
    eye: Res<Eye>,
    resources: Option<Res<GameResources>>,
    mut textures: ResMut<Textures>,
    mut images: ResMut<Assets<Image>>,
    mut layouts: ResMut<Assets<TextureAtlasLayout>>,
) {
    let Some(resources) = resources else {
        return;
    };
    let world = &mut game.0;
    let entities: Vec<GameEntity> = world
        .query_filtered::<GameEntity, (
            bevy_ecs::query::With<StatusIcon>,
            bevy_ecs::query::With<GameSprite>,
        )>()
        .iter(world)
        .collect();
    let enabled = icons_enabled(world);
    let viewer = local_player(world);
    for entity in entities {
        let on_map = eye.map.is_some()
            && world
                .get::<GameTransform>(entity)
                .is_some_and(|t| t.map() == eye.map);
        let shown = enabled && on_map && world.get::<GameSprite>(entity).is_some_and(|s| s.visible);
        let mut wanted = Vec::new();
        if shown {
            let icons = get_status_icons(world, entity);
            let mut laid: Vec<(LaidIcon, LayerSource)> = Vec::new();
            for data in icons
                .iter()
                .filter(|d| is_visible(world, entity, d, viewer))
            {
                let Some(source) = layer_source(world, &data.icon) else {
                    continue;
                };
                let Some(size) = source_size(
                    &resources,
                    &mut textures,
                    &mut images,
                    &mut layouts,
                    &source,
                ) else {
                    continue;
                };
                let pixels = (size * 32.0).round();
                laid.push((
                    LaidIcon {
                        data,
                        size: (pixels.x as u32, pixels.y as u32),
                    },
                    source,
                ));
            }
            let sprite = world.get::<GameSprite>(entity).cloned().unwrap_or_default();
            let local = sprite_local_bounds(&sprite, |source| {
                source_size(&resources, &mut textures, &mut images, &mut layouts, source)
            })
            .unwrap_or_default();
            let bounds = world
                .get::<StatusIcon>(entity)
                .and_then(|s| s.bounds)
                .unwrap_or(local);
            let (icons, sources): (Vec<LaidIcon>, Vec<LayerSource>) = laid.into_iter().unzip();
            let positions = layout(&icons, bounds, local.size().y, sprite.offset);
            for ((icon, source), position) in icons.iter().zip(sources).zip(positions) {
                if let Some(position) = position {
                    wanted.push(WorldIcon {
                        source,
                        position: Vec2::new(position.x, position.y),
                        unshaded: !icon.data.is_shaded,
                    });
                }
            }
        }
        let current = world.get::<WorldIcons>(entity);
        if wanted.is_empty() {
            if current.is_some() {
                world.entity_mut(entity).remove::<WorldIcons>();
            }
        } else if current.is_none_or(|c| c.0 != wanted) {
            world.entity_mut(entity).insert(WorldIcons(wanted));
        }
    }
}

pub struct StatusIconViewPlugin;

impl Plugin for StatusIconViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, update_status_icons);
    }
}
