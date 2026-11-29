//! Неуклюжесть — статус-эффекты, с которыми дело срывается с шансом (обычно 50 %): оружие
//! взрывается в руках (урон, оглушение 2,5 с, выстрела нет, «бах» и гудок), шприц и гипоспрей
//! колют самого, дефибриллятор бьёт самого, предмет выскальзывает из рук. Клоун получает их
//! навсегда особенностью должности. Образец — `ClumsyStatusEffectSystem`,
//! `ClumsyGunStatusEffectComponent`, `ClumsyInjectorStatusEffectComponent`,
//! `ClumsyDefibStatusEffectComponent`, `ClumsyGrabStatusEffectComponent`,
//! `ClumsyCatchStatusEffectComponent`, `ClumsyVaultStatusEffectComponent` SS14 @ 2f4a2aad.
//!
//! Шанс — обычный случай сервера (в SS14 — предсказуемый по тику `PredictedProb`).
//!
//! Нет пока: промаха при ловле брошенного (`CatchAttemptEvent`) — вместе с ловлей; удара
//! головой о стол (`SelfBeforeClimbEvent`, `game.table_bonk`) — вместе с залезанием.
//! Компоненты этих двух уже разбираются из данных.

use std::time::Duration;

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{EventWorldExt, RegistryWorldExt};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::damage::{DamageSpecifier, DamageableWorldExt};
use crate::defibrillator::SelfBeforeDefibrillatorZaps;
use crate::examine::loc;
use crate::guns::SelfBeforeGunShot;
use crate::hands::BeforeEquippingHand;
use crate::injector::SelfBeforeInject;
use crate::popups::{PopupType, PopupWorldExt};
use crate::status_effect::{StatusEffectRelayed, relay_event};

fn half() -> f32 {
    0.5
}

fn horn() -> Option<SoundSpecifier> {
    Some(SoundSpecifier::path("/Audio/Items/bikehorn.ogg"))
}

fn bang() -> Option<SoundSpecifier> {
    Some(SoundSpecifier::path(
        "/Audio/Weapons/Guns/Gunshots/bang.ogg",
    ))
}

fn stun() -> f64 {
    2.5
}

fn key(value: &str) -> Option<String> {
    Some(value.to_owned())
}

fn gun_message() -> Option<String> {
    key("clumsy-gun-fail-message")
}
fn injector_message() -> Option<String> {
    key("clumsy-hypospray-fail-message")
}
fn defib_message() -> Option<String> {
    key("clumsy-defibrillator-fail-message")
}
fn grab_self() -> Option<String> {
    key("clumsy-grab-fail-message-user")
}
fn grab_others() -> Option<String> {
    key("clumsy-grab-fail-message-others")
}
fn catch_self() -> Option<String> {
    key("clumsy-catch-fail-message-user")
}
fn catch_others() -> Option<String> {
    key("clumsy-catch-fail-message-others")
}
fn vault_self() -> Option<String> {
    key("clumsy-vaulting-fail-message-user")
}
fn vault_others() -> Option<String> {
    key("clumsy-vaulting-fail-message-others")
}
fn vault_forced() -> Option<String> {
    key("clumsy-vaulting-fail-forced-message")
}

/// Оружие в руках взрывается (`ClumsyGunStatusEffectComponent`). Время — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClumsyGunStatusEffect {
    #[serde(default = "half")]
    pub clumsy_chance: f32,
    #[serde(default = "horn")]
    pub clumsy_sound: Option<SoundSpecifier>,
    #[serde(default = "bang")]
    pub gun_shoot_fail_sound: Option<SoundSpecifier>,
    #[serde(default)]
    pub fail_damage: Option<DamageSpecifier>,
    #[serde(default = "stun", deserialize_with = "crate::signal_timer::seconds")]
    pub stun_duration: f64,
    #[serde(default = "gun_message")]
    pub failed_message: Option<String>,
}

/// Колет самого себя (`ClumsyInjectorStatusEffectComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClumsyInjectorStatusEffect {
    #[serde(default = "half")]
    pub clumsy_chance: f32,
    #[serde(default = "horn")]
    pub clumsy_sound: Option<SoundSpecifier>,
    #[serde(default = "injector_message")]
    pub failed_message: Option<String>,
}

/// Бьёт током самого себя (`ClumsyDefibStatusEffectComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClumsyDefibStatusEffect {
    #[serde(default = "half")]
    pub clumsy_chance: f32,
    #[serde(default = "horn")]
    pub clumsy_sound: Option<SoundSpecifier>,
    #[serde(default = "defib_message")]
    pub failed_message: Option<String>,
}

/// Не может взять предмет (`ClumsyGrabStatusEffectComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClumsyGrabStatusEffect {
    #[serde(default = "half")]
    pub clumsy_chance: f32,
    #[serde(default = "grab_self")]
    pub self_failed_message: Option<String>,
    #[serde(default = "grab_others")]
    pub other_failed_message: Option<String>,
}

/// Не ловит брошенное (`ClumsyCatchStatusEffectComponent`). Пока только данные.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClumsyCatchStatusEffect {
    #[serde(default = "half")]
    pub clumsy_chance: f32,
    #[serde(default = "horn")]
    pub clumsy_sound: Option<SoundSpecifier>,
    #[serde(default)]
    pub fail_damage: Option<DamageSpecifier>,
    #[serde(default = "catch_self")]
    pub self_failed_message: Option<String>,
    #[serde(default = "catch_others")]
    pub other_failed_message: Option<String>,
}

/// Бьётся головой о стол (`ClumsyVaultStatusEffectComponent`). Пока только данные.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClumsyVaultStatusEffect {
    #[serde(default = "half")]
    pub clumsy_chance: f32,
    #[serde(default = "horn")]
    pub clumsy_sound: Option<SoundSpecifier>,
    #[serde(default = "vault_self")]
    pub self_failed_message: Option<String>,
    #[serde(default = "vault_others")]
    pub other_failed_message: Option<String>,
    #[serde(default = "vault_forced")]
    pub forced_message: Option<String>,
}

fn roll(world: &mut World, chance: f32) -> bool {
    crate::random::random(world).prob(chance)
}

fn play(world: &mut World, sound: Option<&SoundSpecifier>, at: Entity) {
    if let Some(sound) = sound {
        world.play_entity(sound, at, None);
    }
}

/// Оружие взрывается в руках (`OnBeforeGunShotEvent`).
fn on_gun_shot(
    world: &mut World,
    effect: Entity,
    event: &mut StatusEffectRelayed<SelfBeforeGunShot>,
) {
    let Some(component) = world.get::<ClumsyGunStatusEffect>(effect).cloned() else {
        return;
    };
    let gun = event.args.gun;
    let proof = world
        .get::<crate::guns::Gun>(gun)
        .is_some_and(|g| g.clumsy_proof);
    if event.args.cancelled || proof || !roll(world, component.clumsy_chance) {
        return;
    }
    event.args.cancelled = true;
    let user = event.applied_to;
    if let Some(damage) = &component.fail_damage {
        world.change_damage(user, damage, false, true, Some(gun));
    }
    crate::stun::try_update_paralyze_duration(
        world,
        user,
        Some(Duration::from_secs_f64(component.stun_duration)),
        true,
    );
    if let Some(key) = &component.failed_message {
        let gun_arg = LocArg::from(world.entity_arg(gun));
        let text = loc(world, key, &[("gun", gun_arg)]);
        world.popup_entity_for(&text, user, user, PopupType::Small);
    }
    play(world, component.gun_shoot_fail_sound.as_ref(), gun);
    play(world, component.clumsy_sound.as_ref(), user);
}

/// Укол самому себе (`OnBeforeInjectEvent`).
fn on_inject(world: &mut World, effect: Entity, event: &mut StatusEffectRelayed<SelfBeforeInject>) {
    let Some(component) = world.get::<ClumsyInjectorStatusEffect>(effect).cloned() else {
        return;
    };
    if !roll(world, component.clumsy_chance) {
        return;
    }
    event.args.target = event.args.user;
    if let Some(key) = &component.failed_message {
        event.args.override_message = Some(loc(world, key, &[]));
    }
    play(world, component.clumsy_sound.as_ref(), event.applied_to);
}

/// Разряд в себя (`OnBeforeDefibrillatorZapsEvent`).
fn on_defib(
    world: &mut World,
    effect: Entity,
    event: &mut StatusEffectRelayed<SelfBeforeDefibrillatorZaps>,
) {
    let Some(component) = world.get::<ClumsyDefibStatusEffect>(effect).cloned() else {
        return;
    };
    if !roll(world, component.clumsy_chance) {
        return;
    }
    event.args.defib_target = event.args.user;
    let user = event.applied_to;
    if let Some(key) = &component.failed_message {
        let text = loc(world, key, &[]);
        world.popup_entity_for(&text, user, user, PopupType::Small);
    }
    play(world, component.clumsy_sound.as_ref(), user);
}

/// Предмет выскальзывает (`OnBeforeEquippingHandEvent`).
fn on_grab(
    world: &mut World,
    effect: Entity,
    event: &mut StatusEffectRelayed<BeforeEquippingHand>,
) {
    let Some(component) = world.get::<ClumsyGrabStatusEffect>(effect).cloned() else {
        return;
    };
    if event.args.cancelled || !roll(world, component.clumsy_chance) {
        return;
    }
    event.args.cancelled = true;
    let user = event.applied_to;
    let item = LocArg::from(world.entity_arg(event.args.item));
    let own = component
        .self_failed_message
        .as_ref()
        .map(|key| loc(world, key, &[("item", item.clone())]));
    let others = component
        .other_failed_message
        .as_ref()
        .map(|key| loc(world, key, &[("item", item.clone())]));
    match (own, others) {
        (Some(own), Some(others)) => {
            world.popup_entity_split(&own, &others, user, user, PopupType::Small);
        }
        (Some(own), None) => world.popup_entity_for(&own, user, user, PopupType::Small),
        (None, Some(others)) => world.popup_entity(&others, user, PopupType::Small),
        (None, None) => {}
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<ClumsyGunStatusEffect>();
    world.register_data_component::<ClumsyInjectorStatusEffect>();
    world.register_data_component::<ClumsyDefibStatusEffect>();
    world.register_data_component::<ClumsyGrabStatusEffect>();
    world.register_data_component::<ClumsyCatchStatusEffect>();
    world.register_data_component::<ClumsyVaultStatusEffect>();
    if !side.is_server() {
        return;
    }
    relay_event::<SelfBeforeGunShot>(world);
    relay_event::<SelfBeforeInject>(world);
    relay_event::<SelfBeforeDefibrillatorZaps>(world);
    relay_event::<BeforeEquippingHand>(world);
    world.subscribe::<ClumsyGunStatusEffect, StatusEffectRelayed<SelfBeforeGunShot>>(on_gun_shot);
    world.subscribe::<ClumsyInjectorStatusEffect, StatusEffectRelayed<SelfBeforeInject>>(on_inject);
    world.subscribe::<ClumsyDefibStatusEffect, StatusEffectRelayed<SelfBeforeDefibrillatorZaps>>(
        on_defib,
    );
    world.subscribe::<ClumsyGrabStatusEffect, StatusEffectRelayed<BeforeEquippingHand>>(on_grab);
}

#[cfg(test)]
mod tests;
