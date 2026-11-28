//! Электромагнитный импульс: всё в радиусе получает импульс — батареи теряют заряд, лампы
//! перегорают, гарнитуры глохнут на время (выключенное ЭМИ не принимает и не передаёт по
//! радио); сопротивление ослабляет силу и время, нулевая сила — отменяет. Импульс по спуску
//! (ЭМИ-граната) и эффект реакции `Emp`. Образец — `SharedEmpSystem`, `EmpSystem` сервера,
//! `EmpEntityEffectSystem`, `EmpOnTriggerSystem`, `EmpDisabledComponent`,
//! `EmpResistanceComponent`, обработчики `EmpPulseEvent` (`SharedBatterySystem`,
//! `SharedPoweredLightSystem`, `SharedHeadsetSystem`) SS14 @ 2f4a2aad.
//!
//! Нет пока: отключения ЭМИ рубильника АПЦ, камер, датчиков костюмов, зарядников,
//! самозарядки обойм, хамелеона и вывесок — вместе с этими системами.

use std::time::Duration;

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{EventWorldExt, GameTime, GameWorldExt, RegistryWorldExt, Update};
use astrocore_map::{MapCoordinates, SpawnWorldExt, TransformWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::damage::Rejuvenate;
use crate::examine::{Examined, loc};
use crate::power::Battery;
use crate::radio::{Headset, RadioReceiveAttempt, RadioSendAttempt};
use crate::trigger::{EffectKeys, Trigger};

/// Вспышка импульса (`EmpPulseEffectPrototype`).
pub const EMP_PULSE_EFFECT: &str = "EffectEmpPulse";
/// Искры на выключенном (`EmpDisabledEffectPrototype`).
pub const EMP_DISABLED_EFFECT: &str = "EffectEmpDisabled";

fn emp_sound() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Effects/Lightning/lightningbolt.ogg")
}
fn three() -> f64 {
    3.0
}
fn one() -> f32 {
    1.0
}
fn sixty() -> f64 {
    60.0
}

/// Выключено ЭМИ до времени, с (`EmpDisabledComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmpDisabled {
    #[serde(default)]
    pub disabled_until: f64,
    #[serde(default = "three")]
    pub effect_cooldown: f64,
    #[serde(default)]
    pub target_time: f64,
}

/// Сопротивление ЭМИ (`EmpResistanceComponent`).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmpResistance {
    #[serde(default = "one")]
    pub strength_multiplier: f32,
    #[serde(default = "one")]
    pub duration_multiplier: f32,
}

/// ЭМИ по спуску (`EmpOnTriggerComponent`). Время — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmpOnTrigger {
    #[serde(flatten)]
    pub keys: EffectKeys,
    #[serde(default = "one")]
    pub range: f32,
    #[serde(default)]
    pub energy_consumption: f32,
    #[serde(default = "sixty")]
    pub disable_duration: f64,
}

/// Можно ли (`EmpAttemptEvent`). На сущности.
#[derive(Debug, Clone, Copy, Default)]
pub struct EmpAttempt {
    pub cancelled: bool,
}

/// Импульс (`EmpPulseEvent`). На сущности: задело ли, выключить ли.
#[derive(Debug, Clone, Copy)]
pub struct EmpPulse {
    pub energy_consumption: f32,
    pub affected: bool,
    pub disabled: bool,
    pub duration: Duration,
    pub user: Option<Entity>,
}

/// Выключение кончилось (`EmpDisabledRemovedEvent`). На сущности.
#[derive(Debug, Clone, Copy, Default)]
pub struct EmpDisabledRemoved;

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

/// Импульс в точке (`EmpPulse`).
pub fn emp_pulse(
    world: &mut World,
    at: MapCoordinates,
    range: f32,
    energy_consumption: f32,
    duration: Duration,
    user: Option<Entity>,
) {
    for uid in crate::singularity::entities_in_range_at(world, at, range, None) {
        try_emp_effects(world, uid, energy_consumption, duration, user);
    }
    let _ = world.spawn_on_map(EMP_PULSE_EFFECT, at);
    world.play_at(&emp_sound(), at, None);
}

/// Импульс сущности с попыткой (`TryEmpEffects`).
pub fn try_emp_effects(
    world: &mut World,
    uid: Entity,
    energy_consumption: f32,
    duration: Duration,
    user: Option<Entity>,
) -> bool {
    let mut attempt = EmpAttempt::default();
    world.raise(uid, &mut attempt);
    if attempt.cancelled {
        return false;
    }
    do_emp_effects(world, uid, energy_consumption, duration, user)
}

/// Импульс сущности (`DoEmpEffects`).
pub fn do_emp_effects(
    world: &mut World,
    uid: Entity,
    energy_consumption: f32,
    duration: Duration,
    user: Option<Entity>,
) -> bool {
    let (strength, length) = world.get::<EmpResistance>(uid).map_or((1.0, 1.0), |r| {
        (r.strength_multiplier, r.duration_multiplier)
    });
    let duration = duration.mul_f32(length.max(0.0));
    let mut event = EmpPulse {
        energy_consumption: energy_consumption * strength,
        affected: false,
        disabled: false,
        duration,
        user,
    };
    world.raise(uid, &mut event);
    if event.affected
        && let Some(at) = world.coordinates(uid)
    {
        let _ = world.spawn_attached(EMP_DISABLED_EFFECT, at);
    }
    if !event.disabled {
        return event.affected;
    }
    let until = now(world) + duration.as_secs_f64();
    match world.get_mut::<EmpDisabled>(uid) {
        Some(mut disabled) => disabled.disabled_until = until,
        None => {
            world.entity_mut(uid).insert(EmpDisabled {
                disabled_until: until,
                effect_cooldown: three(),
                target_time: 0.0,
            });
        }
    }
    event.affected
}

fn remove_disabled(world: &mut World, uid: Entity) {
    if world.get::<EmpDisabled>(uid).is_some() {
        world.entity_mut(uid).remove::<EmpDisabled>();
        world.raise(uid, &mut EmpDisabledRemoved);
    }
}

/// Эффект реакции (`Emp`): радиус от объёма.
#[derive(Debug)]
struct EmpEffect {
    range_modifier: f32,
    max_range: f32,
    energy_consumption: f32,
    duration: Duration,
}

impl crate::entity_effects::EffectKind for EmpEffect {
    fn apply(&self, world: &mut World, target: Entity, scale: f32, _: Option<Entity>) {
        let range = (self.range_modifier * scale).min(self.max_range);
        if let Some(at) = world.map_coordinates(target) {
            emp_pulse(
                world,
                at,
                range,
                self.energy_consumption,
                self.duration,
                None,
            );
        }
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<EmpDisabled>();
    world.register_data_component::<EmpResistance>();
    world.register_data_component::<EmpOnTrigger>();
    crate::entity_effects::EffectsWorldExt::register_effect(world, "Emp", |node| {
        use crate::entity_effects::number;
        Some(std::sync::Arc::new(EmpEffect {
            range_modifier: number(node, "rangeModifier").unwrap_or(0.5),
            max_range: number(node, "maxRange").unwrap_or(10.0),
            energy_consumption: number(node, "energyConsumption").unwrap_or(12500.0),
            duration: Duration::from_secs_f32(number(node, "duration").unwrap_or(15.0).max(0.0)),
        }))
    });
    world.subscribe::<EmpDisabled, Examined>(|world, _, event| {
        event.push_markup(loc(world, "emp-disabled-comp-on-examine", &[]), 0);
    });
    if !side.is_server() {
        return;
    }
    world.subscribe::<EmpDisabled, Rejuvenate>(|world, uid, _| remove_disabled(world, uid));
    world.subscribe::<EmpResistance, EmpAttempt>(|world, uid, event| {
        // Только нулевая сила отменяет: время можно ослабить, а заряд всё равно уйдёт.
        if world
            .get::<EmpResistance>(uid)
            .is_some_and(|r| r.strength_multiplier <= 0.0)
        {
            event.cancelled = true;
        }
    });
    world.subscribe::<Battery, EmpPulse>(|world, uid, event| {
        event.affected = true;
        crate::battery::use_charge(world, uid, event.energy_consumption);
    });
    world.subscribe::<crate::lights::PoweredLight, EmpPulse>(|world, uid, event| {
        if crate::lights::try_destroy_bulb(world, uid) {
            event.affected = true;
        }
    });
    world.subscribe::<Headset, EmpPulse>(|world, uid, event| {
        if world.get::<Headset>(uid).is_some_and(|h| h.enabled) {
            event.affected = true;
            event.disabled = true;
        }
    });
    world.subscribe::<EmpDisabled, RadioSendAttempt>(|_, _, event| {
        event.cancelled = true;
    });
    world.subscribe::<EmpDisabled, RadioReceiveAttempt>(|_, _, event| {
        event.cancelled = true;
    });
    world.subscribe::<EmpOnTrigger, Trigger>(|world, uid, event| {
        let Some(component) = world.get::<EmpOnTrigger>(uid).cloned() else {
            return;
        };
        let Some(target) = component.keys.target(uid, event) else {
            return;
        };
        let Some(at) = world.map_coordinates(target) else {
            return;
        };
        let user = event.user;
        emp_pulse(
            world,
            at,
            component.range,
            component.energy_consumption,
            Duration::from_secs_f64(component.disable_duration.max(0.0)),
            user,
        );
        event.handled = true;
    });
    world.add_game_systems(Update, |world: &mut World| {
        let time = now(world);
        let done: Vec<Entity> = world
            .query::<(Entity, &EmpDisabled)>()
            .iter(world)
            .filter(|(_, d)| time >= d.disabled_until)
            .map(|(e, _)| e)
            .collect();
        for uid in done {
            remove_disabled(world, uid);
        }
    });
}

#[cfg(test)]
mod tests;
