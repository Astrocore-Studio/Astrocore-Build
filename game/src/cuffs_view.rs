//! Наручники на спрайте: слой `enum.HumanoidVisualLayers.Handcuffs` виден, пока скованы
//! руки, с набором, состоянием (`body-overlay-2`, `-4` …) и цветом последних наручников.
//! Образец — `CuffableSystem` клиента (`OnCuffableHandleState`, `OnCuffableShutdown`) SS14 @
//! 2f4a2aad.

use astrocore_client::{Game, Sprite};
use bevy::prelude::*;
use bevy_ecs::entity::Entity as GameEntity;

use crate::cuffs::Cuffable;

const LAYER: &str = "enum.HumanoidVisualLayers.Handcuffs";

/// Слой наручников по состоянию.
pub fn apply(sprite: &mut Sprite, cuffable: Option<&Cuffable>) {
    let Some(index) = sprite.layer_index(LAYER) else {
        return;
    };
    let layer = &mut sprite.layers[index];
    let Some(cuffable) = cuffable.filter(|c| c.cuffed_hand_count > 0) else {
        layer.visible = false;
        return;
    };
    layer.visible = true;
    if let Some(color) = cuffable.color {
        layer.color = color;
    }
    if let Some(rsi) = &cuffable.current_rsi {
        layer.sprite = Some(rsi.clone());
    }
    if let Some(state) = &cuffable.icon_state {
        layer.state = Some(state.clone());
    }
}

fn update(mut game: ResMut<Game>) {
    let world = &mut game.0;
    let changed: Vec<(GameEntity, Cuffable)> = world
        .query_filtered::<(GameEntity, &Cuffable), bevy_ecs::query::Changed<Cuffable>>()
        .iter(world)
        .map(|(e, c)| (e, c.clone()))
        .collect();
    for (entity, cuffable) in changed {
        let Some(sprite) = world.get::<Sprite>(entity).cloned() else {
            continue;
        };
        let mut updated = sprite.clone();
        apply(&mut updated, Some(&cuffable));
        if updated != sprite
            && let Some(mut current) = world.get_mut::<Sprite>(entity)
        {
            *current = updated;
        }
    }
}

/// Вид наручников.
pub struct CuffsViewPlugin;

impl Plugin for CuffsViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, update);
    }
}

#[cfg(test)]
mod tests {
    use astrocore_client::SpriteLayer;

    use super::*;

    #[test]
    fn layer_follows_cuffed_hands() {
        let mut sprite = Sprite {
            layers: vec![SpriteLayer {
                map: vec![LAYER.to_owned()],
                visible: false,
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut cuffable = Cuffable {
            current_rsi: Some("Objects/Misc/handcuffs.rsi".into()),
            can_still_interact: false,
            cuffed_alert: "Handcuffed".into(),
            cuffed_hand_count: 2,
            icon_state: Some("body-overlay-2".into()),
            color: None,
        };
        apply(&mut sprite, Some(&cuffable));
        assert!(sprite.layers[0].visible);
        assert_eq!(sprite.layers[0].state.as_deref(), Some("body-overlay-2"));
        cuffable.cuffed_hand_count = 0;
        apply(&mut sprite, Some(&cuffable));
        assert!(!sprite.layers[0].visible);
    }
}
