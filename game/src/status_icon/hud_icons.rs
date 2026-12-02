//! Значки, видные через очки и шлемы: статус СБ (`ShowCriminalRecordIconsSystem`),
//! оперативники (`ShowSyndicateIconsSystem`), щит разума (`ShowMindShieldIconsSystem`),
//! здоровье (`ShowHealthIconsSystem`) клиента SS14 @ 2f4a2aad.
//!
//! Нет пока: значка гниения (`RottingComponent`, гниения нет).

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{
    GetStatusIconsEvent, ShowCriminalRecordIcons, ShowHealthIcons, ShowMindShieldIcons,
    ShowSyndicateIcons,
};
use super::data::status_icon;
use super::hud::{hud_active, hud_components};
use super::system::local_player;
use crate::criminal_records::CriminalRecordIcon;
use crate::nukeops::NukeOperative;

/// Значок щита разума (`MindShieldSystem.StatusIcon`).
const MIND_SHIELD_ICON: &str = "MindShieldIcon";

pub(super) fn on_criminal_record(
    world: &mut World,
    entity: Entity,
    event: &mut GetStatusIconsEvent,
) {
    if !hud_active::<ShowCriminalRecordIcons>(world, local_player(world)) {
        return;
    }
    let Some(id) = world
        .get::<CriminalRecordIcon>(entity)
        .map(|c| c.status_icon.clone())
    else {
        return;
    };
    if let Some(icon) = status_icon(world, &id) {
        event.icons.push(icon);
    }
}

pub(super) fn on_syndicate(world: &mut World, entity: Entity, event: &mut GetStatusIconsEvent) {
    if !hud_active::<ShowSyndicateIcons>(world, local_player(world)) {
        return;
    }
    let Some(id) = world
        .get::<NukeOperative>(entity)
        .map(|c| c.synd_status_icon.clone())
    else {
        return;
    };
    if let Some(icon) = status_icon(world, &id) {
        event.icons.push(icon);
    }
}

pub(super) fn on_mind_shield(world: &mut World, entity: Entity, event: &mut GetStatusIconsEvent) {
    if !hud_active::<ShowMindShieldIcons>(world, local_player(world)) {
        return;
    }
    let (_, visible) = crate::mindshield::mindshield_status(world, entity);
    if visible && let Some(icon) = status_icon(world, MIND_SHIELD_ICON) {
        event.icons.push(icon);
    }
}

/// Значок здоровья по состоянию существа (`DecideHealthIcons`).
pub(super) fn on_health(world: &mut World, entity: Entity, event: &mut GetStatusIconsEvent) {
    let huds = hud_components::<ShowHealthIcons>(world, local_player(world));
    if huds.is_empty() {
        return;
    }
    let Some(injurable) = world.get::<crate::damage::Injurable>(entity).cloned() else {
        return;
    };
    let Some(container) = injurable.damage_container.as_deref() else {
        return;
    };
    if !huds
        .iter()
        .any(|h| h.damage_containers.iter().any(|c| c == container))
    {
        return;
    }
    if container != "Biological" {
        return;
    }
    let Some(state) = world
        .get::<crate::mobs::MobStateComponent>(entity)
        .map(|s| format!("{:?}", s.current_state))
    else {
        return;
    };
    if let Some(icon) = injurable
        .health_icons
        .get(&state)
        .and_then(|id| status_icon(world, id))
    {
        event.icons.push(icon);
    }
}
