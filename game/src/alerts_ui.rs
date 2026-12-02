//! Панель значков тревог на клиенте: столбец справа под чатом, порядок по `alertOrder`,
//! значок уровня (вдвое крупнее), подсказка с названием и описанием, затемнение отсчёта,
//! нажатие уходит серверу. Значок — вид сущности `alertViewEntity` (по умолчанию
//! `AlertSpriteView`) вдвое крупнее, слой `Base` — картинка уровня; у значков с
//! `GenericCounterAlert` слои-цифры показывают число, которое дал игрок событием
//! [`GetGenericAlertCounterAmount`]. Образец — `AlertsUIController`, `AlertsUI`,
//! `AlertControl`, `ClientAlertsSystem`, `GenericCounterAlertSystem` клиента SS14
//! @ 2f4a2aad.
//!
//! Нет записи вида — значок картинкой уровня, как раньше.

use std::time::Duration;

use astrocore_client::{Game, GameResources, Sprite, Textures, Tooltip, UiAction, UiSpriteView};
use astrocore_ecs::GameTime;
use astrocore_net::{ClientNet, NetEventWorldExt};
use astrocore_prototypes::Prototypes;
use bevy::prelude::*;
use bevy::ui::DeprecatedInteraction as Interaction;

use crate::alerts::{
    AlertIcon, AlertOrder, AlertPrototype, AlertState, Alerts, ClickAlert, GenericCounterAlert,
    GetGenericAlertCounterAmount,
};
use crate::examine::loc;

/// Сторона значка: 32 пикселя RSI вдвое крупнее.
const ICON: f32 = 64.0;
const COOLDOWN: Color = Color::srgba(0.0, 0.0, 0.0, 0.55);

#[derive(Component)]
struct AlertsPanel;

/// Ключ слоя картинки значка (`AlertVisualLayers.Base`).
const BASE_LAYER: &str = "enum.AlertVisualLayers.Base";

/// Узел вида значка: сущность вида и тревога.
#[derive(Component)]
struct AlertViewNode {
    view: bevy_ecs::entity::Entity,
    alert: String,
}

/// Поставить картинку значка на слой `Base` (`LayerSetSprite`).
pub fn set_base_icon(sprite: &mut Sprite, icon: &AlertIcon) {
    let Some(index) = sprite.layer_index(BASE_LAYER) else {
        return;
    };
    let layer = &mut sprite.layers[index];
    match icon {
        AlertIcon::Rsi { sprite: rsi, state } => {
            layer.texture = None;
            layer.sprite = Some(rsi.clone());
            layer.state = Some(state.clone());
        }
        AlertIcon::Texture(path) => {
            layer.texture = Some(path.clone());
        }
    }
}

/// Цифры числа на слоях счётчика (`GenericCounterAlertSystem.OnUpdateAlertSprite`).
pub fn set_counter(sprite: &mut Sprite, counter: &GenericCounterAlert, amount: i32) {
    // Сколько цифр можно показать: последний существующий слой цифры.
    let max_digits = counter
        .digit_keys
        .iter()
        .rposition(|key| sprite.layer_index(key).is_some())
        .map_or(0, |i| i + 1);
    let limit = 10i64.pow(max_digits as u32) - 1;
    let amount = i64::from(amount).clamp(0, limit.max(0));
    let digit_count = if counter.hide_leading_zeroes {
        amount.to_string().len()
    } else {
        max_digits
    };
    // Как в SS14: деление целых до умножения на долю тайла.
    let base_offset = ((counter.alert_size.0 - digit_count as i32 * counter.glyph_width) / 2)
        as f32
        * (1.0 / 32.0);
    for (i, key) in counter.digit_keys.iter().enumerate() {
        let Some(index) = sprite.layer_index(key) else {
            continue;
        };
        let layer = &mut sprite.layers[index];
        if counter.hide_leading_zeroes {
            layer.visible = i < digit_count;
        }
        let digit = amount / 10i64.pow(i as u32) % 10;
        layer.state = Some(digit.to_string());
        if counter.center_glyph {
            let offset = base_offset
                + (digit_count as f32 - 1.0 - i as f32) * counter.glyph_width as f32 / 32.0;
            layer.offset = astrocore_math::Vec2::new(offset, 0.0);
        }
    }
}

/// Затемнение отсчёта значка: начало и конец по часам игры.
#[derive(Component)]
struct CooldownShade(Duration, Duration);

/// Значки по порядку панели (`SyncAlerts`).
pub fn sorted_alerts(
    prototypes: &Prototypes,
    order: &AlertOrder,
    alerts: &std::collections::BTreeMap<String, AlertState>,
) -> Vec<(AlertPrototype, AlertState)> {
    let mut list: Vec<(AlertPrototype, AlertState)> = alerts
        .values()
        .filter_map(|state| {
            crate::alerts::alert_prototype(prototypes, &state.alert_type)
                .map(|alert| (alert, state.clone()))
        })
        .collect();
    list.sort_by(|a, b| order.compare(&a.0, &b.0));
    list
}

fn icon_image(
    icon: &AlertIcon,
    resources: &GameResources,
    textures: &mut Textures,
    images: &mut Assets<Image>,
    layouts: &mut Assets<TextureAtlasLayout>,
) -> Option<ImageNode> {
    match icon {
        AlertIcon::Rsi { sprite, state } => {
            let texture = textures.state(
                &resources.0,
                images,
                layouts,
                sprite.trim_start_matches('/'),
                state,
            )?;
            let index = texture.state.sheet_index(0, 0);
            Some(ImageNode::from_atlas_image(
                texture.image.clone(),
                TextureAtlas {
                    layout: texture.layout.clone(),
                    index,
                },
            ))
        }
        AlertIcon::Texture(path) => {
            let (image, _) = textures.single(&resources.0, images, path.trim_start_matches('/'))?;
            Some(ImageNode::new(image))
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn sync_panel(
    mut commands: Commands,
    mut game: ResMut<Game>,
    resources: Option<Res<GameResources>>,
    mut textures: ResMut<Textures>,
    mut images: ResMut<Assets<Image>>,
    mut layouts: ResMut<Assets<TextureAtlasLayout>>,
    mut shown: Local<Option<std::collections::BTreeMap<String, AlertState>>>,
    mut order: Local<Option<AlertOrder>>,
    mut views: Local<Vec<bevy_ecs::entity::Entity>>,
    panels: Query<Entity, With<AlertsPanel>>,
) {
    let world = &mut game.0;
    let alerts = world
        .resource::<ClientNet>()
        .attached
        .and_then(|entity| world.get::<Alerts>(entity))
        .map(|a| a.alerts.clone())
        .unwrap_or_default();
    if shown.as_ref() == Some(&alerts) {
        return;
    }
    let (Some(resources), Some(prototypes)) = (resources, world.get_resource::<Prototypes>())
    else {
        return;
    };
    let order = order.get_or_insert_with(|| AlertOrder::from_prototypes(prototypes));
    let list = sorted_alerts(prototypes, order, &alerts);
    *shown = Some(alerts.clone());
    for panel in &panels {
        commands.entity(panel).despawn();
    }
    // Сущности видов прежних значков удаляются (`ExitedTree`).
    for view in views.drain(..) {
        if world.get_entity(view).is_ok() {
            astrocore_ecs::LifecycleWorldExt::delete_entity(world, view);
        }
    }
    let panel = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                right: Val::Px(8.0),
                top: Val::Px(300.0),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(2.0),
                ..default()
            },
            AlertsPanel,
        ))
        .id();
    for (alert, state) in list {
        let Some(icon) = alert.icon(state.severity).cloned() else {
            continue;
        };
        // Вид значка (`SetupIcon`): сущность из записи и картинка уровня на слое `Base`.
        let view = astrocore_prototypes::PrototypeWorldExt::spawn_prototype(
            world,
            &alert.alert_view_entity,
        )
        .ok()
        .filter(|view| world.get::<Sprite>(*view).is_some());
        if let Some(view) = view {
            views.push(view);
            if let Some(mut sprite) = world.get_mut::<Sprite>(view) {
                set_base_icon(&mut sprite, &icon);
            }
        }
        let image = match view {
            Some(_) => None,
            None => {
                let Some(image) =
                    icon_image(&icon, &resources, &mut textures, &mut images, &mut layouts)
                else {
                    continue;
                };
                Some(image)
            }
        };
        let tooltip = format!(
            "{}\n{}",
            crate::examine::strip_markup(&loc(world, &alert.name, &[])),
            crate::examine::strip_markup(&loc(world, &alert.description, &[]))
        );
        let alert_type = alert.id.clone();
        let button = commands
            .spawn((
                ChildOf(panel),
                Node {
                    width: Val::Px(ICON),
                    height: Val::Px(ICON),
                    ..default()
                },
                Interaction::default(),
                Tooltip(tooltip),
                UiAction::new(move |world| {
                    world.send_net_event_to_server(&ClickAlert {
                        alert_type: alert_type.clone(),
                    });
                }),
            ))
            .id();
        let icon_node = commands
            .spawn((
                ChildOf(button),
                Node {
                    width: Val::Px(ICON),
                    height: Val::Px(ICON),
                    ..default()
                },
            ))
            .id();
        match (view, image) {
            (Some(view), _) => {
                commands.entity(icon_node).insert((
                    UiSpriteView {
                        entity: view,
                        direction: 0,
                        pixels_per_tile: Some(ICON),
                    },
                    AlertViewNode {
                        view,
                        alert: alert.id.clone(),
                    },
                ));
            }
            (None, Some(image)) => {
                commands.entity(icon_node).insert(image);
            }
            (None, None) => {}
        }
        if let Some((start, end)) = state.cooldown.filter(|_| state.show_cooldown) {
            commands.spawn((
                ChildOf(button),
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(0.0),
                    bottom: Val::Px(0.0),
                    width: Val::Px(ICON),
                    height: Val::Px(0.0),
                    ..default()
                },
                BackgroundColor(COOLDOWN),
                CooldownShade(start, end),
            ));
        }
    }
}

/// Доля оставшегося отсчёта.
pub fn cooldown_left(now: Duration, start: Duration, end: Duration) -> f32 {
    if end <= start || now >= end {
        return 0.0;
    }
    (end.saturating_sub(now).as_secs_f32() / (end - start).as_secs_f32()).clamp(0.0, 1.0)
}

/// Числа на значках-счётчиках каждый кадр (`UpdateAlertSpriteEntity`).
fn update_counters(mut game: ResMut<Game>, nodes: Query<&AlertViewNode>) {
    let world = &mut game.0;
    let Some(player) = world.get_resource::<ClientNet>().and_then(|n| n.attached) else {
        return;
    };
    for node in &nodes {
        let Some(counter) = world.get::<GenericCounterAlert>(node.view).cloned() else {
            continue;
        };
        let mut event = GetGenericAlertCounterAmount {
            alert: node.alert.clone(),
            amount: None,
        };
        astrocore_ecs::EventWorldExt::raise(world, player, &mut event);
        let Some(amount) = event.amount else {
            continue;
        };
        let Some(mut sprite) = world.get::<Sprite>(node.view).cloned() else {
            continue;
        };
        set_counter(&mut sprite, &counter, amount);
        if world.get::<Sprite>(node.view) != Some(&sprite) {
            world.entity_mut(node.view).insert(sprite);
        }
    }
}

fn update_cooldowns(game: Res<Game>, mut shades: Query<(&CooldownShade, &mut Node)>) {
    let now = game
        .0
        .get_resource::<GameTime>()
        .map(GameTime::cur_time)
        .unwrap_or_default();
    for (shade, mut node) in &mut shades {
        let height = Val::Px(ICON * cooldown_left(now, shade.0, shade.1));
        if node.height != height {
            node.height = height;
        }
    }
}

/// Панель значков тревог.
pub struct AlertsUiPlugin;

impl Plugin for AlertsUiPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (sync_panel, update_counters, update_cooldowns).chain(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counter_sprite() -> Sprite {
        let layer = |key: &str| astrocore_client::SpriteLayer {
            map: vec![key.to_owned()],
            ..astrocore_client::SpriteLayer::default()
        };
        Sprite {
            layers: vec![layer(BASE_LAYER), layer("1"), layer("10"), layer("100")],
            ..Sprite::default()
        }
    }

    #[test]
    fn counter_digits_follow_generic_counter_alert() {
        let mut sprite = counter_sprite();
        let counter = GenericCounterAlert::default();
        set_counter(&mut sprite, &counter, 42);
        let states: Vec<_> = sprite.layers[1..]
            .iter()
            .map(|l| (l.state.clone().unwrap(), l.visible, l.offset.x))
            .collect();
        assert_eq!(
            states,
            [
                ("2".to_owned(), true, 0.5),
                ("4".to_owned(), true, 0.3125),
                ("0".to_owned(), false, 0.125)
            ]
        );
        // Больше трёх цифр не показать: 999.
        set_counter(&mut sprite, &counter, 12345);
        assert_eq!(sprite.layers[3].state.as_deref(), Some("9"));
        // Без скрытия нулей и центровки — все цифры на своих местах.
        let mut sprite = counter_sprite();
        let fixed = GenericCounterAlert {
            center_glyph: false,
            hide_leading_zeroes: false,
            ..GenericCounterAlert::default()
        };
        set_counter(&mut sprite, &fixed, 7);
        let states: Vec<_> = sprite.layers[1..]
            .iter()
            .map(|l| (l.state.clone().unwrap(), l.visible))
            .collect();
        assert_eq!(
            states,
            [
                ("7".to_owned(), true),
                ("0".to_owned(), true),
                ("0".to_owned(), true)
            ]
        );
    }

    #[test]
    fn base_layer_takes_the_alert_icon() {
        let mut sprite = counter_sprite();
        set_base_icon(
            &mut sprite,
            &AlertIcon::Rsi {
                sprite: "/Textures/Interface/Alerts/telltale_heart.rsi".into(),
                state: "telltale".into(),
            },
        );
        assert_eq!(sprite.layers[0].state.as_deref(), Some("telltale"));
        assert_eq!(
            sprite.layers[0].sprite.as_deref(),
            Some("/Textures/Interface/Alerts/telltale_heart.rsi")
        );
    }

    #[test]
    fn cooldown_shade_shrinks_to_nothing() {
        let (start, end) = (Duration::from_secs(10), Duration::from_secs(20));
        assert_eq!(cooldown_left(Duration::from_secs(10), start, end), 1.0);
        assert_eq!(cooldown_left(Duration::from_secs(15), start, end), 0.5);
        assert_eq!(cooldown_left(Duration::from_secs(25), start, end), 0.0);
    }
}
