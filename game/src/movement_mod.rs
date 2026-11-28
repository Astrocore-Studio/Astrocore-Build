//! Замедления и ускорения — статус-эффекты (`MovementModStatusEffect`): на время эффекта
//! скорость цели умножается на его множители. Выносливость, электрошокер, вспышка, рвота и
//! реагенты ставят свои эффекты-сущности. Образец — `MovementModStatusSystem`,
//! `MovementModStatusEffectComponent` SS14 @ 2f4a2aad.
//!
//! Нет пока эффекта трения (`FrictionStatusEffect`): множители трения движения — вместе с
//! подскальзыванием (7.4).

use std::time::Duration;

use astrocore_ecs::{EventWorldExt, RegistryWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::entity_effects::{EffectKind, EffectsWorldExt, number, text};
use crate::movement_speed::{RefreshMovementSpeedModifiers, refresh_movement_speed_modifiers};
use crate::status_effect::{
    StatusEffectApplied, StatusEffectRelayed, StatusEffectRemoved, relay_event,
    try_add_status_effect_duration, try_update_status_effect_duration,
};
use crate::status_effects::{MetabolismType, optional_seconds};

pub const REAGENT_SPEED: &str = "ReagentSpeedStatusEffect";
pub const VOMITING_SLOWDOWN: &str = "VomitingSlowdownStatusEffect";
pub const TASER_SLOWDOWN: &str = "TaserSlowdownStatusEffect";
pub const FLASH_SLOWDOWN: &str = "FlashSlowdownStatusEffect";

fn half() -> f32 {
    0.5
}

/// Множители скорости эффекта (`MovementModStatusEffectComponent`).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MovementModStatusEffect {
    #[serde(default = "half")]
    pub sprint_speed_modifier: f32,
    #[serde(default = "half")]
    pub walk_speed_modifier: f32,
}

/// Задать множители эффекта и пересчитать скорость (`TryUpdateMovementStatus`).
pub fn try_update_movement_status(
    world: &mut World,
    uid: Entity,
    status: Entity,
    walk: f32,
    sprint: f32,
) -> bool {
    let Some(mut component) = world.get_mut::<MovementModStatusEffect>(status) else {
        return false;
    };
    component.walk_speed_modifier = walk;
    component.sprint_speed_modifier = sprint;
    refresh_movement_speed_modifiers(world, uid);
    true
}

/// Добавить время эффекта и задать множители (`TryAddMovementSpeedModDuration`).
pub fn try_add_movement_speed_mod_duration(
    world: &mut World,
    uid: Entity,
    effect: &str,
    duration: Duration,
    walk: f32,
    sprint: f32,
    delay: Option<Duration>,
) -> bool {
    try_add_status_effect_duration(world, uid, effect, duration, delay)
        .is_some_and(|status| try_update_movement_status(world, uid, status, walk, sprint))
}

/// Продлить эффект и задать множители (`TryUpdateMovementSpeedModDuration`).
pub fn try_update_movement_speed_mod_duration(
    world: &mut World,
    uid: Entity,
    effect: &str,
    duration: Option<Duration>,
    walk: f32,
    sprint: f32,
) -> bool {
    try_update_status_effect_duration(world, uid, effect, duration, None)
        .is_some_and(|status| try_update_movement_status(world, uid, status, walk, sprint))
}

/// Эффект реагента: скорость (`MovementSpeedModifier`).
#[derive(Debug)]
struct MovementSpeedModifierEffect {
    walk: f32,
    sprint: f32,
    effect_proto: String,
    time: Option<Duration>,
    kind: MetabolismType,
    delay: Duration,
}

impl EffectKind for MovementSpeedModifierEffect {
    fn apply(&self, world: &mut World, target: Entity, scale: f32, _: Option<Entity>) {
        if world
            .get::<astrocore_movement::MovementSpeedModifier>(target)
            .is_none()
        {
            return;
        }
        let duration = self.time.map(|t| t.mul_f32(scale.max(0.0)));
        let proto = &self.effect_proto;
        // Как в SS14: множители бега и ходьбы переданы местами, отсрочка к продлению не
        // доходит.
        match self.kind {
            MetabolismType::Update => {
                try_update_movement_speed_mod_duration(
                    world,
                    target,
                    proto,
                    duration,
                    self.sprint,
                    self.walk,
                );
            }
            MetabolismType::Add => match duration {
                Some(duration) => {
                    try_add_movement_speed_mod_duration(
                        world,
                        target,
                        proto,
                        duration,
                        self.sprint,
                        self.walk,
                        Some(self.delay),
                    );
                }
                None => {
                    try_update_movement_speed_mod_duration(
                        world,
                        target,
                        proto,
                        None,
                        self.sprint,
                        self.walk,
                    );
                }
            },
            MetabolismType::Remove => {
                crate::status_effect::try_remove_time(world, target, proto, duration);
            }
            MetabolismType::Set => {
                crate::status_effect::try_set_status_effect_duration(
                    world,
                    target,
                    proto,
                    duration,
                    Some(self.delay),
                );
            }
        }
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_effect("MovementSpeedModifier", |node| {
        Some(std::sync::Arc::new(MovementSpeedModifierEffect {
            walk: number(node, "walkSpeedModifier").unwrap_or(1.0),
            sprint: number(node, "sprintSpeedModifier").unwrap_or(1.0),
            effect_proto: text(node, "effectProto").unwrap_or_else(|| REAGENT_SPEED.to_owned()),
            time: optional_seconds(node, "time", Some(2.0)),
            kind: MetabolismType::parse(node),
            delay: optional_seconds(node, "delay", Some(0.0)).unwrap_or_default(),
        }))
    });
    world.register_data_component::<MovementModStatusEffect>();
    if !side.is_server() {
        return;
    }
    relay_event::<RefreshMovementSpeedModifiers>(world);
    world.subscribe::<MovementModStatusEffect, StatusEffectApplied>(|world, _, event| {
        refresh_movement_speed_modifiers(world, event.target);
    });
    world.subscribe::<MovementModStatusEffect, StatusEffectRemoved>(|world, effect, event| {
        try_update_movement_status(world, event.target, effect, 1.0, 1.0);
    });
    world.subscribe::<MovementModStatusEffect, StatusEffectRelayed<RefreshMovementSpeedModifiers>>(
        |world, effect, event| {
            if let Some(component) = world.get::<MovementModStatusEffect>(effect) {
                event.args.modify_speed(
                    component.walk_speed_modifier,
                    component.sprint_speed_modifier,
                );
            }
        },
    );
}
