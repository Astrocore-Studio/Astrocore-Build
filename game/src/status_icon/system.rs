//! Сбор и видимость значков (`StatusIconSystem` клиента), значок должности
//! (`SharedJobStatusSystem`, `JobStatusSystem` клиента) и настройки показа.

use std::sync::Arc;

use astrocore_console::{CVarDef, CVarFlags, ConfigWorldExt};
use astrocore_ecs::EventWorldExt;
use astrocore_map::{ContainerWorldExt, TransformWorldExt};
use astrocore_net::ClientNet;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{GetStatusIconsEvent, JobStatus, ShowCrewIcons, ShowJobIcons};
use super::data::{StatusIconData, job_icon, status_icon};
use super::hud::{hud_active, hud_components};
use crate::access::{IdCard, Pda, get_id_card};
use crate::hands::HandsWorldExt;
use crate::inventory::InventoryWorldExt;

/// Значки включены у всех (`game.global_status_icons_enabled`).
pub const GLOBAL_STATUS_ICONS_ENABLED: CVarDef<bool> = CVarDef::new(
    "game.global_status_icons_enabled",
    true,
    CVarFlags::SERVER.union(CVarFlags::REPLICATED),
    "Показывать значки статуса над сущностями.",
);

/// Значки включены у этого игрока (`game.local_status_icons_enabled`).
pub const LOCAL_STATUS_ICONS_ENABLED: CVarDef<bool> = CVarDef::new(
    "game.local_status_icons_enabled",
    true,
    CVarFlags::CLIENTONLY,
    "Показывать значки статуса над сущностями у себя.",
);

/// Значок без карты (`JobIconForNoId`).
const JOB_ICON_NO_ID: &str = "JobIconNoId";
/// Значок карты без значка (`IdCardComponent.JobIcon` по умолчанию).
const JOB_ICON_UNKNOWN: &str = "JobIconUnknown";
/// Рамка экипажа (`CrewBorderIcon`).
const CREW_BORDER_ICON: &str = "CrewBorderIcon";
/// Рамка «не уверен» (`CrewUncertainBorderIcon`).
const CREW_UNCERTAIN_BORDER_ICON: &str = "CrewUncertainBorderIcon";

/// Сущность игрока на клиенте.
pub fn local_player(world: &World) -> Option<Entity> {
    world.get_resource::<ClientNet>().and_then(|n| n.attached)
}

/// Показ значков включён (`_globalEnabled && _localEnabled`).
pub fn icons_enabled(world: &World) -> bool {
    world.cvar(&GLOBAL_STATUS_ICONS_ENABLED) && world.cvar(&LOCAL_STATUS_ICONS_ENABLED)
}

/// Значки сущности (`GetStatusIcons`) по приоритету.
pub fn get_status_icons(world: &mut World, entity: Entity) -> Vec<Arc<StatusIconData>> {
    let mut event = GetStatusIconsEvent::default();
    world.raise(entity, &mut event);
    event.icons.sort_by_key(|icon| icon.priority);
    event.icons
}

/// Виден ли значок сущности игроку (`IsVisible`).
pub fn is_visible(
    world: &World,
    entity: Entity,
    data: &StatusIconData,
    viewer: Option<Entity>,
) -> bool {
    if viewer == Some(entity) {
        return true;
    }
    if data.visible_to_ghosts
        && viewer.is_some_and(|v| world.get::<crate::ghost::Ghost>(v).is_some())
    {
        return true;
    }
    if data.hide_in_container && world.is_in_container_or_nested(entity) {
        return false;
    }
    if data.hide_on_stealth
        && world
            .get::<crate::stealth::Stealth>(entity)
            .is_some_and(|s| s.enabled)
    {
        return false;
    }
    #[cfg(feature = "client")]
    if world
        .get::<astrocore_client::Sprite>(entity)
        .is_some_and(|s| !s.visible)
    {
        return false;
    }
    if let Some(show_to) = &data.show_to
        && !viewer.is_some_and(|v| show_to.is_valid(world, v))
    {
        return false;
    }
    true
}

/// Значок должности по картам в руках и в слоте `id` (`UpdateStatus`).
pub fn update_job_status(world: &mut World, entity: Entity) {
    if world.get::<JobStatus>(entity).is_none() {
        return;
    }
    let mut items = world.held_items(entity);
    if let Some(id) = world.slot_entity(entity, "id")
        && !items.contains(&id)
    {
        items.push(id);
    }
    let icon = items
        .into_iter()
        .find_map(|item| get_id_card(world, item))
        .and_then(|card| world.get::<IdCard>(card))
        .map_or(JOB_ICON_NO_ID.to_owned(), |card| {
            card.job_icon
                .clone()
                .unwrap_or_else(|| JOB_ICON_UNKNOWN.to_owned())
        });
    let is_crew = job_icon(world, &icon).is_some_and(|i| i.is_crew_job);
    let wanted = JobStatus {
        job_status_icon: Some(icon),
        is_crew,
    };
    if world.get::<JobStatus>(entity) != Some(&wanted) {
        world.entity_mut(entity).insert(wanted);
    }
}

/// Карта сменилась — обновить значок её носящего (`UpdateIdHolderStatus`, `GetIdHolder`).
pub fn update_id_holder_status(world: &mut World, card: Entity) {
    let Some(mut holder) = world.parent(card) else {
        return;
    };
    if world.get::<Pda>(holder).is_some() {
        match world.parent(holder) {
            Some(parent) => holder = parent,
            None => return,
        }
    }
    update_job_status(world, holder);
}

/// Значки должности и рамки экипажа (`JobStatusSystem.OnGetStatusIconsEvent`).
pub(super) fn on_get_job_icons(world: &mut World, entity: Entity, event: &mut GetStatusIconsEvent) {
    let Some(status) = world.get::<JobStatus>(entity).cloned() else {
        return;
    };
    let player = local_player(world);
    if hud_active::<ShowJobIcons>(world, player)
        && let Some(icon) = status.job_status_icon.and_then(|id| job_icon(world, &id))
    {
        event.icons.push(icon);
    }
    let crew = hud_components::<ShowCrewIcons>(world, player);
    if !crew.is_empty() {
        let id = if crew.iter().any(|c| c.uncertain_crew_border) {
            Some(CREW_UNCERTAIN_BORDER_ICON)
        } else if status.is_crew {
            Some(CREW_BORDER_ICON)
        } else {
            None
        };
        if let Some(icon) = id.and_then(|id| status_icon(world, id)) {
            event.icons.push(icon);
        }
    }
}
