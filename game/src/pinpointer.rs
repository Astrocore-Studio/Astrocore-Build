//! Пинпоинтер: включается «использованием»; ищет ближайшую сущность с компонентом из
//! данных на своей карте (при включении и после каждого прибытия шаттла) и каждый такт
//! показывает направление и расстояние до цели — «на месте», «близко», «средне», «далеко»
//! или «неизвестно». Перенастраиваемый наводится на сущность щелчком, пока выключен;
//! электромагнит делает перенастраиваемым любой. Стрелку на экране поворачивает клиент
//! (`pinpointer_view.rs`). Образец — `SharedPinpointerSystem`, `PinpointerSystem` сервера,
//! `PinpointerComponent`, `PinpointerVisuals` SS14 @ 2f4a2aad.
//!
//! Как в SS14: из целей на одном расстоянии остаётся первая найденная; угол стрелки
//! меняется, только если сдвинулся больше точности.
//! Отличие: имя цели — имя сущности, а не опознанная личность (опознавания нет).

use astrocore_ecs::{EventWorldExt, GameWorldExt, RegistryWorldExt, Update};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::{Transform, TransformWorldExt};
use astrocore_math::Angle;
use astrocore_net::{AppearanceWorldExt, NetRegistryWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::emag::GotEmagged;
use crate::examine::{Examined, loc};
use crate::interaction::{ActivateInWorld, AfterInteract};

/// Ключи внешнего вида (`PinpointerVisuals`).
pub const VISUALS_IS_ACTIVE: &str = "enum.PinpointerVisuals.IsActive";
pub const VISUALS_TARGET_DISTANCE: &str = "enum.PinpointerVisuals.TargetDistance";
/// Слой экрана со стрелкой (`PinpointerLayers.Screen`).
pub const SCREEN_LAYER: &str = "enum.PinpointerLayers.Screen";

/// Расстояние до цели (`Distance`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Distance {
    #[default]
    Unknown,
    Reached,
    Close,
    Medium,
    Far,
}

impl Distance {
    pub fn name(self) -> &'static str {
        match self {
            Self::Unknown => "Unknown",
            Self::Reached => "Reached",
            Self::Close => "Close",
            Self::Medium => "Medium",
            Self::Far => "Far",
        }
    }
}

fn medium() -> f32 {
    16.0
}
fn close() -> f32 {
    8.0
}
fn reached() -> f32 {
    1.0
}
fn precision() -> f64 {
    0.09
}

/// Пинпоинтер (`PinpointerComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pinpointer {
    /// Компонент, по которому ищется цель.
    #[serde(default)]
    pub component: Option<String>,
    #[serde(default = "medium")]
    pub medium_distance: f32,
    #[serde(default = "close")]
    pub close_distance: f32,
    #[serde(default = "reached")]
    pub reached_distance: f32,
    /// Наименьший сдвиг угла стрелки, радианы.
    #[serde(default = "precision")]
    pub precision: f64,
    #[serde(default)]
    pub target_name: Option<String>,
    #[serde(default)]
    pub update_target_name: bool,
    #[serde(default)]
    pub can_retarget: bool,
    #[serde(skip)]
    pub target: Option<Entity>,
    #[serde(default)]
    pub is_active: bool,
    #[serde(default)]
    pub arrow_angle: Angle,
    #[serde(default)]
    pub distance_to_target: Distance,
}

impl Pinpointer {
    /// Есть ли цель (`HasTarget`).
    pub fn has_target(&self) -> bool {
        self.distance_to_target != Distance::Unknown
    }
}

fn edit(world: &mut World, entity: Entity, change: impl FnOnce(&mut Pinpointer)) {
    if let Some(mut comp) = world.get_mut::<Pinpointer>(entity) {
        change(&mut comp);
    }
}

/// Навести на цель (`SetTarget`).
pub fn set_target(world: &mut World, entity: Entity, target: Option<Entity>) {
    let Some(comp) = world.get::<Pinpointer>(entity).cloned() else {
        return;
    };
    if comp.target == target {
        return;
    }
    let name = target.map(|t| world.entity_name(t));
    edit(world, entity, |p| {
        p.target = target;
        if p.update_target_name {
            p.target_name = name;
        }
    });
    if comp.is_active {
        update_direction_to_target(world, entity);
    }
}

/// Включить или выключить (`TogglePinpointer`).
pub fn toggle_pinpointer(world: &mut World, entity: Entity) -> bool {
    let Some(active) = world.get::<Pinpointer>(entity).map(|p| !p.is_active) else {
        return false;
    };
    edit(world, entity, |p| p.is_active = active);
    update_appearance(world, entity);
    active
}

fn update_appearance(world: &mut World, entity: Entity) {
    let Some(comp) = world.get::<Pinpointer>(entity).cloned() else {
        return;
    };
    world.set_appearance(entity, VISUALS_IS_ACTIVE, comp.is_active);
    world.set_appearance(
        entity,
        VISUALS_TARGET_DISTANCE,
        comp.distance_to_target.name(),
    );
}

/// Ближайшая сущность с компонентом на той же карте (`FindTargetFromComponent`).
fn find_target_from_component(
    world: &mut World,
    entity: Entity,
    component: &str,
) -> Option<Entity> {
    let map = world.get::<Transform>(entity).and_then(Transform::map)?;
    let position = world.world_transform(entity)?.position;
    let mut candidates: Vec<Entity> = world
        .query_filtered::<Entity, bevy_ecs::query::With<Transform>>()
        .iter(world)
        .collect();
    candidates.sort();
    let mut best: Option<(f32, Entity)> = None;
    for other in candidates {
        if !crate::whitelist::has_component_named(world, other, component)
            || world.get::<Transform>(other).and_then(Transform::map) != Some(map)
        {
            continue;
        }
        let Some(at) = world.world_transform(other) else {
            continue;
        };
        let distance = (at.position - position).length_squared();
        // Одинаковое расстояние не заменяет найденную (`SortedList.TryAdd`).
        if best.is_none_or(|(d, _)| distance < d) {
            best = Some((distance, other));
        }
    }
    best.map(|(_, e)| e)
}

/// Найти цель по компоненту (`LocateTarget`).
fn locate_target(world: &mut World, entity: Entity) {
    let Some(comp) = world.get::<Pinpointer>(entity).cloned() else {
        return;
    };
    let (true, Some(component)) = (comp.is_active, comp.component) else {
        return;
    };
    let target = find_target_from_component(world, entity, &component);
    set_target(world, entity, target);
}

fn calculate_distance(length: f32, comp: &Pinpointer) -> Distance {
    if length <= comp.reached_distance {
        Distance::Reached
    } else if length <= comp.close_distance {
        Distance::Close
    } else if length <= comp.medium_distance {
        Distance::Medium
    } else {
        Distance::Far
    }
}

/// Направление и расстояние до цели (`UpdateDirectionToTarget`).
fn update_direction_to_target(world: &mut World, entity: Entity) {
    let Some(comp) = world.get::<Pinpointer>(entity).cloned() else {
        return;
    };
    if !comp.is_active {
        return;
    }
    let Some(target) = comp.target.filter(|t| world.get_entity(*t).is_ok()) else {
        edit(world, entity, |p| p.distance_to_target = Distance::Unknown);
        return;
    };
    let map_of = |e: Entity| world.get::<Transform>(e).and_then(Transform::map);
    let direction = if map_of(entity).is_some() && map_of(entity) == map_of(target) {
        world
            .world_transform(target)
            .zip(world.world_transform(entity))
            .map(|(t, p)| t.position - p.position)
    } else {
        None
    };
    let distance = direction.map_or(Distance::Unknown, |v| calculate_distance(v.length(), &comp));
    edit(world, entity, |p| {
        if let Some(v) = direction {
            let angle = Angle::from_world_vec(v);
            if !p.arrow_angle.equals_approx(angle, p.precision as f32) {
                p.arrow_angle = angle;
            }
        }
        p.distance_to_target = distance;
    });
    if comp.distance_to_target != distance {
        update_appearance(world, entity);
    }
}

fn update(world: &mut World) {
    let mut all: Vec<Entity> = world
        .query_filtered::<Entity, bevy_ecs::query::With<Pinpointer>>()
        .iter(world)
        .collect();
    all.sort();
    for entity in all {
        update_direction_to_target(world, entity);
    }
}

/// Перенастроить щелчком по сущности (`OnAfterInteract`).
fn on_after_interact(world: &mut World, entity: Entity, event: &mut AfterInteract) {
    let Some(target) = event.target.filter(|_| event.can_reach) else {
        return;
    };
    let Some(comp) = world.get::<Pinpointer>(entity).cloned() else {
        return;
    };
    if !comp.can_retarget || comp.is_active {
        return;
    }
    event.handled = true;
    let name = world.entity_name(target);
    edit(world, entity, |p| {
        p.target = Some(target);
        if p.update_target_name {
            p.target_name = Some(name);
        }
    });
    let text = format!(
        "{} set target of {} to {}",
        world.entity_name(event.user),
        world.entity_name(entity),
        world.entity_name(target)
    );
    add_admin_log(world, LogType::Action, LogImpact::Low, &text, &[], &[]);
}

fn on_examined(world: &mut World, entity: Entity, event: &mut Examined) {
    if !event.is_in_details_range {
        return;
    }
    let Some(name) = world
        .get::<Pinpointer>(entity)
        .and_then(|p| p.target_name.clone())
    else {
        return;
    };
    let text = loc(
        world,
        "examine-pinpointer-linked",
        &[("target", LocArg::from(name))],
    );
    event.push_markup(text, 0);
}

/// Электромагнит делает перенастраиваемым (`OnEmagged`).
fn on_emagged(world: &mut World, entity: Entity, event: &mut GotEmagged) {
    if !crate::emag::interaction_applies(world, entity, event) {
        return;
    }
    if world
        .get::<Pinpointer>(entity)
        .is_none_or(|p| p.can_retarget)
    {
        return;
    }
    event.handled = true;
    edit(world, entity, |p| p.can_retarget = true);
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Pinpointer>();
    world.register_net_serde::<Pinpointer>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<Pinpointer, AfterInteract>(on_after_interact);
    world.subscribe::<Pinpointer, Examined>(on_examined);
    world.subscribe::<Pinpointer, GotEmagged>(on_emagged);
    world.subscribe::<Pinpointer, ActivateInWorld>(|world, entity, event| {
        if event.handled || !event.complex {
            return;
        }
        toggle_pinpointer(world, entity);
        if world
            .get::<Pinpointer>(entity)
            .is_some_and(|p| !p.can_retarget)
        {
            locate_target(world, entity);
        }
        event.handled = true;
    });
    // После прибытия шаттла цели ищутся заново (`OnLocateTarget`).
    world.subscribe_broadcast::<crate::shuttles::ftl::FtlCompleted>(|world, _| {
        let mut all: Vec<(Entity, bool)> = world
            .query::<(Entity, &Pinpointer)>()
            .iter(world)
            .map(|(e, p)| (e, p.can_retarget))
            .collect();
        all.sort();
        for (entity, can_retarget) in all {
            if !can_retarget {
                locate_target(world, entity);
            }
        }
    });
    world.add_game_systems(Update, update);
}

#[cfg(test)]
mod tests;
