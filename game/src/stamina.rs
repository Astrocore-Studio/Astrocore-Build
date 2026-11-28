//! Выносливость: урон выносливости (дубинка, бросок, снаряд, толчок) копится до порога
//! (100) — тогда «стамина-крит»: паралич на 6 с; после крита выносливость восстанавливается
//! в 5 раз быстрее. Урон убывает по 3 в секунду через 3 с после последнего. Чем меньше
//! выносливости, тем медленнее ход (статус-эффект `StatusEffectStaminaLow`: 1, 0.7 и 0.5 на
//! долях 0, 0.6 и 0.8 порога). Значок «Выносливость» в 7 уровней. Образец —
//! `SharedStaminaSystem` (с `.Modifier` и `.Resistance`), компоненты `Stamina*`,
//! `ActiveStamina`, события `BeforeStaminaDamageEvent`, `RefreshStaminaCritThresholdEvent`,
//! `StaminaMeleeHitEvent`, `StaminaDamageOnHitAttemptEvent` SS14 @ 2f4a2aad.
//!
//! Нет пока: вспышки цвета при уроне (`ColorFlashEffect`), анимации усталости, урона
//! выносливости при застревании снаряда (`StaminaDamageOnEmbed`), толчка (`DisarmedEvent` — с
//! обезоруживанием, 7.3б), осмотра
//! брони (`ArmorExamineEvent`).

use std::collections::BTreeMap;
use std::time::Duration;

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_console::{CVarDef, CVarFlags, ConfigWorldExt};
use astrocore_ecs::{
    ComponentStartup, EventWorldExt, GameTime, GameWorldExt, RegistryWorldExt, Update,
};
use astrocore_net::NetRegistryWorldExt;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::combat::MeleeHit;
use crate::damage::Rejuvenate;
use crate::movement_mod::try_update_movement_status;
use crate::projectiles::ProjectileHit;
use crate::status_effect::{
    StatusEffectApplied, StatusEffectRelayed, StatusEffectRemoved, relay_event,
    try_remove_status_effect, try_set_status_effect_duration,
};
use crate::throwing::ThrowDoHit;

/// Эффект замедления от усталости (`StaminaLow`).
pub const STAMINA_LOW: &str = "StatusEffectStaminaLow";
/// Запас после конца паралича, прежде чем выносливость пойдёт вверх (`StamCritBufferTime`).
pub const STAM_CRIT_BUFFER: Duration = Duration::from_secs(3);

/// Общий множитель урона выносливости (`playtest.stamina_damage_modifier`).
pub const STAMINA_DAMAGE_MODIFIER: CVarDef<f32> = CVarDef::new(
    "playtest.stamina_damage_modifier",
    1.0,
    CVarFlags::SERVER.union(CVarFlags::REPLICATED),
    "Множитель всего урона выносливости.",
);

fn three() -> f32 {
    3.0
}

fn hundred() -> f32 {
    100.0
}

fn six() -> f64 {
    6.0
}

fn five() -> f32 {
    5.0
}

fn ten() -> f32 {
    10.0
}

fn stamina_alert() -> String {
    "Stamina".to_owned()
}

fn force_stand_sound() -> Option<SoundSpecifier> {
    Some(SoundSpecifier::path("/Audio/Effects/thudswoosh.ogg"))
}

fn stun_modifier_thresholds() -> BTreeMap<String, f32> {
    [("0", 1.0), ("0.6", 0.7), ("0.8", 0.5)]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect()
}

/// Выносливость (`StaminaComponent`). Время — секунды, моменты — от начала игры.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stamina {
    #[serde(default)]
    pub critical: bool,
    #[serde(default = "three")]
    pub decay: f32,
    #[serde(default = "three")]
    pub cooldown: f32,
    #[serde(default)]
    pub stamina_damage: f32,
    #[serde(default = "hundred")]
    pub base_crit_threshold: f32,
    #[serde(default = "hundred")]
    pub crit_threshold: f32,
    #[serde(default = "six")]
    pub stun_time: f64,
    #[serde(skip)]
    pub next_update: Duration,
    #[serde(default = "stamina_alert")]
    pub stamina_alert: String,
    #[serde(default)]
    pub after_critical: bool,
    #[serde(default = "five")]
    pub after_crit_decay_multiplier: f32,
    #[serde(default = "ten")]
    pub force_stand_stamina: f32,
    #[serde(default = "force_stand_sound")]
    pub force_stand_success_sound: Option<SoundSpecifier>,
    /// Доля порога → множитель скорости.
    #[serde(default = "stun_modifier_thresholds")]
    pub stun_modifier_thresholds: BTreeMap<String, f32>,
    /// С какого урона играет анимация усталости (анимации пока нет).
    #[serde(default = "fifty")]
    pub animation_threshold: f32,
}

fn fifty() -> f32 {
    50.0
}

/// Выносливость меняется (`ActiveStaminaComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq)]
pub struct ActiveStamina;

fn thirty() -> f32 {
    30.0
}

fn fifty_five() -> f32 {
    55.0
}

/// Удар оружием отнимает выносливость (`StaminaDamageOnHitComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StaminaDamageOnHit {
    #[serde(default = "thirty")]
    pub damage: f32,
    #[serde(default)]
    pub sound: Option<SoundSpecifier>,
}

/// Попадание брошенным или снарядом отнимает выносливость (`StaminaDamageOnCollideComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StaminaDamageOnCollide {
    #[serde(default = "fifty_five")]
    pub damage: f32,
    #[serde(default)]
    pub sound: Option<SoundSpecifier>,
}

fn two() -> f32 {
    2.0
}

/// Эффект меняет порог крита выносливости (`StaminaModifierStatusEffectComponent`).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StaminaModifierStatusEffect {
    #[serde(default = "two")]
    pub modifier: f32,
}

fn one() -> f32 {
    1.0
}

fn yes() -> bool {
    true
}

/// Сопротивление урону выносливости (`StaminaResistanceComponent`): своё или надетой вещи.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StaminaResistance {
    #[serde(default = "one")]
    pub damage_coefficient: f32,
    #[serde(default = "yes")]
    pub worn: bool,
}

/// Перед уроном выносливости (`BeforeStaminaDamageEvent`). На цели и надетых вещах.
#[derive(Debug, Clone, Copy)]
pub struct BeforeStaminaDamage {
    pub value: f32,
    pub cancelled: bool,
}

/// Сбор порога крита (`RefreshStaminaCritThresholdEvent`). На цели.
#[derive(Debug, Clone, Copy)]
pub struct RefreshStaminaCritThreshold {
    pub threshold_value: f32,
    pub modifier: f32,
}

/// Отнимает выносливость, только если включено (`StaminaDamageOnHitRequiresToggleComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct StaminaDamageOnHitRequiresToggle {}

/// Отнимает выносливость, только если хватает заряда, и тратит его
/// (`StaminaDamageOnHitRequiresChargeComponent`).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StaminaDamageOnHitRequiresCharge {
    pub required_charge: f32,
}

/// Удар по выносливости оружием (`StaminaMeleeHitEvent`). На оружии.
#[derive(Debug, Clone)]
pub struct StaminaMeleeHit {
    pub hit_list: Vec<Entity>,
    pub multiplier: f32,
    pub flat_modifier: f32,
    pub handled: bool,
}

/// Можно ли отнять выносливость этим (`StaminaDamageOnHitAttemptEvent`). На оружии.
#[derive(Debug, Clone, Copy, Default)]
pub struct StaminaDamageOnHitAttempt {
    pub cancelled: bool,
}

fn now(world: &World) -> Duration {
    world.resource::<GameTime>().cur_time()
}

fn name(world: &World, entity: Entity) -> String {
    astrocore_loc::EntityNameWorldExt::entity_name(world, entity)
}

/// Текущий урон выносливости с учётом убывания (`GetStaminaDamage`).
pub fn stamina_damage(world: &World, uid: Entity) -> f32 {
    let Some(component) = world.get::<Stamina>(uid) else {
        return 0.0;
    };
    let passed = now(world)
        .saturating_sub(component.next_update)
        .as_secs_f32();
    (component.stamina_damage - passed.max(0.0) * component.decay).max(0.0)
}

/// Значок выносливости (`SetStaminaAlert`): 7 уровней по остатку.
fn set_stamina_alert(world: &mut World, uid: Entity) {
    let Some(component) = world.get::<Stamina>(uid) else {
        return;
    };
    let rest = f64::from((component.crit_threshold - component.stamina_damage).max(0.0));
    let severity =
        crate::temperature::round_to_levels(rest, f64::from(component.crit_threshold), 7);
    let alert = component.stamina_alert.clone();
    crate::alerts::show_alert(world, uid, &alert, Some(severity as i16));
}

/// Отнять выносливость, если до крита хватает (`TryTakeStamina`); без выносливости —
/// всегда можно.
pub fn try_take_stamina(
    world: &mut World,
    uid: Entity,
    value: f32,
    source: Option<Entity>,
    with: Option<Entity>,
    visual: bool,
) -> bool {
    let Some(component) = world.get::<Stamina>(uid) else {
        return true;
    };
    if component.stamina_damage + value >= component.crit_threshold || component.critical {
        return false;
    }
    take_stamina_damage(world, uid, value, source, with, visual, None, false);
    true
}

/// Урон выносливости (`TakeStaminaDamage`); отрицательный — восстановление.
#[allow(clippy::too_many_arguments)]
pub fn take_stamina_damage(
    world: &mut World,
    uid: Entity,
    value: f32,
    source: Option<Entity>,
    with: Option<Entity>,
    _visual: bool,
    sound: Option<&SoundSpecifier>,
    ignore_resist: bool,
) {
    if world.get::<Stamina>(uid).is_none() {
        return;
    }
    let mut before = BeforeStaminaDamage {
        value,
        cancelled: false,
    };
    world.raise(uid, &mut before);
    for item in crate::temperature::worn_items(world, uid) {
        if world.get::<StaminaResistance>(item).is_some_and(|r| r.worn) {
            world.raise(item, &mut before);
        }
    }
    if before.cancelled {
        return;
    }
    let mut value = if ignore_resist { value } else { before.value };
    value *= world.cvar(&STAMINA_DAMAGE_MODIFIER);
    let time = now(world);
    let Some(mut component) = world.get_mut::<Stamina>(uid) else {
        return;
    };
    if component.critical {
        return;
    }
    let old = component.stamina_damage;
    component.stamina_damage = (component.stamina_damage + value).max(0.0);
    if old < component.stamina_damage {
        let next = time + Duration::from_secs_f32(component.cooldown.max(0.0));
        if component.next_update < next {
            component.next_update = next;
        }
    }
    adjust_status(world, uid);
    set_stamina_alert(world, uid);
    let Some(component) = world.get::<Stamina>(uid).cloned() else {
        return;
    };
    if component.after_critical && old > component.stamina_damage && component.stamina_damage <= 0.0
    {
        if let Some(mut c) = world.get_mut::<Stamina>(uid) {
            c.after_critical = false;
        }
        try_remove_status_effect(world, uid, STAMINA_LOW);
    }
    let component = world.get::<Stamina>(uid).cloned().unwrap_or(component);
    if !component.critical {
        if component.stamina_damage >= component.crit_threshold {
            enter_stam_crit(world, uid);
        }
    } else if component.stamina_damage < component.crit_threshold {
        exit_stam_crit(world, uid);
    }
    if world.get::<ActiveStamina>(uid).is_none() {
        world.entity_mut(uid).insert(ActiveStamina);
    }
    if value <= 0.0 {
        return;
    }
    let text = match source {
        Some(source) => format!(
            "{} caused {value} stamina damage to {}{}",
            name(world, source),
            name(world, uid),
            with.map(|w| format!(" using {}", name(world, w)))
                .unwrap_or_default()
        ),
        None => format!("{} took {value} stamina damage", name(world, uid)),
    };
    add_admin_log(world, LogType::Stamina, LogImpact::Low, &text, &[], &[]);
    if let Some(sound) = sound {
        world.play_entity(sound, uid, None);
    }
}

/// Крит выносливости (`EnterStamCrit`): паралич.
fn enter_stam_crit(world: &mut World, uid: Entity) {
    let time = now(world);
    let Some(mut component) = world.get_mut::<Stamina>(uid) else {
        return;
    };
    if component.critical {
        return;
    }
    component.critical = true;
    component.stamina_damage = component.crit_threshold;
    let stun = Duration::from_secs_f64(component.stun_time.max(0.0));
    component.next_update = time + stun + STAM_CRIT_BUFFER;
    crate::stun::try_update_paralyze_duration(world, uid, Some(stun), true);
    if world.get::<ActiveStamina>(uid).is_none() {
        world.entity_mut(uid).insert(ActiveStamina);
    }
    let text = format!("{} entered stamina crit", name(world, uid));
    add_admin_log(world, LogType::Stamina, LogImpact::Medium, &text, &[], &[]);
}

/// Выход из крита (`ExitStamCrit`): дальше восстановление ускорено.
fn exit_stam_crit(world: &mut World, uid: Entity) {
    let time = now(world);
    let Some(mut component) = world.get_mut::<Stamina>(uid) else {
        return;
    };
    if !component.critical {
        return;
    }
    component.critical = false;
    component.after_critical = true;
    component.next_update = time;
    set_stamina_alert(world, uid);
    let text = format!("{} recovered from stamina crit", name(world, uid));
    add_admin_log(world, LogType::Stamina, LogImpact::Low, &text, &[], &[]);
}

/// Замедление по доле урона (`AdjustStatus`): бессрочный эффект с множителем ближайшего
/// порога.
fn adjust_status(world: &mut World, uid: Entity) {
    let Some(component) = world.get::<Stamina>(uid).cloned() else {
        return;
    };
    let Some(status) = try_set_status_effect_duration(world, uid, STAMINA_LOW, None, None) else {
        return;
    };
    let share = component.stamina_damage / component.crit_threshold;
    let mut closest = 0.0f32;
    let mut modifier = None;
    for (key, value) in &component.stun_modifier_thresholds {
        let Ok(key) = key.parse::<f32>() else {
            continue;
        };
        if key == 0.0 && modifier.is_none() {
            modifier = Some(*value);
        }
        if share >= key && key > closest && closest < 1.0 {
            closest = key;
            modifier = Some(*value);
        }
    }
    try_update_movement_status(
        world,
        uid,
        status,
        modifier.unwrap_or(1.0),
        modifier.unwrap_or(1.0),
    );
}

/// Порог крита по эффектам (`RefreshStaminaCritThreshold`).
pub fn refresh_crit_threshold(world: &mut World, uid: Entity) {
    let Some(base) = world.get::<Stamina>(uid).map(|s| s.base_crit_threshold) else {
        return;
    };
    let mut event = RefreshStaminaCritThreshold {
        threshold_value: base,
        modifier: 1.0,
    };
    world.raise(uid, &mut event);
    if let Some(mut component) = world.get_mut::<Stamina>(uid) {
        component.crit_threshold = event.threshold_value * event.modifier;
    }
}

/// Удар по выносливости брошенным или снарядом (`OnCollide`).
fn on_collide(world: &mut World, uid: Entity, target: Entity) {
    if world.get::<Stamina>(target).is_none() {
        return;
    }
    let mut attempt = StaminaDamageOnHitAttempt::default();
    world.raise(uid, &mut attempt);
    if attempt.cancelled {
        return;
    }
    let mut hit = StaminaMeleeHit {
        hit_list: vec![target],
        multiplier: 1.0,
        flat_modifier: 0.0,
        handled: false,
    };
    world.raise(uid, &mut hit);
    let Some(component) = world.get::<StaminaDamageOnCollide>(uid).cloned() else {
        return;
    };
    take_stamina_damage(
        world,
        target,
        component.damage,
        Some(uid),
        None,
        true,
        component.sound.as_ref(),
        false,
    );
}

/// Каждый такт: восстановление раз в секунду после задержки (`Update`).
pub fn update(world: &mut World) {
    let time = now(world);
    let active: Vec<Entity> = world
        .query::<(Entity, &ActiveStamina)>()
        .iter(world)
        .map(|(e, _)| e)
        .collect();
    for uid in active {
        let Some(component) = world.get::<Stamina>(uid).cloned() else {
            world.entity_mut(uid).remove::<ActiveStamina>();
            continue;
        };
        if component.stamina_damage <= 0.0 && !component.critical {
            world.entity_mut(uid).remove::<ActiveStamina>();
            continue;
        }
        if component.next_update > time {
            continue;
        }
        if component.critical {
            exit_stam_crit(world, uid);
        }
        let Some(mut c) = world.get_mut::<Stamina>(uid) else {
            continue;
        };
        c.next_update += Duration::from_secs(1);
        let amount = if c.after_critical {
            -c.decay * c.after_crit_decay_multiplier
        } else {
            -c.decay
        };
        take_stamina_damage(world, uid, amount, None, None, true, None, false);
    }
}

/// Эффект реагента: урон выносливости (`StaminaDamage`).
#[derive(Debug)]
struct StaminaDamageEffect {
    damage: f32,
}

impl crate::entity_effects::EffectKind for StaminaDamageEffect {
    fn apply(&self, world: &mut World, target: Entity, scale: f32, user: Option<Entity>) {
        if world.get::<Stamina>(target).is_some() {
            take_stamina_damage(
                world,
                target,
                scale * self.damage,
                user,
                None,
                true,
                None,
                false,
            );
        }
    }
}

pub fn install(world: &mut World, side: Side) {
    {
        use crate::entity_effects::{EffectsWorldExt, number};
        world.register_effect("StaminaDamage", |node| {
            Some(std::sync::Arc::new(StaminaDamageEffect {
                damage: number(node, "damage")?,
            }))
        });
    }
    world.register_data_component::<Stamina>();
    world.register_data_component::<StaminaDamageOnHit>();
    world.register_data_component::<StaminaDamageOnHitRequiresToggle>();
    world.register_data_component::<StaminaDamageOnHitRequiresCharge>();
    world.register_net_serde::<StaminaDamageOnHitRequiresCharge>();
    world.register_data_component::<StaminaDamageOnCollide>();
    world.register_data_component::<StaminaModifierStatusEffect>();
    world.register_data_component::<StaminaResistance>();
    world.register_net_serde::<Stamina>();
    world.register_cvar(&STAMINA_DAMAGE_MODIFIER);
    if !side.is_server() {
        return;
    }
    world.subscribe::<Stamina, ComponentStartup>(|world, uid, _| {
        if let Some(mut component) = world.get_mut::<Stamina>(uid) {
            component.crit_threshold = component.base_crit_threshold;
        }
        set_stamina_alert(world, uid);
    });
    world.subscribe::<Stamina, Rejuvenate>(|world, uid, _| {
        let critical = world
            .get::<Stamina>(uid)
            .is_some_and(|s| s.stamina_damage >= s.crit_threshold);
        if critical {
            exit_stam_crit(world, uid);
        }
        if let Some(mut component) = world.get_mut::<Stamina>(uid) {
            component.stamina_damage = 0.0;
        }
        adjust_status(world, uid);
        world.entity_mut(uid).remove::<ActiveStamina>();
        try_remove_status_effect(world, uid, STAMINA_LOW);
        set_stamina_alert(world, uid);
    });
    // Удар оружием (`OnMeleeHit`): урон делится между попавшими.
    world.subscribe::<StaminaDamageOnHit, MeleeHit>(|world, weapon, event| {
        let Some(component) = world.get::<StaminaDamageOnHit>(weapon).cloned() else {
            return;
        };
        if event.hit_entities.is_empty() || component.damage <= 0.0 {
            return;
        }
        let mut attempt = StaminaDamageOnHitAttempt::default();
        world.raise(weapon, &mut attempt);
        if attempt.cancelled {
            return;
        }
        let to_hit: Vec<Entity> = event
            .hit_entities
            .iter()
            .copied()
            .filter(|e| world.get::<Stamina>(*e).is_some())
            .collect();
        let mut hit = StaminaMeleeHit {
            hit_list: to_hit.clone(),
            multiplier: 1.0,
            flat_modifier: 0.0,
            handled: false,
        };
        world.raise(weapon, &mut hit);
        if hit.handled {
            return;
        }
        let damage = component.damage * hit.multiplier + hit.flat_modifier;
        let count = to_hit.len() as f32;
        for target in to_hit {
            take_stamina_damage(
                world,
                target,
                damage / count,
                Some(event.user),
                Some(event.weapon),
                true,
                component.sound.as_ref(),
                false,
            );
        }
    });
    // Шокер: только включённый и с зарядом, удар тратит заряд.
    world.subscribe::<StaminaDamageOnHitRequiresToggle, StaminaDamageOnHitAttempt>(
        |world, uid, event| {
            if !event.cancelled && !crate::item_toggle::is_activated(world, uid) {
                event.cancelled = true;
            }
        },
    );
    world.subscribe::<StaminaDamageOnHitRequiresCharge, StaminaDamageOnHitAttempt>(
        |world, uid, event| {
            let Some(required) = world
                .get::<StaminaDamageOnHitRequiresCharge>(uid)
                .map(|c| c.required_charge)
            else {
                return;
            };
            if !event.cancelled && crate::battery::device_charge(world, uid).0 < required {
                event.cancelled = true;
            }
        },
    );
    world.subscribe::<StaminaDamageOnHitRequiresCharge, StaminaMeleeHit>(|world, uid, _| {
        if let Some(required) = world
            .get::<StaminaDamageOnHitRequiresCharge>(uid)
            .map(|c| c.required_charge)
        {
            crate::battery::try_use_device_charge(world, uid, required);
        }
    });
    world.subscribe::<StaminaDamageOnCollide, ProjectileHit>(|world, uid, event| {
        on_collide(world, uid, event.target);
    });
    world.subscribe::<StaminaDamageOnCollide, ThrowDoHit>(|world, uid, event| {
        on_collide(world, uid, event.target);
    });
    // Порог крита от эффектов: берётся наибольший множитель.
    relay_event::<RefreshStaminaCritThreshold>(world);
    world.subscribe::<StaminaModifierStatusEffect, StatusEffectApplied>(|world, _, event| {
        refresh_crit_threshold(world, event.target);
    });
    world.subscribe::<StaminaModifierStatusEffect, StatusEffectRemoved>(|world, _, event| {
        refresh_crit_threshold(world, event.target);
    });
    world
        .subscribe::<StaminaModifierStatusEffect, StatusEffectRelayed<RefreshStaminaCritThreshold>>(
            |world, effect, event| {
                if let Some(component) = world.get::<StaminaModifierStatusEffect>(effect) {
                    event.args.modifier = component.modifier.max(event.args.modifier);
                }
            },
        );
    world.subscribe::<StaminaResistance, BeforeStaminaDamage>(|world, uid, event| {
        if let Some(resistance) = world.get::<StaminaResistance>(uid) {
            event.value *= resistance.damage_coefficient;
        }
    });
    world.add_game_systems(Update, update);
}

#[cfg(test)]
mod tests;
