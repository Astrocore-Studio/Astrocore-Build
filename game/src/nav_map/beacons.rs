//! Маяки навигационной карты: текст (по умолчанию — из ключа перевода), цвет, включён ли;
//! настраиваемый маяк задаёт имя точки телепорта призраков, его меняют в окне (журнал
//! администратора), при осмотре видно, включён ли он, его цвет и надпись; ближайший маяк
//! словами («у мостика», «к северу от бара», «далеко к северу»). Образец —
//! `NavMapBeaconComponent`, `ConfigurableNavMapBeaconComponent`,
//! `NavMapBeaconConfigureBuiMessage`, `NavMapSystem` (`TryCreateNavMapBeaconData`,
//! `UpdateBeaconEnabledVisuals`, `SetBeaconEnabled`, `ToggleBeacon`,
//! `GetNearestBeaconString`, `OnConfigurableExamined`), `ServerNavMapSystem`
//! (`OnNavMapBeaconMapInit`, `OnConfigurableMapInit`, `OnConfigureMessage`) SS14 @ 2f4a2aad.
//!
//! Как в SS14: включение маяка (`SetBeaconEnabled`) не обновляет маяки на карте — только
//! вид; карта узнаёт о нём при закреплении или настройке.

use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::{MapCoordinates, MapWorldExt, Transform, TransformWorldExt};
use astrocore_net::AppearanceWorldExt;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use super::components::NavMapBeaconData;
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::examine::loc;

/// Ключ окна настройки маяка (`NavMapBeaconUiKey.Key`).
pub const NAV_MAP_BEACON_UI_KEY: &str = "enum.NavMapBeaconUiKey.Key";
/// Ключ вида «маяк включён» (`NavMapBeaconVisuals.Enabled`).
pub const NAV_MAP_BEACON_VISUALS_ENABLED: &str = "enum.NavMapBeaconVisuals.Enabled";

/// Ближе этого к маяку — «у маяка» (`CloseDistance`).
const CLOSE_DISTANCE: f32 = 15.0;
/// Дальше этого — «далеко» (`FarDistance`).
const FAR_DISTANCE: f32 = 30.0;

/// Маяк навигационной карты (`NavMapBeaconComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NavMapBeacon {
    pub text: Option<String>,
    pub default_text: Option<String>,
    pub color: String,
    pub enabled: bool,
}

impl Default for NavMapBeacon {
    fn default() -> Self {
        Self {
            text: None,
            default_text: None,
            color: "orange".into(),
            enabled: true,
        }
    }
}

/// Маяк, который настраивают (`ConfigurableNavMapBeaconComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ConfigurableNavMapBeacon {}

/// Настроить маяк (`NavMapBeaconConfigureBuiMessage`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NavMapBeaconConfigure {
    pub text: Option<String>,
    pub enabled: bool,
    pub color: String,
}

/// Цвет строкой `#rrggbb` (`ToHexNoAlpha`); нераспознанный — как есть.
pub fn hex_no_alpha(color: &str) -> String {
    astrocore_math::Color::parse(color).map_or_else(
        || color.to_owned(),
        |c| c.to_hex().chars().take(7).collect(),
    )
}

/// Маяк для карты (`TryCreateNavMapBeaconData`): включён, на гриде и закреплён.
pub fn beacon_data(world: &World, entity: Entity) -> Option<NavMapBeaconData> {
    let beacon = world.get::<NavMapBeacon>(entity)?;
    let transform = world.get::<Transform>(entity)?;
    if !beacon.enabled || transform.grid().is_none() || !transform.anchored() {
        return None;
    }
    let text = beacon
        .text
        .clone()
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| world.entity_name(entity));
    let position = transform.local_position();
    Some(NavMapBeaconData {
        color: beacon.color.clone(),
        text,
        position: (position.x, position.y),
    })
}

/// Вид «включён» (`UpdateBeaconEnabledVisuals`): включён и закреплён.
pub fn update_beacon_enabled_visuals(world: &mut World, entity: Entity) {
    let enabled = world.get::<NavMapBeacon>(entity).is_some_and(|b| b.enabled)
        && world
            .get::<Transform>(entity)
            .is_some_and(Transform::anchored);
    world.set_appearance(entity, NAV_MAP_BEACON_VISUALS_ENABLED, enabled);
}

/// Включить или выключить маяк (`SetBeaconEnabled`).
pub fn set_beacon_enabled(world: &mut World, entity: Entity, enabled: bool) {
    let Some(mut beacon) = world.get_mut::<NavMapBeacon>(entity) else {
        return;
    };
    if beacon.enabled == enabled {
        return;
    }
    beacon.enabled = enabled;
    update_beacon_enabled_visuals(world, entity);
}

/// Переключить маяк (`ToggleBeacon`).
pub fn toggle_beacon(world: &mut World, entity: Entity) {
    let Some(enabled) = world.get::<NavMapBeacon>(entity).map(|b| b.enabled) else {
        return;
    };
    set_beacon_enabled(world, entity, !enabled);
}

/// Где точка относительно ближайшего включённого настраиваемого маяка
/// (`GetNearestBeaconString`): «у мостика», «к северу от бара».
pub fn nearest_beacon_string(world: &mut World, coordinates: MapCoordinates) -> String {
    let beacons: Vec<(String, String, astrocore_math::Vec2)> = world
        .query_filtered::<(Entity, &NavMapBeacon), bevy_ecs::query::With<ConfigurableNavMapBeacon>>(
        )
        .iter(world)
        .filter(|(_, beacon)| beacon.enabled)
        .filter_map(|(entity, beacon)| {
            let text = beacon.text.clone()?;
            let position = world.map_coordinates(entity)?;
            (position.map == coordinates.map)
                .then(|| (text, beacon.color.clone(), position.position))
        })
        .collect();
    let nearest = beacons.into_iter().min_by(|a, b| {
        a.2.distance_squared(coordinates.position)
            .total_cmp(&b.2.distance_squared(coordinates.position))
    });
    let Some((text, color, position)) = nearest else {
        return loc(world, "nav-beacon-pos-no-beacons", &[]);
    };
    // Направление — с поправкой на поворот грида под маяком.
    let grid_rotation = world
        .find_grid_at(MapCoordinates::new(coordinates.map, position))
        .and_then(|grid| world.get::<Transform>(grid))
        .map_or(astrocore_math::Angle::ZERO, Transform::local_rotation);
    let offset = coordinates.position - position;
    let direction = (astrocore_math::Angle::from_world_vec(offset) - grid_rotation).direction();
    let length = offset.length();
    if length < CLOSE_DISTANCE {
        return loc(
            world,
            "nav-beacon-pos-format",
            &[
                ("color", LocArg::from(color)),
                ("marker", LocArg::from(text)),
            ],
        );
    }
    let modifier = if length > FAR_DISTANCE {
        loc(world, "nav-beacon-pos-format-direction-mod-far", &[])
    } else {
        String::new()
    };
    let direction = crate::examine::format_direction(world, direction).to_lowercase();
    loc(
        world,
        "nav-beacon-pos-format-direction",
        &[
            ("modifier", LocArg::from(modifier)),
            ("direction", LocArg::from(direction)),
            ("color", LocArg::from(color)),
            ("marker", LocArg::from(text)),
        ],
    )
}

/// Текст при осмотре настраиваемого маяка (`OnConfigurableExamined`).
pub fn examine_text(world: &World, beacon: &NavMapBeacon) -> String {
    loc(
        world,
        "nav-beacon-examine-text",
        &[
            (
                "enabled",
                LocArg::from(if beacon.enabled { "true" } else { "false" }),
            ),
            ("color", LocArg::from(hex_no_alpha(&beacon.color))),
            (
                "label",
                LocArg::from(beacon.text.clone().unwrap_or_default()),
            ),
        ],
    )
}

/// Текст по умолчанию при появлении на карте (`OnNavMapBeaconMapInit`) и имя точки
/// телепорта у настраиваемого маяка (`OnConfigurableMapInit`).
pub(super) fn on_map_init(world: &mut World, entity: Entity) {
    let Some(beacon) = world.get::<NavMapBeacon>(entity).cloned() else {
        return;
    };
    if beacon.text.is_none()
        && let Some(key) = beacon.default_text
    {
        let text = loc(world, &key, &[]);
        if let Some(mut stored) = world.get_mut::<NavMapBeacon>(entity) {
            stored.text = Some(text);
        }
    }
    super::server::update_beacon_data(world, entity);
    if world.get::<ConfigurableNavMapBeacon>(entity).is_some() {
        let text = world
            .get::<NavMapBeacon>(entity)
            .and_then(|b| b.text.clone());
        if let Some(mut warp) = world.get_mut::<crate::ghost::WarpPoint>(entity) {
            warp.location = text;
        }
        update_beacon_enabled_visuals(world, entity);
    }
}

/// Настройка маяка из окна (`OnConfigureMessage`).
pub(super) fn on_configure(
    world: &mut World,
    entity: Entity,
    actor: Entity,
    message: &NavMapBeaconConfigure,
) {
    let Some(beacon) = world.get::<NavMapBeacon>(entity).cloned() else {
        return;
    };
    if beacon.text == message.text
        && beacon.color == message.color
        && beacon.enabled == message.enabled
    {
        return;
    }
    let text = format!(
        "{} configured NavMapBeacon '{}' with text '{}', color {}, and {} it.",
        world.entity_name(actor),
        world.entity_name(entity),
        message.text.clone().unwrap_or_default(),
        hex_no_alpha(&message.color),
        if message.enabled {
            "enabled"
        } else {
            "disabled"
        }
    );
    add_admin_log(world, LogType::Action, LogImpact::Medium, &text, &[], &[]);
    if let Some(mut warp) = world.get_mut::<crate::ghost::WarpPoint>(entity) {
        warp.location.clone_from(&message.text);
    }
    if let Some(mut beacon) = world.get_mut::<NavMapBeacon>(entity) {
        beacon.text.clone_from(&message.text);
        beacon.color.clone_from(&message.color);
        beacon.enabled = message.enabled;
    }
    update_beacon_enabled_visuals(world, entity);
    super::server::update_beacon_data(world, entity);
}
