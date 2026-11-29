//! Множители скорости ходьбы, трения на полу (с вводом и без) и разгона: каждая система
//! вносит свой множитель в событие, итог записывается в `MovementSpeedModifier`. Образец —
//! `MovementSpeedModifierSystem.RefreshMovementSpeedModifiers`, `.RefreshFrictionModifiers`,
//! `RefreshMovementSpeedModifiersEvent`, `RefreshFrictionModifiersEvent` SS14 @ 2f4a2aad.
//!
//! В SS14 событие трения начинается с базового трения, здесь — с единицы: все подписчики
//! только умножают, а базовое трение и настройку `physics.tile_friction` применяет мувер.

use astrocore_ecs::EventWorldExt;
use astrocore_movement::MovementSpeedModifier;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

/// Сбор множителей скорости (`RefreshMovementSpeedModifiersEvent`). На сущности.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RefreshMovementSpeedModifiers {
    pub walk: f32,
    pub sprint: f32,
}

impl Default for RefreshMovementSpeedModifiers {
    fn default() -> Self {
        Self {
            walk: 1.0,
            sprint: 1.0,
        }
    }
}

impl RefreshMovementSpeedModifiers {
    /// Умножить скорость (`ModifySpeed`).
    pub fn modify_speed(&mut self, walk: f32, sprint: f32) {
        self.walk *= walk;
        self.sprint *= sprint;
    }
}

/// Пересчитать множители (`RefreshMovementSpeedModifiers`).
pub fn refresh_movement_speed_modifiers(world: &mut World, entity: Entity) {
    if world.get::<MovementSpeedModifier>(entity).is_none() {
        return;
    }
    let mut event = RefreshMovementSpeedModifiers::default();
    world.raise(entity, &mut event);
    if let Some(mut speed) = world.get_mut::<MovementSpeedModifier>(entity)
        && (speed.walk_speed_modifier != event.walk || speed.sprint_speed_modifier != event.sprint)
    {
        speed.walk_speed_modifier = event.walk;
        speed.sprint_speed_modifier = event.sprint;
    }
}

/// Сбор множителей трения и разгона (`RefreshFrictionModifiersEvent`). На сущности.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RefreshFrictionModifiers {
    pub friction: f32,
    pub friction_no_input: f32,
    pub acceleration: f32,
}

impl Default for RefreshFrictionModifiers {
    fn default() -> Self {
        Self {
            friction: 1.0,
            friction_no_input: 1.0,
            acceleration: 1.0,
        }
    }
}

impl RefreshFrictionModifiers {
    /// Умножить трение с вводом и без (`ModifyFriction`).
    pub fn modify_friction(&mut self, friction: f32, no_input: f32) {
        self.friction *= friction;
        self.friction_no_input *= no_input;
    }

    /// Умножить разгон (`ModifyAcceleration`).
    pub fn modify_acceleration(&mut self, acceleration: f32) {
        self.acceleration *= acceleration;
    }
}

/// Пересчитать трение и разгон (`RefreshFrictionModifiers`).
pub fn refresh_friction_modifiers(world: &mut World, entity: Entity) {
    if world.get::<MovementSpeedModifier>(entity).is_none() {
        return;
    }
    let mut event = RefreshFrictionModifiers::default();
    world.raise(entity, &mut event);
    if let Some(mut speed) = world.get_mut::<MovementSpeedModifier>(entity)
        && (speed.friction_modifier != event.friction
            || speed.friction_no_input_modifier != event.friction_no_input
            || speed.acceleration_modifier != event.acceleration)
    {
        speed.friction_modifier = event.friction;
        speed.friction_no_input_modifier = event.friction_no_input;
        speed.acceleration_modifier = event.acceleration;
    }
}
