//! Вид заполнения ёмкости на клиенте: слой заполнения получает состояние `<основа><уровень>`
//! по доле заполнения и цвет раствора; пустая ёмкость прячет слой или показывает «пустое»
//! состояние. Образец — `SolutionContainerVisualsSystem` клиента SS14 @ 2f4a2aad.
//!
//! Меняющийся стакан (`metamorphic`): основа берёт спрайт главного реагента
//! (`metamorphicSprite`), заполнение — его уровни и основу состояний, без своего вида —
//! вид стакана по умолчанию. Как в SS14: опустевший стакан сохраняет вид последнего напитка
//! (главный реагент в данных вида не сбрасывается). Нет пока: заполнения в руках и на одежде.

use astrocore_client::Sprite;
use astrocore_ecs::EventWorldExt;
use astrocore_math::Color;
use astrocore_net::{AppearanceChange, AppearanceValue, AppearanceWorldExt};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use crate::solution::ReagentInfo;
use crate::solution_container::{
    SolutionContainerVisuals, VISUALS_BASE_OVERRIDE, VISUALS_COLOR, VISUALS_FILL_FRACTION,
    VISUALS_SOLUTION_NAME,
};

/// Набор и состояние из узла `SpriteSpecifier` (`sprite`, `state`).
fn sprite_spec(node: &astrocore_data::DataNode) -> Option<(String, String)> {
    let text = |key: &str| {
        node.get(key)
            .and_then(|n| astrocore_data::from_node::<String>(n).ok())
    };
    Some((text("sprite")?, text("state")?))
}

/// Основа и наложение по главному реагенту (`MetamorphicChanged`).
fn metamorphic_changed(
    world: &mut World,
    entity: Entity,
    visuals: &SolutionContainerVisuals,
    sprite: &mut Sprite,
    fill_layer: usize,
) -> Option<ReagentInfo> {
    let Some(AppearanceValue::Text(base_override)) =
        world.appearance(entity, VISUALS_BASE_OVERRIDE).cloned()
    else {
        return None;
    };
    let reagent = crate::solution::reagents(world)
        .get(&base_override)?
        .clone();
    if let Some(overlay) = sprite.layer_index(&visuals.overlay_layer) {
        sprite.layers[overlay].visible = reagent.metamorphic_sprite.is_none();
    }
    let base = sprite.layer_index(&visuals.base_layer)?;
    match &reagent.metamorphic_sprite {
        Some((rsi, state)) => {
            sprite.layers[base].sprite = Some(rsi.clone());
            sprite.layers[base].state = Some(state.clone());
        }
        None => {
            sprite.layers[fill_layer].visible = true;
            if let Some((rsi, state)) = visuals
                .metamorphic_default_sprite
                .as_ref()
                .and_then(sprite_spec)
            {
                sprite.layers[base].sprite = Some(rsi);
                sprite.layers[base].state = Some(state);
            }
        }
    }
    Some(reagent)
}

/// Ближайший уровень от 0 до `levels − 1` с округлением вверх (`ContentHelpers.RoundToLevels`).
pub fn round_to_levels(actual: f64, max: f64, levels: i32) -> i32 {
    if actual >= max {
        return levels - 1;
    }
    if actual <= 0.0 {
        return 0;
    }
    (actual / max * f64::from(levels - 2)).ceil() as i32
}

fn apply(world: &mut World, entity: Entity) {
    let Some(visuals) = world.get::<SolutionContainerVisuals>(entity).cloned() else {
        return;
    };
    // Обновился не тот раствор, который показывается.
    if let (Some(shown), Some(AppearanceValue::Text(name))) = (
        visuals.solution_name.as_ref(),
        world.appearance(entity, VISUALS_SOLUTION_NAME),
    ) && !shown.is_empty()
        && name != shown
    {
        return;
    }
    let Some(AppearanceValue::Float(fraction)) =
        world.appearance(entity, VISUALS_FILL_FRACTION).cloned()
    else {
        return;
    };
    let color = match world.appearance(entity, VISUALS_COLOR) {
        Some(AppearanceValue::Text(hex)) => Color::parse(hex),
        _ => None,
    };
    let Some(sprite) = world.get::<Sprite>(entity).cloned() else {
        return;
    };
    let Some(layer) = sprite.layer_index(&visuals.layer) else {
        return;
    };
    let mut updated = sprite.clone();
    let mut max_fill_levels = visuals.max_fill_levels;
    let mut fill_base_name = visuals.fill_base_name.clone();
    let mut change_color = visuals.change_color;
    let mut fill_sprite = visuals
        .metamorphic_default_sprite
        .as_ref()
        .and_then(sprite_spec)
        .map(|(rsi, _)| rsi);
    if !visuals.metamorphic {
        updated.layers[layer].visible = true;
    } else {
        let reagent = metamorphic_changed(world, entity, &visuals, &mut updated, layer);
        match &reagent {
            Some(r) if r.metamorphic_max_fill_levels > 0 => {
                updated.layers[layer].visible = true;
                max_fill_levels = r.metamorphic_max_fill_levels;
                fill_base_name = r.metamorphic_fill_base_name.clone();
                change_color = r.metamorphic_change_color;
                if let Some((rsi, _)) = &r.metamorphic_sprite {
                    fill_sprite = Some(rsi.clone());
                }
            }
            Some(r) if r.metamorphic_sprite.is_some() => updated.layers[layer].visible = false,
            // Своего вида нет: показан вид по умолчанию.
            _ => updated.layers[layer].visible = true,
        }
    }
    let fill = &mut updated.layers[layer];
    let level = round_to_levels(f64::from(fraction.min(1.0)), 1.0, max_fill_levels + 1);
    if level > 0 {
        let Some(base) = &fill_base_name else {
            return;
        };
        if let Some(rsi) = &fill_sprite {
            fill.sprite = Some(rsi.clone());
        }
        fill.state = Some(format!("{base}{level}"));
        fill.color = match (change_color, color) {
            (true, Some(color)) => color,
            _ => Color::WHITE,
        };
    } else {
        match &visuals.empty_sprite_name {
            None => fill.visible = false,
            Some(empty) => {
                fill.state = Some(empty.clone());
                fill.color = if change_color {
                    Color::parse(&visuals.empty_sprite_color).unwrap_or(Color::WHITE)
                } else {
                    Color::WHITE
                };
            }
        }
    }
    if updated != sprite
        && let Some(mut sprite) = world.get_mut::<Sprite>(entity)
    {
        *sprite = updated;
    }
}

pub(crate) fn install(world: &mut World) {
    world.subscribe::<SolutionContainerVisuals, AppearanceChange>(|world, entity, _| {
        apply(world, entity);
    });
}

#[cfg(test)]
mod tests {
    use astrocore_ecs::LifecycleWorldExt;

    use super::*;

    #[test]
    fn fill_levels_round_up() {
        // Мензурка: 6 уровней, слои 1–6.
        assert_eq!(round_to_levels(0.0, 1.0, 7), 0);
        assert_eq!(round_to_levels(0.01, 1.0, 7), 1);
        assert_eq!(round_to_levels(0.5, 1.0, 7), 3);
        assert_eq!(round_to_levels(0.99, 1.0, 7), 5);
        assert_eq!(round_to_levels(1.0, 1.0, 7), 6);
    }

    #[test]
    fn metamorphic_glass_takes_the_drink_sprite_and_its_fill_levels() {
        let mut world = crate::testing::world_with(
            r#"
- type: reagent
  id: Beer
  metamorphicSprite:
    sprite: Objects/Consumable/Drinks/beerglass.rsi
    state: icon_empty
  metamorphicMaxFillLevels: 4
  metamorphicFillBaseName: fill-
- type: reagent
  id: Water
"#,
        );
        install(&mut world);
        let parse = |text: &str| astrocore_data::parse_yaml(text).unwrap();
        let sprite: Sprite = astrocore_data::from_node(&parse(
            "sprite: Objects/Consumable/Drinks/glass_clear.rsi\nlayers:\n- state: icon\n  map: [ enum.SolutionContainerLayers.Base ]\n- state: fill1\n  map: [ enum.SolutionContainerLayers.Fill ]\n  visible: false\n- state: overlay\n  map: [ enum.SolutionContainerLayers.Overlay ]\n",
        ))
        .unwrap();
        let visuals: SolutionContainerVisuals = astrocore_data::from_node(&parse(
            "maxFillLevels: 9\nmetamorphic: true\nfillBaseName: fill\nmetamorphicDefaultSprite:\n  sprite: Objects/Consumable/Drinks/glass_clear.rsi\n  state: icon\n",
        ))
        .unwrap();
        let glass = world.spawn_uninitialized();
        world
            .entity_mut(glass)
            .insert((sprite, visuals, astrocore_net::Appearance::default()));
        world.set_appearance(glass, VISUALS_BASE_OVERRIDE, "Beer");
        world.set_appearance(glass, VISUALS_COLOR, "#FFAA00FF");
        world.set_appearance(glass, VISUALS_FILL_FRACTION, 0.5f32);
        let sprite = world.get::<Sprite>(glass).unwrap().clone();
        assert_eq!(
            sprite.layers[0].sprite.as_deref(),
            Some("Objects/Consumable/Drinks/beerglass.rsi")
        );
        assert_eq!(sprite.layers[0].state.as_deref(), Some("icon_empty"));
        assert!(sprite.layers[1].visible);
        assert_eq!(sprite.layers[1].state.as_deref(), Some("fill-2"));
        assert!(
            !sprite.layers[2].visible,
            "наложение у своего вида прячется"
        );

        // Напиток без своего вида — стакан по умолчанию, уровни стакана.
        world.set_appearance(glass, VISUALS_BASE_OVERRIDE, "Water");
        let sprite = world.get::<Sprite>(glass).unwrap().clone();
        assert_eq!(
            sprite.layers[0].sprite.as_deref(),
            Some("Objects/Consumable/Drinks/glass_clear.rsi")
        );
        assert_eq!(sprite.layers[1].state.as_deref(), Some("fill4"));
        assert!(sprite.layers[2].visible);
    }
}
