//! Невидимость на клиенте: спрайт невидимого тускнеет и синеет по видимости; без
//! невидимости — обычный цвет. Образец — `StealthSystem` клиента SS14 @ 2f4a2aad.
//!
//! Отличие: в SS14 невидимый рисуется шейдером искажения экрана с мерцанием
//! (`stealth.swsl`), а цвет спрайта — `(v, v, 1, 1)`; у нас шейдеров спрайта ещё нет,
//! поэтому видимость задаёт и прозрачность: `(v, v, 1, v)`.
//! Нет пока: шейдера искажения и мерцания, снятия обводки наведения (`HadOutline`).

use astrocore_client::{Game, Sprite};
use astrocore_math::Color;
use bevy::prelude::*;
use bevy_ecs::entity::Entity as GameEntity;

use crate::stealth::{Stealth, get_visibility};

/// Спрайт перекрашен невидимостью. Компонент мира клиента.
#[derive(bevy_ecs::component::Component, Debug, Clone, Copy)]
struct StealthTinted;

/// Цвет спрайта по видимости (`OnShaderRender`).
pub fn stealth_color(visibility: f32) -> Color {
    let v = visibility.clamp(-1.0, 1.0).max(0.0);
    Color::rgba(v, v, 1.0, v)
}

fn tint(mut game: ResMut<Game>) {
    let world = &mut game.0;
    let hidden: Vec<(GameEntity, bool)> = world
        .query::<(GameEntity, &Stealth, &Sprite)>()
        .iter(world)
        .map(|(e, s, _)| (e, s.enabled))
        .collect();
    for (entity, enabled) in hidden {
        let color = if enabled {
            stealth_color(get_visibility(world, entity))
        } else {
            Color::WHITE
        };
        world.entity_mut(entity).insert(StealthTinted);
        if let Some(mut sprite) = world.get_mut::<Sprite>(entity)
            && sprite.color != color
        {
            sprite.color = color;
        }
    }
    let revealed: Vec<GameEntity> = world
        .query_filtered::<GameEntity, (
            bevy_ecs::query::With<StealthTinted>,
            bevy_ecs::query::Without<Stealth>,
        )>()
        .iter(world)
        .collect();
    for entity in revealed {
        world.entity_mut(entity).remove::<StealthTinted>();
        if let Some(mut sprite) = world.get_mut::<Sprite>(entity) {
            sprite.color = Color::WHITE;
        }
    }
}

/// Вид невидимых.
pub struct StealthViewPlugin;

impl Plugin for StealthViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, tint);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_fades_with_visibility() {
        assert_eq!(stealth_color(1.5), Color::WHITE);
        assert_eq!(stealth_color(-0.5), Color::rgba(0.0, 0.0, 1.0, 0.0));
        assert_eq!(stealth_color(0.5), Color::rgba(0.5, 0.5, 1.0, 0.5));
    }
}
