//! Опьянение: выпитое спиртное добавляет время статус-эффекту `StatusEffectDrunk` (на
//! «силу спиртного» × дозу; слабым на алкоголь — вчетверо), его можно убавить или снять.
//! Образец — `SharedDrunkSystem`, `DrunkSystem` сервера, `DrunkStatusEffectComponent`,
//! `LightweightDrunkComponent`, эффект `Drunk` (`DrunkEntityEffectSystem`) SS14 @ 2f4a2aad.
//!
//! Покачивание экрана — `drunk_view.rs`. Нет пока: заплетающейся речи (`SlurredAccent`) и
//! неуклюжести пьяного (`StatusEffectClumsyDrunk`) — вместе с акцентами и неуклюжестью.

use std::sync::Arc;
use std::time::Duration;

use astrocore_ecs::{EventWorldExt, RegistryWorldExt};
use astrocore_net::NetRegistryWorldExt;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::entity_effects::{EffectKind, EffectsWorldExt};

/// Статус-эффект опьянения (`SharedDrunkSystem.Drunk`).
pub const DRUNK: &str = "StatusEffectDrunk";

/// Эффект-сущность, которая пьянит (`DrunkStatusEffectComponent`): по ней клиент качает экран.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct DrunkStatusEffect;

fn four() -> f32 {
    4.0
}

/// Слабый на алкоголь (`LightweightDrunkComponent`, черта «лёгкий вес»).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LightweightDrunk {
    #[serde(default = "four")]
    pub booze_strength_multiplier: f32,
}

/// Перед опьянением (`DrunkEvent`): длительность можно изменить. На пьющем.
#[derive(Debug, Clone, Copy)]
pub struct DrunkEvent {
    pub duration: Duration,
}

/// Опьянить (`TryApplyDrunkenness`).
pub fn try_apply_drunkenness(world: &mut World, uid: Entity, booze_power: Duration) {
    let mut event = DrunkEvent {
        duration: booze_power,
    };
    world.raise(uid, &mut event);
    crate::status_effect::try_add_status_effect_duration(world, uid, DRUNK, event.duration, None);
}

/// Протрезветь совсем (`TryRemoveDrunkenness`).
pub fn try_remove_drunkenness(world: &mut World, uid: Entity) {
    crate::status_effect::try_remove_status_effect(world, uid, DRUNK);
}

/// Протрезветь на время (`TryRemoveDrunkennessTime`).
pub fn try_remove_drunkenness_time(world: &mut World, uid: Entity, booze_power: Duration) {
    crate::status_effect::try_remove_time(world, uid, DRUNK, Some(booze_power));
}

/// Эффект реагента `Drunk`: сила спиртного × доза.
#[derive(Debug)]
struct Drunk {
    booze_power: Duration,
}

impl EffectKind for Drunk {
    fn apply(&self, world: &mut World, target: Entity, scale: f32, _: Option<Entity>) {
        let power = self.booze_power.mul_f32(scale.max(0.0));
        try_apply_drunkenness(world, target, power);
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<DrunkStatusEffect>();
    world.register_net_serde::<DrunkStatusEffect>();
    world.register_data_component::<LightweightDrunk>();
    world.register_effect("Drunk", |node| {
        Some(Arc::new(Drunk {
            booze_power: crate::status_effects::seconds_field(node, "boozePower", 3.0),
        }))
    });
    if !side.is_server() {
        return;
    }
    world.subscribe::<LightweightDrunk, DrunkEvent>(|world, entity, event| {
        let multiplier = world
            .get::<LightweightDrunk>(entity)
            .map_or(1.0, |l| l.booze_strength_multiplier);
        event.duration = event.duration.mul_f32(multiplier.max(0.0));
    });
}

#[cfg(test)]
mod tests;
