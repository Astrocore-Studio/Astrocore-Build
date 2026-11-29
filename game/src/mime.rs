//! Силы мима: обет молчания (немота со значком), по желанию — и письма; действие «невидимая
//! стена» на клетке перед мимом, если она свободна (не внутри контейнера); нажатие на значок
//! обета нарушает его — речь возвращается, стена недоступна, через 5 минут можно дать обет
//! снова нажатием на значок нарушенного обета. Образец — `MimePowersSystem`,
//! `MimePowersComponent`, `InvisibleWallActionEvent`, `BreakVowAlertEvent`,
//! `RetakeVowAlertEvent` SS14 @ 2f4a2aad.

use astrocore_ecs::{
    ComponentShutdown, EventWorldExt, GameTime, GameWorldExt, MapInit, RegistryWorldExt, Update,
};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::{
    ContainerWorldExt, EntityCoordinates, MapWorldExt, SpawnWorldExt, TileCoord, Transform,
    TransformWorldExt,
};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::actions::{ActionEvent, ActionsWorldExt};
use crate::alerts::AlertClicked;
use crate::examine::loc;
use crate::popups::{PopupType, PopupWorldExt};

/// Эффект обета молчания (`MutedEffect`).
pub const MUTED_EFFECT: &str = "StatusEffectMimeMuted";

fn yes() -> bool {
    true
}

fn wall() -> String {
    "WallInvisible".into()
}

fn wall_action() -> Option<String> {
    Some("ActionMimeInvisibleWall".into())
}

fn five_minutes() -> f64 {
    300.0
}

fn vow_broken_alert() -> String {
    "VowBroken".into()
}

fn fail_write() -> String {
    "paper-component-illiterate-mime".into()
}

/// Силы мима (`MimePowersComponent`). Времена — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MimePowers {
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default = "wall")]
    pub wall_prototype: String,
    #[serde(default = "wall_action")]
    pub invisible_wall_action: Option<String>,
    #[serde(skip)]
    pub invisible_wall_action_entity: Option<Entity>,
    #[serde(default)]
    pub vow_broken: bool,
    #[serde(default)]
    pub ready_to_repent: bool,
    #[serde(default)]
    pub vow_repent_time: f64,
    #[serde(
        default = "five_minutes",
        deserialize_with = "crate::signal_timer::seconds"
    )]
    pub vow_cooldown: f64,
    #[serde(default = "vow_broken_alert")]
    pub vow_broken_alert: String,
    #[serde(default)]
    pub prevent_writing: bool,
    #[serde(default = "fail_write")]
    pub fail_write_message: String,
}

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

fn powers(world: &World, mime: Entity) -> Option<MimePowers> {
    world.get::<MimePowers>(mime).cloned()
}

fn popup_self(world: &mut World, mime: Entity, key: &str) {
    let text = loc(world, key, &[]);
    world.popup_entity_for(&text, mime, mime, PopupType::Small);
}

/// Запрет письма на время обета (`EnsureComp<BlockWritingComponent>`).
fn block_writing(world: &mut World, mime: Entity, message: &str) {
    world.entity_mut(mime).insert(crate::paper::BlockWriting {
        fail_write_message: message.to_owned(),
    });
}

fn give_wall_action(world: &mut World, mime: Entity) {
    let Some(prototype) = powers(world, mime).and_then(|p| p.invisible_wall_action) else {
        return;
    };
    let action = world.add_action(mime, &prototype, None);
    if let Some(mut stored) = world.get_mut::<MimePowers>(mime) {
        stored.invisible_wall_action_entity = action;
    }
}

fn take_wall_action(world: &mut World, mime: Entity) {
    let action = world
        .get_mut::<MimePowers>(mime)
        .and_then(|mut p| p.invisible_wall_action_entity.take());
    if let Some(action) = action {
        world.remove_action(mime, action);
    }
}

/// Нарушить обет (`BreakVow`).
pub fn break_vow(world: &mut World, mime: Entity) {
    let Some(component) = powers(world, mime) else {
        return;
    };
    if component.vow_broken {
        return;
    }
    let repent = now(world) + component.vow_cooldown;
    if let Some(mut stored) = world.get_mut::<MimePowers>(mime) {
        stored.enabled = false;
        stored.vow_broken = true;
        stored.vow_repent_time = repent;
    }
    crate::status_effect::try_remove_status_effect(world, mime, MUTED_EFFECT);
    if component.prevent_writing {
        world
            .entity_mut(mime)
            .remove::<crate::paper::BlockWriting>();
    }
    crate::alerts::show_alert(world, mime, &component.vow_broken_alert, None);
    take_wall_action(world, mime);
}

/// Дать обет снова (`RetakeVow`).
pub fn retake_vow(world: &mut World, mime: Entity) {
    let Some(component) = powers(world, mime) else {
        return;
    };
    if !component.ready_to_repent {
        popup_self(world, mime, "mime-not-ready-repent");
        return;
    }
    if let Some(mut stored) = world.get_mut::<MimePowers>(mime) {
        stored.enabled = true;
        stored.ready_to_repent = false;
        stored.vow_broken = false;
    }
    crate::status_effect::try_set_status_effect_duration(world, mime, MUTED_EFFECT, None, None);
    if component.prevent_writing {
        block_writing(world, mime, &component.fail_write_message);
    }
    crate::alerts::clear_alert(world, mime, &component.vow_broken_alert);
    give_wall_action(world, mime);
}

/// Клетка перед мимом: грид и номер клетки.
fn tile_in_front(world: &World, mime: Entity) -> Option<(Entity, TileCoord)> {
    let transform = world.get::<Transform>(mime)?;
    let offset = transform.local_rotation().to_world_vec();
    let coordinates: EntityCoordinates = world.coordinates(mime)?;
    let map = world.to_map_coordinates(EntityCoordinates {
        position: coordinates.position + offset,
        ..coordinates
    })?;
    let snapped = world.snap_to_grid_or_map(map)?;
    world.get::<astrocore_map::MapGrid>(snapped.parent)?;
    Some((
        snapped.parent,
        TileCoord::containing(snapped.position, snapped.z),
    ))
}

/// Невидимая стена (`OnInvisibleWall`).
fn on_invisible_wall(world: &mut World, mime: Entity) -> bool {
    let Some(component) = powers(world, mime) else {
        return false;
    };
    if !component.enabled || world.is_in_container_or_nested(mime) {
        return false;
    }
    let Some((grid, cell)) = tile_in_front(world, mime) else {
        return false;
    };
    if crate::floor_tile::blocked_by_mobs(world, grid, cell) {
        popup_self(world, mime, "mime-invisible-wall-failed");
        return false;
    }
    let name = LocArg::from(world.entity_arg(mime));
    let own = loc(
        world,
        "mime-invisible-wall-popup-self",
        &[("mime", name.clone())],
    );
    let others = loc(world, "mime-invisible-wall-popup-others", &[("mime", name)]);
    world.popup_entity_split(&own, &others, mime, mime, PopupType::Small);
    let at = EntityCoordinates::new(grid, cell.center());
    let _ = world.spawn_attached(&component.wall_prototype, at);
    true
}

/// Пора ли можно дать обет снова (`Update`).
fn update(world: &mut World) {
    let time = now(world);
    let ready: Vec<Entity> = world
        .query::<(Entity, &MimePowers)>()
        .iter(world)
        .filter(|(_, m)| m.vow_broken && !m.ready_to_repent && time >= m.vow_repent_time)
        .map(|(e, _)| e)
        .collect();
    for mime in ready {
        if let Some(mut stored) = world.get_mut::<MimePowers>(mime) {
            stored.ready_to_repent = true;
        }
        popup_self(world, mime, "mime-ready-to-repent");
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<MimePowers>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<MimePowers, MapInit>(|world, mime, _| {
        let Some(component) = powers(world, mime) else {
            return;
        };
        if !component.vow_broken {
            crate::status_effect::try_set_status_effect_duration(
                world,
                mime,
                MUTED_EFFECT,
                None,
                None,
            );
        }
        if component.prevent_writing {
            block_writing(world, mime, &component.fail_write_message);
        }
        give_wall_action(world, mime);
    });
    world.subscribe::<MimePowers, ComponentShutdown>(|world, mime, _| {
        crate::status_effect::try_remove_status_effect(world, mime, MUTED_EFFECT);
        take_wall_action(world, mime);
    });
    world.subscribe::<MimePowers, ActionEvent>(|world, mime, event| {
        if event.handled || event.kind != "InvisibleWallActionEvent" {
            return;
        }
        // Обработано — значит, начнётся перезарядка.
        event.handled = on_invisible_wall(world, mime);
    });
    world.subscribe::<MimePowers, AlertClicked>(|world, mime, event| {
        if event.handled {
            return;
        }
        match event.event.as_str() {
            "BreakVowAlertEvent" => break_vow(world, mime),
            "RetakeVowAlertEvent" => retake_vow(world, mime),
            _ => return,
        }
        event.handled = true;
    });
    world.add_game_systems(Update, update);
}

#[cfg(test)]
mod tests;
