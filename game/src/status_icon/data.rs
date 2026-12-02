//! Данные значков (`StatusIconData`, `StatusIconPrototype`, `JobIconPrototype`): записи
//! `statusIcon` и `jobIcon` разбираются при первом обращении и запоминаются.

use std::collections::HashMap;
use std::sync::Arc;

use astrocore_data::DataNode;
use astrocore_prototypes::Prototypes;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;

use crate::sprite_specifier::SpriteSpecifier;
use crate::whitelist::EntityWhitelist;

/// Вид записи значка статуса.
pub const STATUS_ICON_KIND: &str = "statusIcon";
/// Вид записи значка должности.
pub const JOB_ICON_KIND: &str = "jobIcon";

/// Где значок встаёт (`StatusIconLocationPreference`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LocationPreference {
    /// Слева, если слева не больше значков, чем справа.
    #[default]
    None,
    Left,
    Right,
    /// Своё место, без учёта других значков.
    Fixed,
}

/// Слой значка (`StatusIconLayer`): `Mod` ложится поверх последнего основного.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum IconLayer {
    #[default]
    Base,
    Mod,
}

/// Значок статуса (`StatusIconData`).
#[derive(Debug, Clone, PartialEq)]
pub struct StatusIconData {
    pub id: String,
    pub icon: SpriteSpecifier,
    /// Меньше — раньше в ряду.
    pub priority: i32,
    pub visible_to_ghosts: bool,
    pub hide_in_container: bool,
    pub hide_on_stealth: bool,
    pub show_to: Option<EntityWhitelist>,
    pub location_preference: LocationPreference,
    pub layer: IconLayer,
    /// Сдвиг вниз, пикселей.
    pub offset: i32,
    /// Сдвиг вправо, пикселей.
    pub offset_horizontal: i32,
    /// Темнеет без света; иначе светится сам.
    pub is_shaded: bool,
    /// Значок должности: должность экипажа (`IsCrewJob`).
    pub is_crew_job: bool,
}

fn flag(node: &DataNode, key: &str, default: bool) -> bool {
    node.get(key)
        .and_then(DataNode::as_str)
        .map_or(default, |v| v == "true")
}

fn int(node: &DataNode, key: &str, default: i32) -> i32 {
    node.get(key)
        .and_then(DataNode::as_str)
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

impl StatusIconData {
    /// Из записи прототипа.
    pub fn parse(id: &str, node: &DataNode) -> Option<Self> {
        let text = |key: &str| node.get(key).and_then(DataNode::as_str);
        Some(Self {
            id: id.to_owned(),
            icon: SpriteSpecifier::parse(node.get("icon")?)?,
            priority: int(node, "priority", 10),
            visible_to_ghosts: flag(node, "visibleToGhosts", true),
            hide_in_container: flag(node, "hideInContainer", true),
            hide_on_stealth: flag(node, "hideOnStealth", true),
            show_to: node
                .get("showTo")
                .and_then(|w| astrocore_data::from_node(w).ok()),
            location_preference: match text("locationPreference") {
                Some("Left") => LocationPreference::Left,
                Some("Right") => LocationPreference::Right,
                Some("Fixed") => LocationPreference::Fixed,
                _ => LocationPreference::None,
            },
            layer: match text("layer") {
                Some("Mod") => IconLayer::Mod,
                _ => IconLayer::Base,
            },
            offset: int(node, "offset", 0),
            offset_horizontal: int(node, "offsetHorizontal", 0),
            is_shaded: flag(node, "isShaded", false),
            is_crew_job: flag(node, "isCrewJob", true),
        })
    }
}

/// Разобранные значки: (вид, идентификатор) → данные.
#[derive(Resource, Default)]
pub struct StatusIconCache(HashMap<(&'static str, String), Option<Arc<StatusIconData>>>);

/// Значок записи вида `kind` (`statusIcon` или `jobIcon`).
pub fn icon_of(world: &mut World, kind: &'static str, id: &str) -> Option<Arc<StatusIconData>> {
    let key = (kind, id.to_owned());
    if let Some(found) = world
        .get_resource::<StatusIconCache>()
        .and_then(|c| c.0.get(&key))
    {
        return found.clone();
    }
    let parsed = world.get_resource::<Prototypes>().and_then(|p| {
        if p.is_abstract(kind, id) {
            return None;
        }
        StatusIconData::parse(id, p.resolved_node(kind, id)?).map(Arc::new)
    });
    world
        .get_resource_or_insert_with(StatusIconCache::default)
        .0
        .insert(key, parsed.clone());
    parsed
}

/// Значок статуса (`statusIcon`).
pub fn status_icon(world: &mut World, id: &str) -> Option<Arc<StatusIconData>> {
    icon_of(world, STATUS_ICON_KIND, id)
}

/// Значок должности (`jobIcon`).
pub fn job_icon(world: &mut World, id: &str) -> Option<Arc<StatusIconData>> {
    icon_of(world, JOB_ICON_KIND, id)
}
