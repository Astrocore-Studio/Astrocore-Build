//! Вид растения на клиенте: слой растения показывает состояние `dead`, `harvest` или
//! `stage-N` из внешнего вида, который считает сервер, и рисуется поверх лотка. Образец —
//! клиентский `PlantVisualizerSystem` SS14 @ 2f4a2aad.

use astrocore_client::{Sprite, SpriteLayer, draw_depth_named};
use astrocore_ecs::EventWorldExt;
use astrocore_net::{AppearanceChange, AppearanceValue, AppearanceWorldExt};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use crate::botany::plant::{PLANT_STATE, Plant};

/// Ключ слоя растения (`PlantLayers.Plant`).
pub const PLANT_LAYER: &str = "enum.PlantLayers.Plant";

/// Состояние слоя растения по внешнему виду (`UpdateSprite`).
pub fn update(world: &mut World, plant: Entity) {
    let Some(AppearanceValue::Text(state)) = world.appearance(plant, PLANT_STATE).cloned() else {
        return;
    };
    let Some(mut sprite) = world.get::<Sprite>(plant).cloned() else {
        return;
    };
    // Растение всегда над лотком (`LayerMapReserve`, `SmallObjects`).
    if let Some(depth) = draw_depth_named("SmallObjects") {
        sprite.drawdepth = depth;
    }
    let index = match sprite.layer_index(PLANT_LAYER) {
        Some(index) => index,
        None => {
            sprite.layers.push(SpriteLayer {
                map: vec![PLANT_LAYER.to_owned()],
                ..SpriteLayer::default()
            });
            sprite.layers.len() - 1
        }
    };
    let layer = &mut sprite.layers[index];
    layer.visible = true;
    layer.state = Some(state);
    if world.get::<Sprite>(plant) != Some(&sprite) {
        world.entity_mut(plant).insert(sprite);
    }
}

pub fn install(world: &mut World) {
    world.subscribe::<Plant, AppearanceChange>(|world, plant, _| update(world, plant));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plant_layer_follows_the_server_state() {
        let mut world = crate::testing::world_with("");
        let plant = world.spawn_empty().id();
        let core: Plant =
            astrocore_data::from_node(&astrocore_data::parse_yaml("{}").unwrap()).unwrap();
        world.entity_mut(plant).insert((
            core,
            Sprite::default(),
            astrocore_net::Appearance::default(),
        ));
        install(&mut world);
        world.set_appearance(plant, PLANT_STATE, "stage-3");
        let sprite = world.get::<Sprite>(plant).unwrap();
        let index = sprite.layer_index(PLANT_LAYER).unwrap();
        assert_eq!(sprite.layers[index].state.as_deref(), Some("stage-3"));
        world.set_appearance(plant, PLANT_STATE, "dead");
        let sprite = world.get::<Sprite>(plant).unwrap();
        assert_eq!(sprite.layers.len(), 1);
        assert_eq!(sprite.layers[0].state.as_deref(), Some("dead"));
    }
}
