//! Вид табло уровня тревоги на клиенте: слой `enum.AlertLevelDisplay.Layer` (нет — добавляется
//! сверху) виден при питании и показывает состояние по уровню, без уровня — первое из
//! списка. Образец — `AlertLevelDisplaySystem` клиента SS14 @ 2f4a2aad.

use astrocore_client::{Sprite, SpriteLayer};
use astrocore_ecs::EventWorldExt;
use astrocore_net::{AppearanceChange, AppearanceValue, AppearanceWorldExt};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use crate::alert_level::{
    AlertLevelDisplay, DISPLAY_CURRENT_LEVEL, DISPLAY_LAYER, DISPLAY_POWERED,
};

fn update(world: &mut World, entity: Entity) {
    let Some(display) = world.get::<AlertLevelDisplay>(entity).cloned() else {
        return;
    };
    let Some(mut sprite) = world.get::<Sprite>(entity).cloned() else {
        return;
    };
    let before = sprite.clone();
    // `LayerMapReserve`: нет слоя с ключом — пустой слой сверху.
    let index = sprite.layer_index(DISPLAY_LAYER).unwrap_or_else(|| {
        sprite.layers.push(SpriteLayer {
            map: vec![DISPLAY_LAYER.to_owned()],
            ..SpriteLayer::default()
        });
        sprite.layers.len() - 1
    });
    if let Some(AppearanceValue::Bool(powered)) = world.appearance(entity, DISPLAY_POWERED) {
        sprite.layers[index].visible = *powered;
    }
    let level = match world.appearance(entity, DISPLAY_CURRENT_LEVEL) {
        Some(AppearanceValue::Text(level)) => Some(level.clone()),
        _ => None,
    };
    if let Some(state) = display.state_for(level.as_deref()) {
        sprite.layers[index].state = Some(state.to_owned());
    }
    if sprite != before
        && let Some(mut current) = world.get_mut::<Sprite>(entity)
    {
        *current = sprite;
    }
}

pub(crate) fn install(world: &mut World) {
    world
        .subscribe::<AlertLevelDisplay, AppearanceChange>(|world, entity, _| update(world, entity));
}

#[cfg(test)]
mod tests {
    use astrocore_ecs::LifecycleWorldExt;

    use super::*;

    const SPRITE: &str = r#"
sprite: Structures/Wallmounts/fire-alarm.rsi
layers:
- state: base
  map: ["fireAlarmBase"]
- state: fire_0
  map: ["fireAlarmState"]
"#;

    fn display() -> AlertLevelDisplay {
        astrocore_data::from_node(
            &astrocore_data::parse_yaml(
                "alertVisuals:\n  Green: fire_0\n  Blue: fire_1\n  Red: fire_2\n",
            )
            .unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn display_layer_is_reserved_and_follows_level_and_power() {
        let mut world = crate::testing::world_with("");
        install(&mut world);
        let sprite: Sprite =
            astrocore_data::from_node(&astrocore_data::parse_yaml(SPRITE).unwrap()).unwrap();
        let entity = world.spawn_uninitialized();
        world
            .entity_mut(entity)
            .insert((sprite, display(), astrocore_net::Appearance::default()));
        world.set_appearance(entity, DISPLAY_POWERED, true);
        let layer = |world: &World| {
            let sprite = world.get::<Sprite>(entity).unwrap();
            let index = sprite.layer_index(DISPLAY_LAYER).unwrap();
            (index, sprite.layers[index].clone())
        };
        // Слоя не было — добавлен сверху; без уровня — первое состояние по порядку записи.
        let (index, current) = layer(&world);
        assert_eq!(index, 2);
        assert_eq!(current.state.as_deref(), Some("fire_0"));
        assert!(current.visible);
        world.set_appearance(entity, DISPLAY_CURRENT_LEVEL, "Red");
        assert_eq!(layer(&world).1.state.as_deref(), Some("fire_2"));
        // Неизвестный уровень — снова первое.
        world.set_appearance(entity, DISPLAY_CURRENT_LEVEL, "Gamma");
        assert_eq!(layer(&world).1.state.as_deref(), Some("fire_0"));
        world.set_appearance(entity, DISPLAY_POWERED, false);
        assert!(!layer(&world).1.visible);
        assert_eq!(world.get::<Sprite>(entity).unwrap().layers.len(), 3);
    }
}
