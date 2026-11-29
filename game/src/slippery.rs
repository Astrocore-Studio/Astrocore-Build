//! Скольжение: скользкое (кожура, мыло, лужа) — датчик шагов; наступивший достаточно быстро
//! поскальзывается: скорость умножается, его оглушает и сбивает с ног, бьёт по выносливости,
//! на время снижает трение, звучит звук; лежащего — только суперскользкое. Нескользящая обувь
//! отменяет, «замедляющая» обувь замедляет над скользким; брошенное не сбивает. Поскользнувшийся
//! на скользком, что меняет скольжение, едет по нему с его трением, пока не встанет или не
//! сойдёт. Образец — `SlipperySystem`, `SlipperyComponent`, `SlipperyEffectEntry`,
//! `NoSlipComponent`, `SlowedOverSlipperyComponent`, `SlidingSystem`, `SlidingComponent` SS14 @
//! 2f4a2aad.
//!
//! Как в SS14: событие «уронить из рук» поднимается на самом скользком, а не на упавшем.
//! Нет пока: толчка при броске и выстреле поскользнувшегося (`ThrowerImpulseEvent`,
//! `ShooterImpulseEvent`).

use std::time::Duration;

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{ComponentInit, EventWorldExt, LifecycleWorldExt, RegistryWorldExt};
use astrocore_map::ContainerWorldExt;
use astrocore_physics::{Broadphase, EndCollide, Physics, PhysicsWorldExt, StartCollide};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::inventory::{Inventory, InventoryWorldExt, SlotFlags};
use crate::movement_speed::{RefreshFrictionModifiers, refresh_friction_modifiers};
use crate::step_trigger::{StepTriggerAttempt, StepTriggeredOff};
use crate::stun::{KnockedDown, STUN_ID};

fn slip_sound() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Effects/slip.ogg")
}
fn half() -> f64 {
    0.5
}
fn knockdown() -> f64 {
    1.5
}
fn twenty_five() -> f32 {
    25.0
}
fn yes() -> bool {
    true
}
fn launch() -> f32 {
    1.5
}
fn required_speed() -> f32 {
    3.5
}
fn half_f32() -> f32 {
    0.5
}
fn one() -> f32 {
    1.0
}

/// Как скользит (`SlipperyEffectEntry`). Время — секунды.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SlipperyEffectEntry {
    #[serde(default = "half", deserialize_with = "crate::signal_timer::seconds")]
    pub stun_time: f64,
    #[serde(
        default = "knockdown",
        deserialize_with = "crate::signal_timer::seconds"
    )]
    pub knockdown_time: f64,
    #[serde(default = "yes")]
    pub auto_stand: bool,
    #[serde(default = "launch")]
    pub launch_forwards_multiplier: f32,
    #[serde(default = "required_speed")]
    pub required_slip_speed: f32,
    #[serde(default)]
    pub super_slippery: bool,
    #[serde(default = "half_f32")]
    pub slip_friction: f32,
}

impl Default for SlipperyEffectEntry {
    fn default() -> Self {
        Self {
            stun_time: half(),
            knockdown_time: knockdown(),
            auto_stand: true,
            launch_forwards_multiplier: launch(),
            required_slip_speed: required_speed(),
            super_slippery: false,
            slip_friction: half_f32(),
        }
    }
}

/// Скользкое (`SlipperyComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Slippery {
    #[serde(default = "slip_sound")]
    pub slip_sound: SoundSpecifier,
    #[serde(default)]
    pub affects_sliding: bool,
    #[serde(default = "half", deserialize_with = "crate::signal_timer::seconds")]
    pub friction_status_time: f64,
    #[serde(default = "twenty_five")]
    pub stamina_damage: f32,
    #[serde(default)]
    pub slip_data: SlipperyEffectEntry,
}

impl Default for Slippery {
    fn default() -> Self {
        Self {
            slip_sound: slip_sound(),
            affects_sliding: false,
            friction_status_time: half(),
            stamina_damage: twenty_five(),
            slip_data: SlipperyEffectEntry::default(),
        }
    }
}

/// Не поскальзывается (`NoSlipComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct NoSlip;

/// Замедляет над скользким (`SlowedOverSlipperyComponent`).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SlowedOverSlippery {
    #[serde(default = "one")]
    pub slowdown_modifier: f32,
}

/// Едет по скользкому (`SlidingComponent`).
#[derive(Component, Debug, Clone, PartialEq, Default)]
pub struct Sliding {
    pub friction_modifier: f32,
}

/// Можно ли поскользнуться (`SlipAttemptEvent`). На теле, затем на обуви.
#[derive(Debug, Clone, Copy)]
pub struct SlipAttempt {
    pub no_slip: bool,
    pub slow_over_slippery: bool,
    pub slip_causing_entity: Option<Entity>,
}

/// Может ли сбить (`SlipCausingAttemptEvent`). На скользком.
#[derive(Debug, Clone, Copy, Default)]
pub struct SlipCausingAttempt {
    pub cancelled: bool,
}

/// Поскользнулись (`SlipEvent`). На скользком.
#[derive(Debug, Clone, Copy)]
pub struct Slip {
    pub slipped: Entity,
}

/// Замедление над скользким (`GetSlowedOverSlipperyModifierEvent`). На теле, затем на одежде.
#[derive(Debug, Clone, Copy)]
pub struct GetSlowedOverSlipperyModifier {
    pub slowdown_modifier: f32,
}

/// Поднять событие на теле и на надетом в слотах `slots`.
fn raise_relayed<E: Send + Sync + 'static>(
    world: &mut World,
    uid: Entity,
    event: &mut E,
    slots: SlotFlags,
) {
    world.raise(uid, event);
    let items: Vec<Entity> = world
        .get::<Inventory>(uid)
        .map(|inventory| {
            inventory
                .slots
                .iter()
                .filter(|slot| slot.slot_flags.intersects(slots))
                .map(|slot| slot.name.clone())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
        .into_iter()
        .filter_map(|slot| world.slot_entity(uid, &slot))
        .collect();
    for item in items {
        world.raise(item, event);
    }
}

/// Замедление над скользким у тела (`GetSlowedOverSlipperyModifierEvent`, кроме карманов).
pub fn slowed_over_slippery_modifier(world: &mut World, uid: Entity) -> f32 {
    let mut event = GetSlowedOverSlipperyModifier {
        slowdown_modifier: 1.0,
    };
    raise_relayed(world, uid, &mut event, SlotFlags(!SlotFlags::POCKET.0));
    event.slowdown_modifier
}

/// Может ли поскользнуть (`CanSlip`).
fn can_slip(world: &mut World, uid: Entity, to_slip: Entity) -> bool {
    world.containing_container(uid).is_none()
        && crate::status_effect::can_add_status_effect(world, to_slip, STUN_ID)
}

/// Поскользнуть (`TrySlip`).
pub fn try_slip(world: &mut World, uid: Entity, other: Entity, requires_contact: bool) {
    let Some(component) = world.get::<Slippery>(uid).cloned() else {
        return;
    };
    let knocked_down = world.get::<KnockedDown>(other).is_some();
    if knocked_down && !component.slip_data.super_slippery {
        return;
    }
    let mut attempt = SlipAttempt {
        no_slip: false,
        slow_over_slippery: false,
        slip_causing_entity: Some(uid),
    };
    raise_relayed(world, other, &mut attempt, SlotFlags(1 << 14));
    if attempt.slow_over_slippery {
        crate::speed_modifier_contacts::add_modified_entity(world, other);
    }
    if attempt.no_slip {
        return;
    }
    let mut causing = SlipCausingAttempt::default();
    world.raise(uid, &mut causing);
    if causing.cancelled {
        return;
    }
    world.raise(uid, &mut Slip { slipped: other });
    if let Some(velocity) = world.get::<Physics>(other).map(|p| p.linear_velocity)
        && world.get::<Sliding>(other).is_none()
    {
        world.set_linear_velocity(
            other,
            velocity * component.slip_data.launch_forwards_multiplier,
        );
        if component.affects_sliding && requires_contact {
            ensure_sliding(world, other);
        }
    }
    // Лежащего не оглушает и звука нет.
    if !knocked_down {
        world.raise(uid, &mut crate::standing::DropHandItems);
        crate::stun::try_update_stun_duration(
            world,
            other,
            Some(Duration::from_secs_f64(
                component.slip_data.stun_time.max(0.0),
            )),
            false,
        );
        if (component.slip_data.slip_friction - 1.0).abs() > f32::EPSILON {
            let friction = component.slip_data.slip_friction;
            crate::movement_mod::try_update_friction_mod_duration(
                world,
                other,
                Duration::from_secs_f64(component.friction_status_time.max(0.0)),
                friction,
                friction,
            );
        }
        crate::stamina::take_stamina_damage(
            world,
            other,
            component.stamina_damage,
            None,
            None,
            true,
            None,
            false,
        );
        world.play_entity(&component.slip_sound, other, None);
    }
    crate::stun::try_knockdown(
        world,
        other,
        Some(Duration::from_secs_f64(
            component.slip_data.knockdown_time.max(0.0),
        )),
        true,
        true,
        true,
        true,
    );
    let text = format!(
        "{} slipped on collision with {}",
        astrocore_loc::EntityNameWorldExt::entity_name(world, other),
        astrocore_loc::EntityNameWorldExt::entity_name(world, uid)
    );
    add_admin_log(world, LogType::Slip, LogImpact::Low, &text, &[], &[]);
}

// Скольжение по инерции (`SlidingSystem`).

fn ensure_sliding(world: &mut World, uid: Entity) {
    if world.get::<Sliding>(uid).is_none() {
        world.add_comp(
            uid,
            Sliding {
                friction_modifier: 1.0,
            },
        );
    }
}

/// Среднее трение касающегося скользкого (`CalculateSlidingModifier`).
fn calculate_sliding_modifier(world: &mut World, uid: Entity, ignore: Option<Entity>) -> bool {
    if world.get::<Physics>(uid).is_none() {
        return false;
    }
    let contacting = world
        .get_resource::<Broadphase>()
        .map(|b| b.contacting_entities(uid))
        .unwrap_or_default();
    let (mut friction, mut count) = (0.0, 0);
    for other in contacting {
        if Some(other) == ignore {
            continue;
        }
        if let Some(slippery) = world.get::<Slippery>(other)
            && slippery.affects_sliding
        {
            friction += slippery.slip_data.slip_friction;
            count += 1;
        }
    }
    if count == 0 {
        return false;
    }
    if let Some(mut sliding) = world.get_mut::<Sliding>(uid) {
        sliding.friction_modifier = friction / count as f32;
    }
    true
}

fn remove_sliding(world: &mut World, uid: Entity) {
    if world.remove_comp::<Sliding>(uid) {
        // `OnComponentShutdown`: трение возвращается.
        refresh_friction_modifiers(world, uid);
    }
}

fn affects_sliding(world: &World, entity: Entity) -> bool {
    world
        .get::<Slippery>(entity)
        .is_some_and(|s| s.affects_sliding)
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Slippery>();
    world.register_data_component::<NoSlip>();
    world.register_data_component::<SlowedOverSlippery>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<Slippery, StepTriggerAttempt>(|world, uid, event| {
        let tripper = event.tripper;
        event.continues |= can_slip(world, uid, tripper);
    });
    world.subscribe::<Slippery, StepTriggeredOff>(|world, uid, event| {
        try_slip(world, uid, event.tripper, true);
    });
    world.subscribe::<NoSlip, SlipAttempt>(|_, _, event| event.no_slip = true);
    world.subscribe::<SlowedOverSlippery, SlipAttempt>(|_, _, event| {
        event.slow_over_slippery = true;
    });
    world.subscribe::<crate::throwing::ThrownItem, SlipCausingAttempt>(|_, _, event| {
        event.cancelled = true;
    });
    world.subscribe::<SlowedOverSlippery, GetSlowedOverSlipperyModifier>(|world, uid, event| {
        if let Some(component) = world.get::<SlowedOverSlippery>(uid) {
            event.slowdown_modifier *= component.slowdown_modifier;
        }
    });
    world.subscribe::<Slippery, EndCollide>(|world, _, event| {
        let other = event.other_entity;
        if world
            .get::<crate::speed_modifier_contacts::SpeedModifiedByContact>(other)
            .is_some()
        {
            crate::speed_modifier_contacts::add_modified_entity(world, other);
        }
    });
    world.subscribe::<Sliding, ComponentInit>(|world, uid, _| {
        if calculate_sliding_modifier(world, uid, None) {
            refresh_friction_modifiers(world, uid);
        }
    });
    world.subscribe::<Sliding, crate::standing::Stood>(|world, uid, _| remove_sliding(world, uid));
    world.subscribe::<Sliding, StartCollide>(|world, uid, event| {
        if !affects_sliding(world, event.other_entity) {
            return;
        }
        calculate_sliding_modifier(world, uid, None);
        refresh_friction_modifiers(world, uid);
    });
    world.subscribe::<Sliding, EndCollide>(|world, uid, event| {
        let other = event.other_entity;
        if !affects_sliding(world, other) {
            return;
        }
        if !calculate_sliding_modifier(world, uid, Some(other)) {
            remove_sliding(world, uid);
            return;
        }
        refresh_friction_modifiers(world, uid);
    });
    world.subscribe::<Sliding, RefreshFrictionModifiers>(|world, uid, event| {
        if let Some(sliding) = world.get::<Sliding>(uid) {
            let modifier = sliding.friction_modifier;
            event.modify_friction(modifier, modifier);
            event.modify_acceleration(modifier);
        }
    });
}

#[cfg(test)]
mod tests;
