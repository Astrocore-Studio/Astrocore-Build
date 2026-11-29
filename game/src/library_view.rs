//! Вид на клиенте: слои со случайным видом получают выбранные сервером состояние и цвет
//! (`RandomSprite`), слой заполнения хранилища — состояние `база-уровень`
//! (`StorageFillVisualizer`). Образец — клиентские `RandomSpriteSystem`
//! (`UpdateSpriteComponentAppearance`) и `StorageFillVisualizerSystem` SS14 @ 2f4a2aad.

use astrocore_client::{Game, Sprite};
use astrocore_ecs::EventWorldExt;
use astrocore_net::{AppearanceChange, AppearanceValue, AppearanceWorldExt};
use bevy::prelude::*;
use bevy_ecs::entity::Entity as GameEntity;
use bevy_ecs::world::World as GameWorld;

use crate::library::{FILL_LEVEL, RandomSprite, StorageFillVisualizer};

/// Слой заполнения (`StorageFillLayers.Fill`).
pub const FILL_LAYER: &str = "enum.StorageFillLayers.Fill";

/// Выбранный вид на спрайт; неизвестный слой пропускается.
pub fn apply_random_sprite(sprite: &mut Sprite, random: &RandomSprite) {
    for (key, (state, color)) in &random.selected {
        let Some(index) = sprite.layer_index(key) else {
            continue;
        };
        let layer = &mut sprite.layers[index];
        layer.state = Some(state.clone());
        layer.color = color.unwrap_or(astrocore_math::Color::WHITE);
    }
}

fn update_random_sprites(mut game: ResMut<Game>) {
    let world = &mut game.0;
    let changed: Vec<(GameEntity, RandomSprite)> = world
        .query_filtered::<(GameEntity, &RandomSprite), bevy_ecs::query::Changed<RandomSprite>>()
        .iter(world)
        .map(|(e, r)| (e, r.clone()))
        .collect();
    for (entity, random) in changed {
        let Some(sprite) = world.get::<Sprite>(entity).cloned() else {
            continue;
        };
        let mut updated = sprite.clone();
        apply_random_sprite(&mut updated, &random);
        if updated != sprite
            && let Some(mut current) = world.get_mut::<Sprite>(entity)
        {
            *current = updated;
        }
    }
}

/// Слой заполнения по уровню (`OnAppearanceChange`).
pub fn update_fill(world: &mut GameWorld, entity: GameEntity) {
    let Some(AppearanceValue::Int(level)) = world.appearance(entity, FILL_LEVEL).cloned() else {
        return;
    };
    let Some(base) = world
        .get::<StorageFillVisualizer>(entity)
        .map(|v| v.fill_base_name.clone())
    else {
        return;
    };
    let Some(mut sprite) = world.get::<Sprite>(entity).cloned() else {
        return;
    };
    let Some(index) = sprite.layer_index(FILL_LAYER) else {
        return;
    };
    sprite.layers[index].state = Some(format!("{base}-{level}"));
    if world.get::<Sprite>(entity) != Some(&sprite) {
        world.entity_mut(entity).insert(sprite);
    }
}

/// Подписка вида заполнения (клиентский `World`).
pub fn install(world: &mut GameWorld) {
    world.subscribe::<StorageFillVisualizer, AppearanceChange>(|world, entity, _| {
        update_fill(world, entity);
    });
}

/// Случайный вид слоёв.
pub struct LibraryViewPlugin;

impl Plugin for LibraryViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, update_random_sprites);
    }
}

#[cfg(test)]
mod tests {
    use astrocore_client::SpriteLayer;

    use super::*;

    #[test]
    fn selected_layers_and_fill_level_reach_the_sprite() {
        let mut sprite = Sprite {
            layers: vec![SpriteLayer {
                map: vec!["cover".into()],
                ..SpriteLayer::default()
            }],
            ..Sprite::default()
        };
        let mut random = RandomSprite::default();
        let red = astrocore_math::Color::from_hex("#FF0000");
        random
            .selected
            .insert("cover".into(), ("cover_old".into(), red));
        random.selected.insert("missing".into(), ("x".into(), None));
        apply_random_sprite(&mut sprite, &random);
        assert_eq!(sprite.layers[0].state.as_deref(), Some("cover_old"));
        assert_eq!(Some(sprite.layers[0].color), red);

        let mut world = crate::testing::world_with("");
        install(&mut world);
        let shelf = world
            .spawn((
                StorageFillVisualizer {
                    max_fill_levels: 4,
                    fill_base_name: "book".into(),
                },
                Sprite {
                    layers: vec![SpriteLayer {
                        map: vec![FILL_LAYER.into()],
                        ..SpriteLayer::default()
                    }],
                    ..Sprite::default()
                },
                astrocore_net::Appearance::default(),
            ))
            .id();
        world.set_appearance(shelf, FILL_LEVEL, 3);
        let sprite = world.get::<Sprite>(shelf).unwrap();
        assert_eq!(sprite.layers[0].state.as_deref(), Some("book-3"));
    }
}
