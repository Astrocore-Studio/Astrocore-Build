//! Распылители: спрей, огнетушитель, опрыскиватель — щелчок выпускает облачка «пара» веером
//! к точке (не дальше дальности), каждое с долей порции раствора; в невесомости распылитель
//! толкает назад того, кто его держит, иначе — грид, на котором тот стоит прямо (импульс в
//! точке стоящего × `shuttle.grid_impulse_multiplier`); пауза использования, звук. Предохранитель огнетушителя
//! (включённый переключатель) не даёт распылять и заправлять. Надетый распылитель брызгает
//! глаголом вперёд. Образец — `SpraySystem` сервера, `SharedSpraySystem`, `SprayComponent`,
//! `SprayAttemptEvent`, `SpraySafetySystem`, `SpraySafetyComponent`, `EquipSprayComponent`
//! SS14 @ 2f4a2aad.
//!
//! Как в SS14: направление импульса — в осях карты, а точка — местное положение стоящего
//! на гриде.
//! Нет пока: действия «брызнуть» у надетого распылителя (`SprayLiquidEvent`) — только
//! глагол.

use astrocore_audio::{AudioParams, AudioWorldExt, SoundSpecifier};
use astrocore_console::{CVarDef, CVarFlags, ConfigWorldExt};
use astrocore_ecs::{EventWorldExt, RegistryWorldExt};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::{
    ContainerWorldExt, MapCoordinates, SpawnWorldExt, Transform, TransformWorldExt,
};
use astrocore_math::{Angle, Vec2};
use astrocore_physics::{Physics, PhysicsWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::examine::loc;
use crate::fixed_point::FixedPoint2;
use crate::interaction::{AfterInteract, UserActivateInWorld};
use crate::popups::{PopupType, PopupWorldExt};
use crate::solution_container as containers;
use crate::solution_transfer::{SolutionTransferAttempt, SolutionTransferred};
use crate::use_delay::{DEFAULT_ID, is_delayed, try_reset_delay};
use crate::verbs::{GetVerbs, Verb, VerbKind};

fn spray_solution() -> String {
    "spray".into()
}
fn ten() -> FixedPoint2 {
    FixedPoint2::new(10)
}
fn spray_distance() -> f32 {
    3.5
}
fn spray_velocity() -> f32 {
    3.5
}
fn vapor() -> String {
    "Vapor".into()
}
fn one() -> i32 {
    1
}
fn spread() -> f32 {
    90.0
}
fn pushback() -> f32 {
    5.0
}
fn empty_message() -> String {
    "spray-component-is-empty-message".into()
}
fn safety_popup() -> String {
    "fire-extinguisher-component-safety-on-message".into()
}
fn refill_sound() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Effects/refill.ogg")
}

/// Распылитель (`SprayComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Spray {
    #[serde(default = "spray_solution")]
    pub solution: String,
    #[serde(default = "ten")]
    pub transfer_amount: FixedPoint2,
    #[serde(default = "spray_distance")]
    pub spray_distance: f32,
    #[serde(default = "spray_velocity")]
    pub spray_velocity: f32,
    #[serde(default = "vapor")]
    pub sprayed_prototype: String,
    #[serde(default = "one")]
    pub vapor_amount: i32,
    /// Ширина веера, градусы.
    #[serde(default = "spread")]
    pub vapor_spread: f32,
    #[serde(default = "pushback")]
    pub pushback_amount: f32,
    pub spray_sound: SoundSpecifier,
    #[serde(default = "empty_message")]
    pub spray_empty_popup_message: String,
}

/// Предохранитель (`SpraySafetyComponent`): работает, пока переключатель включён.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpraySafety {
    #[serde(default = "safety_popup")]
    pub popup: String,
    #[serde(default = "refill_sound")]
    pub refill_sound: SoundSpecifier,
}

/// Распылитель, который брызгает надетым (`EquipSprayComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EquipSpray {
    #[serde(default)]
    pub verb_loc_id: Option<String>,
}

/// Перед распылением (`SprayAttemptEvent`).
#[derive(Debug, Clone)]
pub struct SprayAttempt {
    pub user: Option<Entity>,
    pub cancelled: bool,
    pub cancel_popup_message: Option<String>,
}

/// Вектор угла (`Angle.ToVec`).
fn angle_vec(angle: f32) -> Vec2 {
    Vec2::new(angle.cos(), angle.sin())
}

/// Множитель отдачи гриду: масса грида мала рядом с прочими (`GridImpulseMultiplier`).
pub const GRID_IMPULSE_MULTIPLIER: CVarDef<f32> = CVarDef::new(
    "shuttle.grid_impulse_multiplier",
    16.0,
    CVarFlags::SERVERONLY,
    "Во сколько раз усилить отдачу распылителя гриду, на котором стоят.",
);

/// Кого толкает отдача: внешний держатель распылителя или он сам.
fn thing_getting_pushed(world: &World, entity: Entity) -> Entity {
    let mut current = entity;
    while let Some(holder) = world.containing_container(current) {
        current = holder.owner;
    }
    current
}

/// Распылить вперёд (`Spray(entity, user)`): по повороту распылителя на всю дальность.
pub fn spray_forward(world: &mut World, entity: Entity, user: Option<Entity>) {
    let Some(distance) = world.get::<Spray>(entity).map(|s| s.spray_distance) else {
        return;
    };
    let Some(transform) = world.get::<astrocore_map::Transform>(entity) else {
        return;
    };
    let throwing = transform.local_rotation().to_world_vec() * distance;
    let Some(placement) = world.coordinates(entity) else {
        return;
    };
    let at = astrocore_map::EntityCoordinates {
        position: placement.position + throwing,
        ..placement
    };
    if let Some(target) = world.to_map_coordinates(at) {
        spray(world, entity, target, user);
    }
}

/// Распылить к точке карты (`Spray(entity, mapcoord, user)`).
pub fn spray(world: &mut World, entity: Entity, target: MapCoordinates, user: Option<Entity>) {
    let Some(component) = world.get::<Spray>(entity).cloned() else {
        return;
    };
    let Some(soln) = containers::try_get_solution(world, entity, &component.solution) else {
        return;
    };
    let mut attempt = SprayAttempt {
        user,
        cancelled: false,
        cancel_popup_message: None,
    };
    world.raise(entity, &mut attempt);
    if attempt.cancelled {
        if let (Some(message), Some(user)) = (attempt.cancel_popup_message, user) {
            world.popup_entity_for(&message, entity, user, PopupType::Small);
        }
        return;
    }
    if is_delayed(world, entity, DEFAULT_ID) {
        return;
    }
    let volume = containers::solution(world, soln).map_or(FixedPoint2::ZERO, |s| s.volume);
    if volume <= FixedPoint2::ZERO {
        if let Some(user) = user {
            let name = world.entity_arg(entity);
            let text = loc(
                world,
                &component.spray_empty_popup_message,
                &[("entity", LocArg::from(name))],
            );
            world.popup_entity_for(&text, entity, user, PopupType::Small);
        }
        return;
    }
    let Some(sprayer) = world.map_coordinates(entity) else {
        return;
    };
    let diff = target.position - sprayer.position;
    if diff == Vec2::ZERO || diff.is_nan() {
        return;
    }
    let diff_norm = diff.normalize();
    let diff_length = diff.length().min(component.spray_distance);
    let diff_angle = diff_norm.y.atan2(diff_norm.x);
    // Смещения появления облачков.
    let three_quarters = diff_norm * 0.75;
    let quarter = diff_norm * 0.25;
    let amount = (volume / component.transfer_amount)
        .int()
        .min(component.vapor_amount)
        .max(1);
    let spread = component.vapor_spread / amount as f32;
    let pushed = thing_getting_pushed(world, entity);
    for i in 0..amount {
        let rotation = diff_angle + (spread * i as f32).to_radians()
            - (spread * (amount - 1) as f32 / 2.0).to_radians();
        // Цель облачка, не дальше дальности.
        let mut cloud_target = MapCoordinates {
            position: sprayer.position
                + (diff_norm + angle_vec(rotation)).normalize() * diff_length
                + quarter,
            ..sprayer
        };
        let distance = (cloud_target.position - sprayer.position).length();
        if distance > component.spray_distance {
            cloud_target.position = sprayer.position + diff_norm * component.spray_distance;
        }
        let adjusted = component.transfer_amount / FixedPoint2::new(component.vapor_amount);
        let start = MapCoordinates {
            position: sprayer.position
                + if distance < 1.0 {
                    quarter
                } else {
                    three_quarters
                },
            ..sprayer
        };
        let Ok(cloud) = world.spawn_on_map(&component.sprayed_prototype, start) else {
            continue;
        };
        let parent_rotation = world
            .coordinates(cloud)
            .and_then(|c| world.world_transform(c.parent))
            .map_or(0.0, |t| t.rotation.0);
        let _ = world.set_local_rotation(cloud, Angle(rotation - parent_rotation));
        crate::vapor::try_add_solution(world, cloud, soln, adjusted);
        let impulse_direction = angle_vec(rotation);
        let time = diff_length / component.spray_velocity;
        crate::vapor::start(
            world,
            cloud,
            impulse_direction * diff_length,
            component.spray_velocity,
            cloud_target,
            time,
            user,
        );
        if world.get::<Physics>(pushed).is_none() {
            continue;
        }
        if crate::gravity::is_weightless(world, pushed) {
            // В невесомости отдача толкает держащего.
            world.apply_linear_impulse(pushed, -impulse_direction * component.pushback_amount);
        } else if let Some(transform) = world.get::<Transform>(pushed)
            && let Some(grid) = transform.grid()
            && world.parent(pushed) == Some(grid)
        {
            // Иначе — грид, на котором стоят: импульс в их точке толкает и вращает.
            let point = transform.local_position();
            let multiplier = world.cvar(&GRID_IMPULSE_MULTIPLIER);
            world.apply_linear_impulse_at(
                grid,
                -impulse_direction * multiplier * component.pushback_amount,
                point,
            );
        }
    }
    let mut sound = component.spray_sound.clone();
    let params = AudioParams {
        variation: Some(0.125),
        ..sound.params()
    };
    sound = sound.with_params(params);
    world.play_entity(&sound, entity, None);
    try_reset_delay(world, entity, false, DEFAULT_ID);
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Spray>();
    world.register_data_component::<SpraySafety>();
    world.register_data_component::<EquipSpray>();
    world.register_cvar(&GRID_IMPULSE_MULTIPLIER);
    if !side.is_server() {
        return;
    }
    world.subscribe::<Spray, AfterInteract>(|world, entity, event| {
        if event.handled {
            return;
        }
        event.handled = true;
        let (click, user) = (event.click, event.user);
        spray(world, entity, click, Some(user));
    });
    world.subscribe::<Spray, UserActivateInWorld>(|world, entity, event| {
        if event.handled {
            return;
        }
        event.handled = true;
        let user = event.user;
        if let Some(target) = world.map_coordinates(event.target) {
            spray(world, entity, target, Some(user));
        }
    });
    world.subscribe::<EquipSpray, GetVerbs>(|world, entity, event| {
        if event.kind != VerbKind::Equipment || !event.can_access || !event.can_interact {
            return;
        }
        let Some(key) = world
            .get::<EquipSpray>(entity)
            .and_then(|e| e.verb_loc_id.clone())
        else {
            return;
        };
        let user = event.user;
        let text = loc(world, &key, &[]);
        event
            .verbs
            .push(Verb::new(VerbKind::Equipment, text, move |world| {
                spray_forward(world, entity, Some(user));
            }));
    });
    // Предохранитель: не заправить и не распылить, пока выключен.
    world.subscribe::<SpraySafety, SolutionTransferAttempt>(|world, entity, event| {
        if entity == event.to && !crate::item_toggle::is_activated(world, entity) {
            let key = world
                .get::<SpraySafety>(entity)
                .map(|s| s.popup.clone())
                .unwrap_or_default();
            event.cancel_reason = Some(loc(world, &key, &[]));
        }
    });
    world.subscribe::<SpraySafety, SolutionTransferred>(|world, entity, _| {
        if let Some(sound) = world
            .get::<SpraySafety>(entity)
            .map(|s| s.refill_sound.clone())
        {
            world.play_entity(&sound, entity, None);
        }
    });
    world.subscribe::<SpraySafety, SprayAttempt>(|world, entity, event| {
        if crate::item_toggle::is_activated(world, entity) || event.cancelled {
            return;
        }
        event.cancelled = true;
        let key = world
            .get::<SpraySafety>(entity)
            .map(|s| s.popup.clone())
            .unwrap_or_default();
        event.cancel_popup_message = Some(loc(world, &key, &[]));
    });
}

#[cfg(test)]
mod tests;
