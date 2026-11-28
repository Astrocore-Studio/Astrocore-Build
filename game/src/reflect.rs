//! Отражение снарядов и лучей: щиты, мечи и броня с `Reflect` с шансом разворачивают снаряд
//! (с разбросом) или луч назад; надетые и взятые в руку отражают, только если на своём месте.
//! Попытка поднимается на цели и пересылается её одежде (кроме карманов) и вещам в руках.
//! Образец — `ReflectSystem`, `ReflectComponent`, `ReflectiveComponent`,
//! `HitscanReflectSystem`, `ProjectileReflectAttemptEvent`, `HitScanReflectAttemptEvent`,
//! `InventorySystem.Relay`, `SharedHandsSystem.Relay` SS14 @ 2f4a2aad.

use astrocore_audio::{AudioParams, AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{EventWorldExt, RegistryWorldExt};
use astrocore_map::TransformWorldExt;
use astrocore_math::{Angle, Vec2};
use astrocore_physics::{Physics, PhysicsWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::Side;
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::examine::{Examined, loc};
use crate::hands::{GotEquippedHand, GotUnequippedHand, HandsWorldExt};
use crate::inventory::{Equipped, Inventory, InventoryWorldExt, SlotFlags, Unequipped};
use crate::popups::{PopupType, PopupWorldExt};

/// Что отражается (`ReflectType`, флаги): `NonEnergy` — пули, `Energy` — лазеры.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ReflectType(pub u8);

impl ReflectType {
    pub const NONE: ReflectType = ReflectType(0);
    pub const NON_ENERGY: ReflectType = ReflectType(1);
    pub const ENERGY: ReflectType = ReflectType(2);

    pub fn intersects(self, other: ReflectType) -> bool {
        self.0 & other.0 != 0
    }

    fn names(self) -> Vec<&'static str> {
        let mut names = Vec::new();
        if self.intersects(Self::NON_ENERGY) {
            names.push("NonEnergy");
        }
        if self.intersects(Self::ENERGY) {
            names.push("Energy");
        }
        names
    }

    fn named(name: &str) -> Option<u8> {
        match name.trim() {
            "None" => Some(0),
            "NonEnergy" => Some(1),
            "Energy" => Some(2),
            _ => None,
        }
    }
}

impl Serialize for ReflectType {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.names().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ReflectType {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            One(String),
            Many(Vec<String>),
        }
        let names = match Raw::deserialize(deserializer)? {
            Raw::One(text) => text.split(',').map(str::to_owned).collect(),
            Raw::Many(list) => list,
        };
        let mut bits = 0;
        for name in names {
            bits |= ReflectType::named(&name).ok_or_else(|| {
                serde::de::Error::custom(format!("неизвестный вид отражения `{name}`"))
            })?;
        }
        Ok(ReflectType(bits))
    }
}

fn both() -> ReflectType {
    ReflectType(ReflectType::ENERGY.0 | ReflectType::NON_ENERGY.0)
}
fn without_pocket() -> SlotFlags {
    SlotFlags(!SlotFlags::POCKET.0)
}
fn yes() -> bool {
    true
}
fn quarter() -> f32 {
    0.25
}
fn spread() -> Angle {
    Angle::degrees(45.0)
}
fn sound() -> Option<SoundSpecifier> {
    Some(
        SoundSpecifier::path("/Audio/Weapons/Guns/Hits/laser_sear_wall.ogg").with_params(
            AudioParams {
                variation: Some(0.05),
                ..AudioParams::default()
            },
        ),
    )
}

/// Отражает (`ReflectComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reflect {
    #[serde(default = "both")]
    pub reflects: ReflectType,
    /// В каких слотах отражает надетое.
    #[serde(default = "without_pocket")]
    pub slot_flags: SlotFlags,
    #[serde(default = "yes")]
    pub reflecting_in_hands: bool,
    #[serde(default)]
    pub in_right_place: bool,
    #[serde(default = "quarter")]
    pub reflect_prob: f32,
    #[serde(default = "spread")]
    pub spread: Angle,
    #[serde(default = "sound")]
    pub sound_on_reflect: Option<SoundSpecifier>,
}

fn non_energy() -> ReflectType {
    ReflectType::NON_ENERGY
}

/// Снаряд, который можно отразить (`ReflectiveComponent`).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Reflective {
    #[serde(default = "non_energy")]
    pub reflective: ReflectType,
}

/// Отразить ли снаряд (`ProjectileReflectAttemptEvent`). На цели.
#[derive(Debug, Clone, Copy)]
pub struct ProjectileReflectAttempt {
    pub projectile: Entity,
    pub cancelled: bool,
}

/// Отразить ли луч (`HitScanReflectAttemptEvent`). На цели.
#[derive(Debug, Clone, Copy)]
pub struct HitScanReflectAttempt {
    pub shooter: Entity,
    pub source_item: Entity,
    pub reflective: ReflectType,
    pub direction: Vec2,
    pub reflected: bool,
}

/// Поднять на цели и переслать её одежде (кроме карманов) и вещам в руках
/// (`InventoryRelayedEvent`, `HeldRelayedEvent`). Отражение на самой цели — без проверки
/// места; на вещах — только на своём месте.
fn raise_with_relay<E: 'static>(
    world: &mut World,
    target: Entity,
    event: &mut E,
    done: fn(&E) -> bool,
) {
    world.raise(target, event);
    if done(event) {
        return;
    }
    let mut equipment: Vec<Entity> = Vec::new();
    if let Some(inventory) = world.get::<Inventory>(target) {
        let slots: Vec<(String, SlotFlags)> = inventory
            .slots
            .iter()
            .map(|s| (s.name.clone(), s.slot_flags))
            .collect();
        for (slot, flags) in slots {
            if flags.intersects(without_pocket())
                && let Some(item) = world.slot_entity(target, &slot)
            {
                equipment.push(item);
            }
        }
    }
    equipment.extend(world.held_items(target));
    for item in equipment {
        if world.get::<Reflect>(item).is_some_and(|r| r.in_right_place) {
            world.raise(item, event);
            if done(event) {
                return;
            }
        }
    }
}

/// Попытка отразить снаряд (с пересылкой одежде и рукам).
pub fn projectile_reflect_attempt(world: &mut World, target: Entity, projectile: Entity) -> bool {
    let mut event = ProjectileReflectAttempt {
        projectile,
        cancelled: false,
    };
    raise_with_relay(world, target, &mut event, |e| e.cancelled);
    event.cancelled
}

/// Попытка отразить луч; `Some` — новое направление.
pub fn hitscan_reflect_attempt(
    world: &mut World,
    target: Entity,
    shooter: Entity,
    source_item: Entity,
    reflective: ReflectType,
    direction: Vec2,
) -> Option<Vec2> {
    let mut event = HitScanReflectAttempt {
        shooter,
        source_item,
        reflective,
        direction,
        reflected: false,
    };
    raise_with_relay(world, target, &mut event, |e| e.reflected);
    event.reflected.then_some(event.direction)
}

fn random_angle(world: &mut World, half: f32) -> f32 {
    (crate::random::random(world).next_f32() * 2.0 - 1.0) * half
}

fn play_audio_and_popup(world: &mut World, reflect: &Reflect, user: Entity) {
    let text = loc(world, "reflect-shot", &[]);
    world.popup_entity(&text, user, PopupType::Small);
    if let Some(sound) = &reflect.sound_on_reflect {
        world.play_entity(sound, user, None);
    }
}

/// Отразить снаряд (`TryReflectProjectile`).
fn try_reflect_projectile(world: &mut World, reflector: Entity, projectile: Entity) -> bool {
    let Some(reflect) = world.get::<Reflect>(reflector).cloned() else {
        return false;
    };
    let reflective = world.get::<Reflective>(projectile).map(|r| r.reflective);
    if reflective.is_none_or(|r| !reflect.reflects.intersects(r))
        || !crate::item_toggle::is_activated(world, reflector)
        || !crate::random::random(world).prob(reflect.reflect_prob)
        || world.get::<Physics>(projectile).is_none()
    {
        return false;
    }
    // Носитель отражающей вещи: она в руке или на нём.
    let user = holder_of(world, reflector);
    let rotation = random_angle(world, reflect.spread.0 / 2.0) + std::f32::consts::PI;
    let rotation = Angle(rotation);
    let existing = world
        .get::<Physics>(projectile)
        .map_or(Vec2::ZERO, |b| b.linear_velocity);
    let user_velocity = world
        .get::<Physics>(user)
        .map_or(Vec2::ZERO, |b| b.linear_velocity);
    let new_velocity = rotation.rotate(existing - user_velocity);
    world.set_linear_velocity(projectile, new_velocity);
    if let Some(local) = world
        .get::<astrocore_map::Transform>(projectile)
        .map(|t| t.local_rotation())
    {
        let turned = rotation.rotate(Vec2::new(local.0.cos(), local.0.sin()));
        let _ = world.set_local_rotation(projectile, Angle(turned.y.atan2(turned.x)));
    }
    play_audio_and_popup(world, &reflect, user);
    let user_name = astrocore_loc::EntityNameWorldExt::entity_name(world, user);
    let projectile_name = astrocore_loc::EntityNameWorldExt::entity_name(world, projectile);
    add_admin_log(
        world,
        LogType::BulletHit,
        LogImpact::Medium,
        &format!("{user_name} reflected {projectile_name}"),
        &[],
        &[],
    );
    if let Some(mut component) = world.get_mut::<crate::projectiles::Projectile>(projectile) {
        component.shooter = Some(user);
        component.weapon = Some(user);
    }
    true
}

/// Отразить луч (`TryReflectHitscan`).
fn try_reflect_hitscan(
    world: &mut World,
    reflector: Entity,
    event: &HitScanReflectAttempt,
) -> Option<Vec2> {
    let reflect = world.get::<Reflect>(reflector).cloned()?;
    if !reflect.reflects.intersects(event.reflective)
        || !crate::item_toggle::is_activated(world, reflector)
        || !crate::random::random(world).prob(reflect.reflect_prob)
    {
        return None;
    }
    let user = holder_of(world, reflector);
    play_audio_and_popup(world, &reflect, user);
    let spread = Angle(random_angle(world, reflect.spread.0 / 2.0));
    let user_name = astrocore_loc::EntityNameWorldExt::entity_name(world, user);
    let source = astrocore_loc::EntityNameWorldExt::entity_name(world, event.source_item);
    add_admin_log(
        world,
        LogType::HitScanHit,
        LogImpact::Medium,
        &format!("{user_name} reflected hitscan from {source}"),
        &[],
        &[],
    );
    Some(-spread.rotate(event.direction))
}

/// Кто держит или носит вещь; сама вещь, если никто.
fn holder_of(world: &World, item: Entity) -> Entity {
    astrocore_map::ContainerWorldExt::containing_container(world, item).map_or(item, |c| c.owner)
}

fn on_examine(world: &mut World, uid: Entity, event: &mut Examined) {
    let Some(reflect) = world.get::<Reflect>(uid).cloned() else {
        return;
    };
    let value = (reflect.reflect_prob * 1000.0).round() / 10.0;
    if !crate::item_toggle::is_activated(world, uid) || value == 0.0 || reflect.reflects.0 == 0 {
        return;
    }
    let types: Vec<String> = reflect
        .reflects
        .names()
        .iter()
        .map(|name| {
            loc(
                world,
                &format!("reflect-component-{}", name.to_lowercase()),
                &[],
            )
        })
        .collect();
    let list = crate::tools::format_list(world, &types);
    let text = loc(
        world,
        "reflect-component-examine",
        &[("value", value.into()), ("type", list.into())],
    );
    event.push_markup(text, 0);
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Reflect>();
    world.register_data_component::<Reflective>();
    world.subscribe::<Reflect, Examined>(on_examine);
    if !side.is_server() {
        return;
    }
    world.subscribe::<Reflect, ProjectileReflectAttempt>(|world, uid, event| {
        if !event.cancelled && try_reflect_projectile(world, uid, event.projectile) {
            event.cancelled = true;
        }
    });
    world.subscribe::<Reflect, HitScanReflectAttempt>(|world, uid, event| {
        if event.reflected {
            return;
        }
        let snapshot = *event;
        if let Some(direction) = try_reflect_hitscan(world, uid, &snapshot) {
            event.direction = direction;
            event.reflected = true;
        }
    });
    world.subscribe::<Reflect, Equipped>(|world, uid, event| {
        let flags = event.slot_flags;
        if let Some(mut reflect) = world.get_mut::<Reflect>(uid) {
            reflect.in_right_place = reflect.slot_flags.has(flags);
        }
    });
    world.subscribe::<Reflect, Unequipped>(|world, uid, _| {
        if let Some(mut reflect) = world.get_mut::<Reflect>(uid) {
            reflect.in_right_place = false;
        }
    });
    world.subscribe::<Reflect, GotEquippedHand>(|world, uid, _| {
        if let Some(mut reflect) = world.get_mut::<Reflect>(uid) {
            reflect.in_right_place = reflect.reflecting_in_hands;
        }
    });
    world.subscribe::<Reflect, GotUnequippedHand>(|world, uid, _| {
        if let Some(mut reflect) = world.get_mut::<Reflect>(uid) {
            reflect.in_right_place = false;
        }
    });
}

#[cfg(test)]
mod tests;
