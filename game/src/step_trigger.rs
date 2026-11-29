//! Шаги-триггеры: твёрдое тело, коснувшееся датчика (лужа, кожура, мина), отслеживается, и
//! когда оно идёт быстрее нужного и перекрывает датчик на достаточную долю, срабатывает
//! «наступили» (или «сошли» — по умолчанию) один раз до схода. Летящие и невесомые не
//! срабатывают, если датчик их не ловит; закреплённое на тайле из чёрного списка его гасит;
//! защищающая обувь отменяет «предотвратимые» датчики. Образец — `StepTriggerSystem`,
//! `StepTriggerComponent`, `StepTriggerImmuneSystem`, `PreventableStepTriggerComponent`,
//! `ProtectedFromStepTriggersComponent` SS14 @ 2f4a2aad.

use std::collections::BTreeSet;

use astrocore_ecs::{EventWorldExt, GameWorldExt, LifecycleWorldExt, RegistryWorldExt, Update};
use astrocore_map::{MapGrid, MapWorldExt, Transform, TransformWorldExt};

use astrocore_math::Box2;
use astrocore_physics::{BodyStatus, EndCollide, Fixtures, Physics, Pose, StartCollide};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::examine::{Examined, loc};
use crate::inventory::{Inventory, InventoryWorldExt, SlotFlags};
use crate::whitelist::EntityWhitelist;

fn yes() -> bool {
    true
}
fn ratio() -> f32 {
    0.3
}
fn speed() -> f32 {
    3.5
}
fn feet() -> SlotFlags {
    SlotFlags(1 << 14)
}

/// Датчик шагов (`StepTriggerComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StepTrigger {
    #[serde(skip)]
    pub colliding: BTreeSet<Entity>,
    #[serde(skip)]
    pub currently_stepped_on: BTreeSet<Entity>,
    #[serde(default = "yes")]
    pub active: bool,
    #[serde(default = "ratio")]
    pub intersect_ratio: f32,
    #[serde(default = "speed")]
    pub required_triggered_speed: f32,
    #[serde(default)]
    pub blacklist: Option<EntityWhitelist>,
    #[serde(default)]
    pub ignore_weightless: bool,
    #[serde(default)]
    pub step_on: bool,
}

/// Кого-то отслеживает (`StepTriggerActiveComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq)]
pub struct StepTriggerActive;

/// Срабатывает только без защищающей обуви (`PreventableStepTriggerComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct PreventableStepTrigger;

/// Защищает от предотвратимых датчиков (`ProtectedFromStepTriggersComponent`).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ProtectedFromStepTriggers {
    #[serde(default = "feet")]
    pub slots: SlotFlags,
}

/// Можно ли сработать (`StepTriggerAttemptEvent`): кто-то должен разрешить. На датчике.
#[derive(Debug, Clone, Copy)]
pub struct StepTriggerAttempt {
    pub source: Entity,
    pub tripper: Entity,
    pub continues: bool,
    pub cancelled: bool,
}

/// Наступили (`StepTriggeredOnEvent`). На датчике.
#[derive(Debug, Clone, Copy)]
pub struct StepTriggeredOn {
    pub source: Entity,
    pub tripper: Entity,
}

/// Сошли — или наступили у датчика без `stepOn` (`StepTriggeredOffEvent`). На датчике.
#[derive(Debug, Clone, Copy)]
pub struct StepTriggeredOff {
    pub source: Entity,
    pub tripper: Entity,
}

/// Рамка фикстур сущности в осях родителя (`GetAABBNoContainer`).
pub fn local_aabb(world: &World, entity: Entity) -> Option<Box2> {
    let transform = world.get::<Transform>(entity)?;
    let pose = Pose {
        position: transform.local_position(),
        rotation: transform.local_rotation(),
    };
    world
        .get::<Fixtures>(entity)?
        .fixtures
        .values()
        .map(|f| f.shape.at(&pose).aabb())
        .reduce(|a, b| a.union(&b))
        .or_else(|| Some(Box2::centered(pose.position, astrocore_math::Vec2::ZERO)))
}

fn area(b: &Box2) -> f32 {
    let size = b.size();
    size.x.max(0.0) * size.y.max(0.0)
}

/// Площадь пересечения рамок.
fn intersection_area(a: &Box2, b: &Box2) -> f32 {
    let w = a.max().x.min(b.max().x) - a.min().x.max(b.min().x);
    let h = a.max().y.min(b.max().y) - a.min().y.max(b.min().y);
    w.max(0.0) * h.max(0.0)
}

/// Может ли сработать (`CanTrigger`).
fn can_trigger(world: &mut World, uid: Entity, other: Entity) -> bool {
    let Some(component) = world.get::<StepTrigger>(uid) else {
        return false;
    };
    if !component.active || component.currently_stepped_on.contains(&other) {
        return false;
    }
    if !component.ignore_weightless
        && let Some(physics) = world.get::<Physics>(other)
        && (physics.body_status == BodyStatus::InAir || crate::gravity::is_weightless(world, other))
    {
        return false;
    }
    let mut attempt = StepTriggerAttempt {
        source: uid,
        tripper: other,
        continues: false,
        cancelled: false,
    };
    world.raise(uid, &mut attempt);
    attempt.continues && !attempt.cancelled
}

fn update_colliding(world: &mut World, uid: Entity, other: Entity) {
    let Some(velocity) = world.get::<Physics>(other).map(|p| p.linear_velocity) else {
        return;
    };
    let (Some(ours), Some(theirs)) = (local_aabb(world, uid), local_aabb(world, other)) else {
        return;
    };
    if !ours.intersects(&theirs) {
        if let Some(mut component) = world.get_mut::<StepTrigger>(uid) {
            component.currently_stepped_on.remove(&other);
        }
        return;
    }
    // Наибольшая доля перекрытия из двух рамок.
    let intersect = intersection_area(&ours, &theirs);
    let ratio = (intersect / area(&theirs)).max(intersect / area(&ours));
    let Some(component) = world.get::<StepTrigger>(uid).cloned() else {
        return;
    };
    if velocity.length() < component.required_triggered_speed
        || component.currently_stepped_on.contains(&other)
        || ratio < component.intersect_ratio
        || !can_trigger(world, uid, other)
    {
        return;
    }
    if component.step_on {
        world.raise(
            uid,
            &mut StepTriggeredOn {
                source: uid,
                tripper: other,
            },
        );
    } else {
        world.raise(
            uid,
            &mut StepTriggeredOff {
                source: uid,
                tripper: other,
            },
        );
    }
    if let Some(mut component) = world.get_mut::<StepTrigger>(uid) {
        component.currently_stepped_on.insert(other);
    }
}

/// Такт одного датчика: `true` — больше не отслеживает (`Update(uid, ...)`).
fn update_trigger(world: &mut World, uid: Entity) -> bool {
    let Some(component) = world.get::<StepTrigger>(uid).cloned() else {
        return true;
    };
    if !component.active || component.colliding.is_empty() {
        return true;
    }
    if let Some(blacklist) = &component.blacklist
        && let Some(transform) = world.get::<Transform>(uid).cloned()
        && let Some(grid) = transform.grid()
        && let Some(at) = world.map_coordinates(uid)
        && let Some(tile) = world.tile_at(at).filter(|t| t.grid == grid)
    {
        let anchored: Vec<Entity> = world
            .get::<MapGrid>(grid)
            .map(|g| g.anchored_at(tile.coord).to_vec())
            .unwrap_or_default();
        if anchored
            .into_iter()
            .any(|e| e != uid && blacklist.is_valid(world, e))
        {
            return false;
        }
    }
    for other in component.colliding {
        update_colliding(world, uid, other);
    }
    false
}

fn update(world: &mut World) {
    let active: Vec<Entity> = world
        .query_filtered::<Entity, (
            bevy_ecs::query::With<StepTriggerActive>,
            bevy_ecs::query::With<StepTrigger>,
        )>()
        .iter(world)
        .collect();
    for uid in active {
        if update_trigger(world, uid) && world.get_entity(uid).is_ok() {
            world.entity_mut(uid).remove::<StepTriggerActive>();
        }
    }
}

/// Включить или выключить (`SetActive`).
pub fn set_active(world: &mut World, uid: Entity, active: bool) {
    if let Some(mut component) = world.get_mut::<StepTrigger>(uid)
        && component.active != active
    {
        component.active = active;
    }
}

/// Нужная скорость (`SetRequiredTriggerSpeed`).
pub fn set_required_trigger_speed(world: &mut World, uid: Entity, speed: f32) {
    if let Some(mut component) = world.get_mut::<StepTrigger>(uid)
        && (component.required_triggered_speed - speed).abs() > f32::EPSILON
    {
        component.required_triggered_speed = speed;
    }
}

/// Доля перекрытия (`SetIntersectRatio`).
pub fn set_intersect_ratio(world: &mut World, uid: Entity, ratio: f32) {
    if let Some(mut component) = world.get_mut::<StepTrigger>(uid) {
        component.intersect_ratio = ratio;
    }
}

fn other_fixture_hard(world: &World, other: Entity, fixture: &str) -> bool {
    world
        .get::<Fixtures>(other)
        .and_then(|f| f.fixtures.get(fixture))
        .is_some_and(|f| f.hard)
}

/// Защищён ли (сам или надетым в своих слотах) (`TryGetInventoryEntity`).
fn is_protected(world: &World, tripper: Entity) -> bool {
    if world.get::<ProtectedFromStepTriggers>(tripper).is_some() {
        return true;
    }
    let Some(inventory) = world.get::<Inventory>(tripper) else {
        return false;
    };
    inventory.slots.iter().any(|slot| {
        world.slot_entity(tripper, &slot.name).is_some_and(|item| {
            world
                .get::<ProtectedFromStepTriggers>(item)
                .is_some_and(|p| p.slots.intersects(slot.slot_flags))
        })
    })
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<StepTrigger>();
    world.register_data_component::<PreventableStepTrigger>();
    world.register_data_component::<ProtectedFromStepTriggers>();
    world.subscribe::<PreventableStepTrigger, Examined>(|world, _, event| {
        event.push_markup(loc(world, "clothing-required-step-trigger-examine", &[]), 0);
    });
    if !side.is_server() {
        return;
    }
    world.subscribe::<StepTrigger, StartCollide>(|world, uid, event| {
        let other = event.other_entity;
        if !other_fixture_hard(world, other, &event.other_fixture) {
            return;
        }
        if !can_trigger(world, uid, other) {
            return;
        }
        world.ensure_comp::<StepTriggerActive>(uid);
        if let Some(mut component) = world.get_mut::<StepTrigger>(uid) {
            component.colliding.insert(other);
        }
    });
    world.subscribe::<StepTrigger, EndCollide>(|world, uid, event| {
        let other = event.other_entity;
        let Some(mut component) = world.get_mut::<StepTrigger>(uid) else {
            return;
        };
        if !component.colliding.remove(&other) {
            return;
        }
        component.currently_stepped_on.remove(&other);
        let (step_on, empty) = (component.step_on, component.colliding.is_empty());
        if step_on {
            world.raise(
                uid,
                &mut StepTriggeredOff {
                    source: uid,
                    tripper: other,
                },
            );
        }
        if empty && world.get_entity(uid).is_ok() {
            world.entity_mut(uid).remove::<StepTriggerActive>();
        }
    });
    world.subscribe::<PreventableStepTrigger, StepTriggerAttempt>(|world, _, event| {
        if is_protected(world, event.tripper) {
            event.cancelled = true;
        }
    });
    world.add_game_systems(Update, update);
}

#[cfg(test)]
mod tests;
