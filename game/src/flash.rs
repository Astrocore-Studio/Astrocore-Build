//! Вспышки: ослепляющая вспышка (в руке — всех вокруг, ударом — попавшего с оглушением,
//! кликом издали — по настройке), ослепление статус-эффектом `StatusEffectFlashed` с
//! замедлением, защита глаз (`FlashImmunity` на голове, глазах, маске), урон от вспышки
//! (`DamagedByFlashing`), вспышка по спуску (светошумовые гранаты), вид вспыхнувшего.
//! Образец — `SharedFlashSystem`, `DamagedByFlashingSystem`, `FlashOnTriggerSystem`,
//! компоненты `Content.Shared/Flash`, `FlashEvents` SS14 @ 2f4a2aad. Затемнение экрана —
//! `flash_view.rs`.
//!
//! Клиент не знает времени сервера, поэтому длительность ослепления приходит ему событием
//! `Flashed` (в SS14 клиент читает время статус-эффекта). Вспышка с зарядами
//! (`LimitedCharges`) без зарядов не срабатывает, а на последнем перегорает: вид
//! `Burnt`, тег `Trash`, сообщение держащему; как в SS14, перегоревшая не чинится
//! восполнением зарядов. Нет пока: маски, поднятой на лоб (`Mask`), полной слепоты
//! (`PermanentBlindness`), включения фонариком (`LightToggleEvent`), исключения прозрачных
//! для вспышки преград при проверке видимости.

use std::time::Duration;

use astrocore_audio::{AudioParams, AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{EventWorldExt, GameTime, GameWorldExt, RegistryWorldExt, Update};
use astrocore_net::{AppearanceWorldExt, NetEventWorldExt, NetRegistryWorldExt, NetTarget};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::combat::MeleeHit;
use crate::damage::{DamageSpecifier, DamageableWorldExt};
use crate::examine::{Examined, loc};
use crate::interaction::{BeforeRangedInteract, UseInHand};
use crate::inventory::{Inventory, InventoryWorldExt, SlotFlags};
use crate::limited_charges::{self, LimitedCharges};
use crate::popups::{PopupType, PopupWorldExt};
use crate::tag::TagWorldExt;
use crate::trigger::{EffectKeys, Trigger};

/// Тег перегоревшей вспышки (`TrashTag`).
pub const TRASH_TAG: &str = "Trash";
/// Статус-эффект ослепления (`FlashedKey`).
pub const FLASHED_KEY: &str = "StatusEffectFlashed";
pub const FLASH_VISUALS_FLASHING: &str = "enum.FlashVisuals.Flashing";
pub const FLASH_VISUALS_BURNT: &str = "enum.FlashVisuals.Burnt";

fn yes() -> bool {
    true
}
fn four() -> f64 {
    4.0
}
fn five() -> f64 {
    5.0
}
fn two() -> f64 {
    2.0
}
fn melee_stun() -> Option<f64> {
    Some(1.5)
}
fn seven() -> f32 {
    7.0
}
fn half() -> f32 {
    0.5
}
fn one() -> f32 {
    1.0
}
fn flash_sound() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Weapons/flash.ogg").with_params(AudioParams {
        volume: 1.0,
        max_distance: 3.0,
        ..AudioParams::default()
    })
}

/// Вспышка (`FlashComponent`). Времена — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Flash {
    #[serde(default = "yes")]
    pub flash_on_use: bool,
    #[serde(default)]
    pub flash_on_ranged_interact: bool,
    #[serde(default = "yes")]
    pub flash_on_melee: bool,
    /// Сколько светится, с.
    #[serde(default = "four")]
    pub flashing_time: f64,
    #[serde(default = "five")]
    pub melee_duration: f64,
    #[serde(default = "two")]
    pub aoe_flash_duration: f64,
    #[serde(default = "melee_stun")]
    pub melee_stun_duration: Option<f64>,
    #[serde(default = "seven")]
    pub range: f32,
    #[serde(default = "half")]
    pub slow_to: f32,
    #[serde(default = "flash_sound")]
    pub sound: SoundSpecifier,
    #[serde(default = "one")]
    pub probability: f32,
}

/// Защита от вспышек (`FlashImmunityComponent`).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlashImmunity {
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default = "yes")]
    pub show_in_examine: bool,
}

/// Вспышка светится до времени, с (`ActiveFlashComponent`).
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct ActiveFlash {
    pub active_until: f64,
}

/// Вспышка ранит (`DamagedByFlashingComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DamagedByFlashing {
    pub flash_damage: DamageSpecifier,
}

/// Отметка эффекта ослепления (`FlashedStatusEffectComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct FlashedStatusEffect {}

fn eight() -> f64 {
    8.0
}

/// Вспышка по спуску (`FlashOnTriggerComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlashOnTrigger {
    #[serde(flatten)]
    pub keys: EffectKeys,
    #[serde(default = "one")]
    pub range: f32,
    #[serde(default = "eight")]
    pub duration: f64,
    #[serde(default = "one")]
    pub probability: f32,
}

/// Можно ли ослепить (`FlashAttemptEvent`). На цели и широковещательно, затем — надетому на
/// голову, глаза и лицо.
#[derive(Debug, Clone, Copy)]
pub struct FlashAttempt {
    pub target: Entity,
    pub user: Option<Entity>,
    pub used: Option<Entity>,
    pub cancelled: bool,
}

/// Ослеплён (`AfterFlashedEvent`). На цели, ослепившем и вспышке.
#[derive(Debug, Clone, Copy)]
pub struct AfterFlashed {
    pub target: Entity,
    pub user: Option<Entity>,
    pub used: Option<Entity>,
    pub melee: bool,
}

/// Вспышка сработала (`AfterFlashActivatedEvent`). На вспышке.
#[derive(Debug, Clone, Copy)]
pub struct AfterFlashActivated {
    pub target: Option<Entity>,
    pub user: Option<Entity>,
}

/// Ослеплён на столько секунд. Сервер → клиенту ослеплённого.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Flashed {
    pub duration: f32,
}

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

/// Сработать вспышкой (`TryUseFlashItem`): пауза использования, звук, свечение.
pub fn try_use_flash_item(world: &mut World, uid: Entity, user: Option<Entity>) -> bool {
    let Some(flash) = world.get::<Flash>(uid).cloned() else {
        return false;
    };
    if crate::use_delay::is_delayed(world, uid, crate::use_delay::DEFAULT_ID) {
        return false;
    }
    let charged = world.get::<LimitedCharges>(uid).is_some();
    if charged && !limited_charges::try_use_charge(world, uid) {
        return false;
    }
    world.play_entity(&flash.sound, uid, None);
    let until = now(world) + flash.flashing_time;
    world.entity_mut(uid).insert(ActiveFlash {
        active_until: until,
    });
    let has_appearance = world.get::<astrocore_net::Appearance>(uid).is_some();
    if has_appearance {
        world.set_appearance(uid, FLASH_VISUALS_FLASHING, true);
    }
    // Последний заряд — вспышка перегорает и становится мусором.
    if charged && limited_charges::is_empty(world, uid) {
        if has_appearance {
            world.set_appearance(uid, FLASH_VISUALS_BURNT, true);
        }
        world.add_tag(uid, TRASH_TAG);
        if let Some(user) = user {
            let text = loc(world, "flash-component-becomes-empty", &[]);
            world.popup_entity_for(&text, user, user, PopupType::Small);
        }
    }
    true
}

/// Надетое на голову, глаза и лицо (`FlashAttemptEvent.TargetSlots`).
fn face_equipment(world: &World, target: Entity) -> Vec<Entity> {
    let Some(inventory) = world.get::<Inventory>(target) else {
        return Vec::new();
    };
    let face = SlotFlags(SlotFlags::HEAD.0 | SlotFlags::EYES.0 | SlotFlags::MASK.0);
    inventory
        .slots
        .iter()
        .filter(|s| s.slot_flags.intersects(face))
        .filter_map(|s| world.slot_entity(target, &s.name))
        .collect()
}

/// Ослепить (`Flash`).
#[allow(clippy::too_many_arguments)]
pub fn flash(
    world: &mut World,
    target: Entity,
    user: Option<Entity>,
    used: Option<Entity>,
    duration: f64,
    slow_to: f32,
    display_popup: bool,
    melee: bool,
    stun_duration: Option<f64>,
) {
    let mut attempt = FlashAttempt {
        target,
        user,
        used,
        cancelled: false,
    };
    world.raise_and_broadcast(target, &mut attempt);
    for item in face_equipment(world, target) {
        if attempt.cancelled {
            break;
        }
        world.raise(item, &mut attempt);
    }
    if attempt.cancelled {
        return;
    }
    let length = Duration::from_secs_f64(duration.max(0.0));
    if crate::status_effect::try_add_status_effect_duration(
        world,
        target,
        FLASHED_KEY,
        length,
        None,
    )
    .is_none()
    {
        return;
    }
    match stun_duration {
        Some(stun) => {
            crate::stun::try_update_paralyze_duration(
                world,
                target,
                Some(Duration::from_secs_f64(stun)),
                true,
            );
        }
        None => {
            crate::movement_mod::try_update_movement_speed_mod_duration(
                world,
                target,
                crate::movement_mod::FLASH_SLOWDOWN,
                Some(length),
                slow_to,
                slow_to,
            );
        }
    }
    if let Some(session) = world.get::<astrocore_net::Actor>(target).map(|a| a.session) {
        world.send_net_event(
            NetTarget::Session(session),
            &Flashed {
                duration: duration as f32,
            },
        );
    }
    if display_popup
        && let Some(user) = user.filter(|u| *u != target && world.get_entity(*u).is_ok())
    {
        let name = astrocore_loc::EntityNameWorldExt::entity_arg(world, user);
        let text = loc(
            world,
            "flash-component-user-blinds-you",
            &[("user", name.into())],
        );
        world.popup_entity_for(&text, target, target, PopupType::Small);
    }
    let mut after = AfterFlashed {
        target,
        user,
        used,
        melee,
    };
    world.raise(target, &mut after);
    if let Some(user) = user {
        world.raise(user, &mut after);
    }
    if let Some(used) = used {
        world.raise(used, &mut after);
    }
}

/// Ослепить всех вокруг, кто видит вспышку (`FlashArea`).
#[allow(clippy::too_many_arguments)]
pub fn flash_area(
    world: &mut World,
    source: Entity,
    user: Option<Entity>,
    range: f32,
    duration: f64,
    slow_to: f32,
    display_popup: bool,
    probability: f32,
    sound: Option<&SoundSpecifier>,
) {
    let nearby = crate::singularity::entities_in_range(world, source, range);
    for entity in nearby {
        if !crate::random::random(world).prob(probability) {
            continue;
        }
        if !crate::status_effect::can_add_status_effect(world, entity, FLASHED_KEY)
            && world.get::<DamagedByFlashing>(entity).is_none()
        {
            continue;
        }
        if !crate::examine::entities_in_range_unoccluded(world, entity, source, range) {
            continue;
        }
        flash(
            world,
            entity,
            user,
            Some(source),
            duration,
            slow_to,
            display_popup,
            false,
            None,
        );
    }
    if let Some(sound) = sound {
        let params = AudioParams {
            volume: 1.0,
            max_distance: 3.0,
            ..sound.params()
        };
        world.play_entity(&sound.clone().with_params(params), source, None);
    }
}

/// Вспышка реакции (`Flash` эффект, `FlashEntityEffectSystem`): радиус от объёма.
#[derive(Debug)]
struct FlashEffect {
    range_per_unit: f32,
    max_range: f32,
    slow_to: f32,
    duration: f64,
    prototype: Option<String>,
    sound: Option<SoundSpecifier>,
}

impl crate::entity_effects::EffectKind for FlashEffect {
    fn apply(&self, world: &mut World, target: Entity, scale: f32, _: Option<Entity>) {
        let range = (scale * self.range_per_unit).min(self.max_range);
        flash_area(
            world,
            target,
            None,
            range,
            self.duration,
            self.slow_to,
            false,
            1.0,
            self.sound.as_ref(),
        );
        let Some(prototype) = &self.prototype else {
            return;
        };
        let Some(at) = astrocore_map::TransformWorldExt::map_coordinates(world, target) else {
            return;
        };
        if let Ok(light) = astrocore_map::SpawnWorldExt::spawn_on_map(world, prototype, at)
            && let Some(mut point) = world.get_mut::<astrocore_light::PointLight>(light)
        {
            point.radius = range.max(1.1);
        }
    }
}

fn on_melee_hit(world: &mut World, uid: Entity, event: &mut MeleeHit) {
    let Some(component) = world.get::<Flash>(uid).cloned() else {
        return;
    };
    if !component.flash_on_melee
        || event.hit_entities.is_empty()
        || !try_use_flash_item(world, uid, Some(event.user))
    {
        return;
    }
    event.handled = true;
    let user = event.user;
    for target in event.hit_entities.clone() {
        flash(
            world,
            target,
            Some(user),
            Some(uid),
            component.melee_duration,
            component.slow_to,
            true,
            true,
            component.melee_stun_duration,
        );
    }
    let first = event.hit_entities.first().copied();
    world.raise(
        uid,
        &mut AfterFlashActivated {
            target: first,
            user: Some(user),
        },
    );
}

fn activate_area(world: &mut World, uid: Entity, user: Option<Entity>, target: Option<Entity>) {
    let Some(component) = world.get::<Flash>(uid).cloned() else {
        return;
    };
    flash_area(
        world,
        uid,
        user,
        component.range,
        component.aoe_flash_duration,
        component.slow_to,
        true,
        component.probability,
        None,
    );
    world.raise(uid, &mut AfterFlashActivated { target, user });
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Flash>();
    world.register_net_serde::<Flash>();
    world.register_data_component::<FlashImmunity>();
    world.register_net_serde::<FlashImmunity>();
    world.register_data_component::<DamagedByFlashing>();
    world.register_data_component::<FlashedStatusEffect>();
    world.register_net_serde::<FlashedStatusEffect>();
    world.register_data_component::<FlashOnTrigger>();
    world.register_net_event::<Flashed>();
    crate::entity_effects::EffectsWorldExt::register_effect(world, "Flash", |node| {
        use crate::entity_effects::{field, number, text};
        let sound = match node.get("sound") {
            Some(_) => field(node, "sound"),
            None => Some(SoundSpecifier::path("/Audio/Weapons/flash.ogg")),
        };
        let prototype = match node.get("flashEffectPrototype") {
            Some(_) => text(node, "flashEffectPrototype"),
            None => Some("ReactionFlash".into()),
        };
        Some(std::sync::Arc::new(FlashEffect {
            range_per_unit: number(node, "rangePerUnit").unwrap_or(0.2),
            max_range: number(node, "maxRange").unwrap_or(10.0),
            slow_to: number(node, "slowTo").unwrap_or(0.5),
            duration: number(node, "duration").map_or(4.0, f64::from),
            prototype,
            sound,
        }))
    });
    world.subscribe::<FlashImmunity, Examined>(|world, uid, event| {
        if world
            .get::<FlashImmunity>(uid)
            .is_some_and(|f| f.show_in_examine)
        {
            event.push_markup(loc(world, "flash-protection", &[]), 0);
        }
    });
    if !side.is_server() {
        return;
    }
    world.subscribe::<Flash, MeleeHit>(on_melee_hit);
    world.subscribe::<Flash, UseInHand>(|world, uid, event| {
        let on_use = world.get::<Flash>(uid).is_some_and(|f| f.flash_on_use);
        if !on_use || event.handled || !try_use_flash_item(world, uid, Some(event.user)) {
            return;
        }
        event.handled = true;
        activate_area(world, uid, Some(event.user), None);
    });
    world.subscribe::<Flash, BeforeRangedInteract>(|world, uid, event| {
        let ranged = world
            .get::<Flash>(uid)
            .is_some_and(|f| f.flash_on_ranged_interact);
        if !ranged || event.handled || !try_use_flash_item(world, uid, Some(event.user)) {
            return;
        }
        event.handled = true;
        activate_area(world, uid, Some(event.user), event.target);
    });
    // Защита (маски, поднятой на лоб, пока нет — `Mask`).
    world.subscribe::<FlashImmunity, FlashAttempt>(|world, uid, event| {
        if world.get::<FlashImmunity>(uid).is_some_and(|f| f.enabled) {
            event.cancelled = true;
        }
    });
    world.subscribe::<DamagedByFlashing, FlashAttempt>(|world, uid, _| {
        if let Some(damage) = world
            .get::<DamagedByFlashing>(uid)
            .map(|d| d.flash_damage.clone())
        {
            world.change_damage(uid, &damage, false, true, None);
        }
    });
    world.subscribe::<FlashOnTrigger, Trigger>(|world, uid, event| {
        let Some(component) = world.get::<FlashOnTrigger>(uid).cloned() else {
            return;
        };
        let Some(target) = component.keys.target(uid, event) else {
            return;
        };
        let user = event.user;
        flash_area(
            world,
            target,
            user,
            component.range,
            component.duration,
            0.8,
            false,
            component.probability,
            None,
        );
        event.handled = true;
    });
    world.add_game_systems(Update, |world: &mut World| {
        let time = now(world);
        let done: Vec<Entity> = world
            .query::<(Entity, &ActiveFlash)>()
            .iter(world)
            .filter(|(_, a)| a.active_until < time)
            .map(|(e, _)| e)
            .collect();
        for uid in done {
            if world.get::<astrocore_net::Appearance>(uid).is_some() {
                world.set_appearance(uid, FLASH_VISUALS_FLASHING, false);
            }
            world.entity_mut(uid).remove::<ActiveFlash>();
        }
    });
}

#[cfg(test)]
mod tests;
