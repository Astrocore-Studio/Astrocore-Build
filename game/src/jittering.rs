//! Дрожь: старый статус-эффект «Jitter» с компонентом `Jittering` (амплитуда и частота);
//! клиент трясёт спрайт. Удар током, реагенты и аномалии вызывают дрожь. Образец —
//! `SharedJitteringSystem`, `JitteringComponent`, эффект `Jitter` SS14 @ 2f4a2aad.

use std::sync::Arc;
use std::time::Duration;

use astrocore_ecs::{EventWorldExt, RegistryWorldExt};
use astrocore_net::NetRegistryWorldExt;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::damage::Rejuvenate;
use crate::entity_effects::{EffectKind, EffectsWorldExt, flag, number};
use crate::status_effects::{StatusEffects, try_add_status_effect_with};

/// Ключ старого эффекта.
pub const JITTER_KEY: &str = "Jitter";
pub const MAX_AMPLITUDE: f32 = 300.0;
pub const MIN_AMPLITUDE: f32 = 1.0;
pub const MAX_FREQUENCY: f32 = 10.0;
pub const MIN_FREQUENCY: f32 = 1.0;

/// Дрожит (`JitteringComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Jittering {
    pub amplitude: f32,
    pub frequency: f32,
}

/// Задрожать (`DoJitter`): амплитуда и частота растут до заданных (или ставятся при
/// `force`).
pub fn do_jitter(
    world: &mut World,
    uid: Entity,
    time: Duration,
    refresh: bool,
    amplitude: f32,
    frequency: f32,
    force: bool,
) {
    if world.get::<StatusEffects>(uid).is_none() {
        return;
    }
    let amplitude = amplitude.clamp(MIN_AMPLITUDE, MAX_AMPLITUDE);
    let frequency = frequency.clamp(MIN_FREQUENCY, MAX_FREQUENCY);
    if !try_add_status_effect_with(world, uid, JITTER_KEY, time, refresh, "Jittering") {
        return;
    }
    if let Some(mut jittering) = world.get_mut::<Jittering>(uid) {
        if force || jittering.amplitude < amplitude {
            jittering.amplitude = amplitude;
        }
        if force || jittering.frequency < frequency {
            jittering.frequency = frequency;
        }
    }
}

/// Дрожать без срока (`AddJitter`).
pub fn add_jitter(world: &mut World, uid: Entity, amplitude: f32, frequency: f32) {
    world.entity_mut(uid).insert(Jittering {
        amplitude,
        frequency,
    });
}

/// Эффект реагента (`Jitter`).
#[derive(Debug)]
struct JitterEffect {
    amplitude: f32,
    frequency: f32,
    time: f32,
    refresh: bool,
}

impl EffectKind for JitterEffect {
    fn apply(&self, world: &mut World, target: Entity, scale: f32, _: Option<Entity>) {
        let time = Duration::from_secs_f32((self.time * scale).max(0.0));
        do_jitter(
            world,
            target,
            time,
            self.refresh,
            self.amplitude,
            self.frequency,
            false,
        );
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Jittering>();
    world.register_net_serde::<Jittering>();
    world.register_effect("Jitter", |node| {
        Some(Arc::new(JitterEffect {
            amplitude: number(node, "amplitude").unwrap_or(10.0),
            frequency: number(node, "frequency").unwrap_or(4.0),
            time: number(node, "time").unwrap_or(2.0),
            refresh: flag(node, "refresh").unwrap_or(true),
        }))
    });
    if !side.is_server() {
        return;
    }
    world.subscribe::<Jittering, Rejuvenate>(|world, uid, _| {
        world.entity_mut(uid).remove::<Jittering>();
    });
}
