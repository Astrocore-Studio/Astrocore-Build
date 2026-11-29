//! Огнестрел: оружие в руке или само по себе, режимы огня (одиночный, очередь, автомат),
//! темп и очереди, разброс от отдачи, вспышка у ствола, толчок стрелка в невесомости,
//! осмотр, смена режима глаголом, запросы стрельбы от клиента. Образец — `SharedGunSystem`
//! (`AttemptShoot`, `Shoot`, `ShootProjectile`, `RefreshModifiers`, `CauseImpulse`,
//! `MuzzleFlash`, `SharedGunSystem.Interactions`), `GunSystem` сервера (`Shoot`,
//! `ShootOrThrow`, `GetRecoilAngle`, `LinearSpread`, `CreateEffect`), `GunComponent`
//! SS14 @ 2f4a2aad. Боеприпасы — `gun_ammo.rs`, излучатель — `emitter.rs`, клиент —
//! `guns_view.rs`.
//!
//! Цель выстрела клиент присылает точкой карты; сервер хранит её относительно стрелка, как
//! в SS14. Предсказания нет: звук и вспышку получают все, кто рядом, включая стрелка.
//! Время следующего выстрела (`next_fire`) хранится данными (в SS14 — со сдвигом от
//! текущего времени). Лучи — `hitscan.rs`. Неуклюжие (`ClumsyProof`) — `clumsy.rs`. Нет пока:
//! отдачи камеры.

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{EventWorldExt, GameTime, LifecycleWorldExt, MapInit, RegistryWorldExt};
use astrocore_map::{EntityCoordinates, MapCoordinates, MapWorldExt, TransformWorldExt};
use astrocore_math::{Angle, Vec2};
use astrocore_net::{
    NetEntities, NetEntity, NetEvent, NetEventWorldExt, NetRegistryWorldExt, NetTarget,
};
use astrocore_physics::{Physics, PhysicsWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::Side;
use crate::examine::{Examined, loc};
use crate::gun_ammo::{Ammo, CartridgeAmmo, ProjectileSpread, Shootable};
use crate::hands::{HandSelected, HandsWorldExt};
use crate::popups::{PopupType, PopupWorldExt};
use crate::projectiles::{PROJECTILE_SPEED, Projectile, shoot_projectile};
use crate::verbs::{GetVerbs, Verb, VerbKind};

/// Слот патронника (`ChamberSlot`).
pub const CHAMBER_SLOT: &str = "gun_chamber";
/// Слот магазина (`MagazineSlot`).
pub const MAGAZINE_SLOT: &str = "gun_magazine";
/// Пауза после смены режима, с (`InteractNextFire`).
const INTERACT_NEXT_FIRE: f64 = 0.3;
/// Щелчок пустого оружия не чаще, с (`SafetyNextFire`).
const SAFETY_NEXT_FIRE: f64 = 0.5;
pub(crate) const AMMO_EXAMINE_COLOR: &str = "yellow";
const FIRE_RATE_EXAMINE_COLOR: &str = "yellow";
const MODE_EXAMINE_COLOR: &str = "cyan";

/// Режим огня (`SelectiveFire`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
pub enum SelectiveFire {
    #[default]
    SemiAuto,
    Burst,
    FullAuto,
}

impl SelectiveFire {
    pub const ALL: [SelectiveFire; 3] = [Self::SemiAuto, Self::Burst, Self::FullAuto];

    fn bit(self) -> u8 {
        match self {
            Self::SemiAuto => 1,
            Self::Burst => 2,
            Self::FullAuto => 4,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::SemiAuto => "SemiAuto",
            Self::Burst => "Burst",
            Self::FullAuto => "FullAuto",
        }
    }
}

/// Набор режимов (флаги `SelectiveFire`): в данных — один режим или список.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FireModes(u8);

impl FireModes {
    pub fn only(mode: SelectiveFire) -> Self {
        Self(mode.bit())
    }

    pub fn contains(self, mode: SelectiveFire) -> bool {
        self.0 & mode.bit() != 0
    }

    pub fn modes(self) -> impl Iterator<Item = SelectiveFire> {
        SelectiveFire::ALL
            .into_iter()
            .filter(move |m| self.contains(*m))
    }
}

impl Default for FireModes {
    fn default() -> Self {
        Self::only(SelectiveFire::SemiAuto)
    }
}

impl Serialize for FireModes {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let modes: Vec<SelectiveFire> = self.modes().collect();
        modes.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for FireModes {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            One(SelectiveFire),
            Many(Vec<SelectiveFire>),
        }
        let modes = match Raw::deserialize(deserializer)? {
            Raw::One(mode) => vec![mode],
            Raw::Many(modes) => modes,
        };
        Ok(Self(modes.into_iter().fold(0, |bits, m| bits | m.bit())))
    }
}

fn default_gunshot() -> Option<SoundSpecifier> {
    Some(SoundSpecifier::path("/Audio/Weapons/Guns/Gunshots/smg.ogg"))
}
fn default_empty() -> Option<SoundSpecifier> {
    Some(SoundSpecifier::path("/Audio/Weapons/Guns/Empty/empty.ogg"))
}
fn default_mode() -> Option<SoundSpecifier> {
    Some(SoundSpecifier::path(
        "/Audio/Weapons/Guns/Misc/selector.ogg",
    ))
}
fn one() -> f32 {
    1.0
}
fn yes() -> bool {
    true
}
fn three() -> u32 {
    3
}
fn burst_cooldown() -> f64 {
    0.25
}
fn eight() -> f32 {
    8.0
}
fn speed() -> f32 {
    PROJECTILE_SPEED
}
fn down() -> Vec2 {
    Vec2::new(0.0, -1.0)
}
fn angle_increase() -> Angle {
    Angle::degrees(0.5)
}
fn angle_decay() -> Angle {
    Angle::degrees(4.0)
}
fn max_angle() -> Angle {
    Angle::degrees(2.0)
}
fn min_angle() -> Angle {
    Angle::degrees(1.0)
}

/// Оружие (`GunComponent`). Поля `*_modified` — после событий модификаторов.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Gun {
    #[serde(default = "default_gunshot")]
    pub sound_gunshot: Option<SoundSpecifier>,
    #[serde(default)]
    pub sound_gunshot_modified: Option<SoundSpecifier>,
    #[serde(default = "default_empty")]
    pub sound_empty: Option<SoundSpecifier>,
    #[serde(default = "default_mode")]
    pub sound_mode: Option<SoundSpecifier>,
    #[serde(default = "one")]
    pub camera_recoil_scalar: f32,
    #[serde(default = "one")]
    pub camera_recoil_scalar_modified: f32,
    /// Время прошлого выстрела, с.
    #[serde(default)]
    pub last_fire: f64,
    /// Нынешний разброс.
    #[serde(default)]
    pub current_angle: Angle,
    #[serde(default = "angle_increase")]
    pub angle_increase: Angle,
    #[serde(default)]
    pub angle_increase_modified: Angle,
    /// Спад разброса в секунду.
    #[serde(default = "angle_decay")]
    pub angle_decay: Angle,
    #[serde(default)]
    pub angle_decay_modified: Angle,
    #[serde(default = "max_angle")]
    pub max_angle: Angle,
    #[serde(default)]
    pub max_angle_modified: Angle,
    #[serde(default = "min_angle")]
    pub min_angle: Angle,
    #[serde(default)]
    pub min_angle_modified: Angle,
    /// Стреляет левой кнопкой (иначе правой).
    #[serde(default = "yes")]
    pub use_key: bool,
    #[serde(skip)]
    pub shoot_coordinates: Option<EntityCoordinates>,
    #[serde(skip)]
    pub target: Option<Entity>,
    #[serde(default = "three")]
    pub shots_per_burst: u32,
    #[serde(default = "three")]
    pub shots_per_burst_modified: u32,
    /// Пауза после очереди, с.
    #[serde(default = "burst_cooldown")]
    pub burst_cooldown: f64,
    /// Выстрелов в секунду внутри очереди.
    #[serde(default = "eight")]
    pub burst_fire_rate: f32,
    #[serde(default)]
    pub burst_activated: bool,
    #[serde(default)]
    pub burst_shots_count: u32,
    /// Выстрелов с начала нажатия.
    #[serde(default)]
    pub shot_counter: u32,
    #[serde(default = "eight")]
    pub fire_rate: f32,
    #[serde(default)]
    pub fire_rate_modified: f32,
    /// Взял в руку — пауза перед выстрелом.
    #[serde(default = "yes")]
    pub reset_on_hand_selected: bool,
    #[serde(default = "speed")]
    pub projectile_speed: f32,
    #[serde(default)]
    pub projectile_speed_modified: f32,
    /// Когда можно стрелять, с.
    #[serde(default)]
    pub next_fire: f64,
    #[serde(default)]
    pub available_modes: FireModes,
    #[serde(default)]
    pub selected_mode: SelectiveFire,
    #[serde(default = "yes")]
    pub show_examine_text: bool,
    #[serde(default)]
    pub clumsy_proof: bool,
    /// Куда стреляет оружие без стрелка, в своих осях.
    #[serde(default = "down")]
    pub default_direction: Vec2,
}

/// Можно ли стрелять (`ShotAttemptedEvent`). На оружии, затем на стрелке.
#[derive(Debug, Clone, Copy)]
pub struct ShotAttempted {
    pub user: Entity,
    pub used: Entity,
    pub cancelled: bool,
}

/// Перед выстрелом, после темпа (`AttemptShootEvent`). На оружии. `throw_items` —
/// боеприпасы не стреляют, а летят брошенными (пневмопушка).
#[derive(Debug, Clone)]
pub struct AttemptShoot {
    pub user: Entity,
    pub message: Option<String>,
    pub cancelled: bool,
    pub throw_items: bool,
}

/// Взять боеприпасы (`TakeAmmoEvent`). На оружии.
#[derive(Debug, Clone)]
pub struct TakeAmmo {
    pub shots: u32,
    pub ammo: Vec<(Option<Entity>, Shootable)>,
    /// Почему пусто — вместо «магазин пуст».
    pub reason: Option<String>,
    pub coordinates: EntityCoordinates,
    pub user: Option<Entity>,
}

/// Сколько боеприпасов (`GetAmmoCountEvent`). На оружии или магазине.
#[derive(Debug, Clone, Copy, Default)]
pub struct GetAmmoCount {
    pub count: u32,
    pub capacity: u32,
}

/// Выстрел из пустого (`OnEmptyGunShotEvent`). На оружии.
#[derive(Debug, Clone, Copy)]
pub struct OnEmptyGunShot {
    pub user: Entity,
}

/// Выстрел сделан (`GunShotEvent`). На оружии.
#[derive(Debug, Clone)]
pub struct GunShot {
    pub user: Entity,
    pub ammo: Vec<(Option<Entity>, Shootable)>,
}

/// Толкнуть ли стрелка (`ShooterImpulseEvent`). На стрелке.
#[derive(Debug, Clone, Copy, Default)]
pub struct ShooterImpulse {
    pub push: bool,
}

/// Перед выстрелом — стрелку (`SelfBeforeGunShotEvent`): можно отменить.
#[derive(Debug, Clone)]
pub struct SelfBeforeGunShot {
    pub shooter: Entity,
    pub gun: Entity,
    pub ammo: Vec<(Option<Entity>, Shootable)>,
    pub cancelled: bool,
}

/// Снаряды вылетели (`AmmoShotEvent`). На патроне и на оружии.
#[derive(Debug, Clone, Default)]
pub struct AmmoShot {
    pub fired_projectiles: Vec<Entity>,
}

/// Луч хитскана (`HitscanTraceEvent`). На сущности боеприпаса.
#[derive(Debug, Clone)]
pub struct HitscanTrace {
    pub from: EntityCoordinates,
    pub shot_direction: Vec2,
    pub gun: Entity,
    pub shooter: Option<Entity>,
    pub target: Option<Entity>,
}

/// Разброс дроби (`GunGetAmmoSpreadEvent`). На оружии.
#[derive(Debug, Clone, Copy)]
pub struct GunGetAmmoSpread {
    pub spread: Angle,
}

/// Можно ли вспышку (`GunMuzzleFlashAttemptEvent`). На оружии.
#[derive(Debug, Clone, Copy, Default)]
pub struct GunMuzzleFlashAttempt {
    pub cancelled: bool,
}

/// Модификаторы оружия (`GunRefreshModifiersEvent`). На оружии.
#[derive(Debug, Clone)]
pub struct GunRefreshModifiers {
    pub gun: Entity,
    pub sound_gunshot: Option<SoundSpecifier>,
    pub camera_recoil_scalar: f32,
    pub angle_increase: Angle,
    pub angle_decay: Angle,
    pub max_angle: Angle,
    pub min_angle: Angle,
    pub shots_per_burst: u32,
    pub fire_rate: f32,
    pub projectile_speed: f32,
}

/// Вспышка у ствола (`MuzzleFlashEvent`). Сервер → клиенты.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MuzzleFlash {
    pub uid: NetEntity,
    pub prototype: String,
    pub angle: Angle,
}

/// Клиент стреляет (`RequestShootEvent`). Точка — на карте.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RequestShoot {
    pub gun: NetEntity,
    pub coordinates: (astrocore_map::MapId, Vec2, i16),
    pub target: Option<NetEntity>,
    /// Удержание кнопки стреляет и в одиночном режиме.
    pub continuous: bool,
}

/// Клиент отпустил кнопку (`RequestStopShootEvent`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RequestStopShoot {
    pub gun: NetEntity,
}

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

/// Угол вектора по оси X (`Vector2.ToAngle` Robust).
fn to_angle(vec: Vec2) -> f32 {
    vec.y.atan2(vec.x)
}

/// Единичный вектор угла от оси X (`Angle.ToVec` Robust).
fn to_vec(theta: f32) -> Vec2 {
    Vec2::new(theta.cos(), theta.sin())
}

/// Оружие в активной руке или сама сущность (`TryGetGun`).
pub fn try_get_gun(world: &World, entity: Entity) -> Option<Entity> {
    if let Some(held) = world.active_item(entity)
        && world.get::<Gun>(held).is_some()
    {
        return Some(held);
    }
    world.get::<Gun>(entity).is_some().then_some(entity)
}

/// Можно ли стрелять сейчас по времени (`CanShoot`).
pub fn can_shoot(world: &World, gun: Entity) -> bool {
    world
        .get::<Gun>(gun)
        .is_some_and(|g| g.next_fire <= now(world))
}

/// Точка карты в координатах сущности (`ToCoordinates`).
pub fn to_coordinates(
    world: &World,
    relative: Entity,
    at: MapCoordinates,
) -> Option<EntityCoordinates> {
    let transform = world.world_transform(relative)?;
    Some(EntityCoordinates::on_level(
        relative,
        transform.to_local(at.position),
        0,
    ))
}

/// Выстрелить по точке (`AttemptShoot(user, gun, coordinates, target)`): счётчик
/// выстрелов сбрасывается после каждой попытки.
pub fn attempt_shoot_at(
    world: &mut World,
    user: Entity,
    gun: Entity,
    to: EntityCoordinates,
    target: Option<Entity>,
) -> bool {
    if let Some(mut component) = world.get_mut::<Gun>(gun) {
        component.shoot_coordinates = Some(to);
        component.target = target;
    }
    let result = attempt_shoot(world, user, gun);
    if let Some(mut component) = world.get_mut::<Gun>(gun) {
        component.shot_counter = 0;
    }
    result
}

/// Выстрелить по направлению оружия (`AttemptShoot(gun)`): оружие само себе стрелок.
pub fn attempt_shoot_self(world: &mut World, gun: Entity) -> bool {
    let Some(direction) = world.get::<Gun>(gun).map(|g| g.default_direction) else {
        return false;
    };
    if let Some(mut component) = world.get_mut::<Gun>(gun) {
        component.shoot_coordinates = Some(EntityCoordinates::new(gun, direction));
    }
    let result = attempt_shoot(world, gun, gun);
    if let Some(mut component) = world.get_mut::<Gun>(gun) {
        component.shot_counter = 0;
    }
    result
}

fn attempt_shoot(world: &mut World, user: Entity, gun: Entity) -> bool {
    let Some(mut component) = world.get::<Gun>(gun).cloned() else {
        return false;
    };
    if component.fire_rate_modified <= 0.0
        || !crate::action_blocker::can_attack(world, user, None, Some(gun), false)
    {
        return false;
    }
    let Some(to) = component.shoot_coordinates else {
        return false;
    };
    let time = now(world);
    let mut prevention = ShotAttempted {
        user,
        used: gun,
        cancelled: false,
    };
    world.raise(gun, &mut prevention);
    if prevention.cancelled {
        return false;
    }
    world.raise(user, &mut prevention);
    if prevention.cancelled {
        return false;
    }
    // Щелчок пустого автомата — но не в очереди.
    if component.next_fire > time {
        return false;
    }
    let mut fire_rate = 1.0 / f64::from(component.fire_rate_modified);
    if component.selected_mode == SelectiveFire::Burst || component.burst_activated {
        fire_rate = 1.0 / f64::from(component.burst_fire_rate);
    }
    // Первый выстрел.
    if component.next_fire < time - fire_rate
        || component.shot_counter == 0 && component.next_fire < time
    {
        component.next_fire = time;
    }
    let mut shots = 0u32;
    let last_fire = component.next_fire;
    while component.next_fire <= time {
        component.next_fire += fire_rate;
        shots += 1;
    }
    // Сколько можно на деле: по режиму.
    if !component.burst_activated {
        match component.selected_mode {
            SelectiveFire::SemiAuto => {
                shots = shots.min(1u32.saturating_sub(component.shot_counter));
            }
            SelectiveFire::Burst => {
                shots = shots.min(
                    component
                        .shots_per_burst_modified
                        .saturating_sub(component.shot_counter),
                );
            }
            SelectiveFire::FullAuto => {}
        }
    } else {
        shots = shots.min(
            component
                .shots_per_burst_modified
                .saturating_sub(component.shot_counter),
        );
    }
    world.entity_mut(gun).insert(component.clone());
    let mut attempt = AttemptShoot {
        user,
        message: None,
        cancelled: false,
        throw_items: false,
    };
    world.raise(gun, &mut attempt);
    if attempt.cancelled {
        if let Some(message) = &attempt.message {
            world.popup_entity_for(message, gun, user, PopupType::Small);
        }
        if let Some(mut gun) = world.get_mut::<Gun>(gun) {
            gun.burst_activated = false;
            gun.burst_shots_count = 0;
            gun.next_fire = (last_fire + SAFETY_NEXT_FIRE).max(gun.next_fire);
        }
        return false;
    }
    let Some(from) = world.coordinates(user) else {
        return false;
    };
    // Взять боеприпасы.
    let mut take = TakeAmmo {
        shots,
        ammo: Vec::new(),
        reason: None,
        coordinates: from,
        user: Some(user),
    };
    if shots > 0 {
        world.raise(gun, &mut take);
    }
    // Счётчик растёт и без выстрела: не спамить щелчками в одиночном и очереди.
    let Some(mut component) = world.get::<Gun>(gun).cloned() else {
        return false;
    };
    component.shot_counter += shots;
    if take.ammo.is_empty() {
        component.burst_activated = false;
        component.burst_shots_count = 0;
        component.next_fire += component.burst_cooldown;
        world.entity_mut(gun).insert(component);
        world.raise(gun, &mut OnEmptyGunShot { user });
        if shots > 0 {
            let text = take
                .reason
                .unwrap_or_else(|| loc(world, "gun-magazine-fired-empty", &[]));
            world.popup_cursor(&text, user, PopupType::Small);
            let sound = world.get_mut::<Gun>(gun).and_then(|mut gun| {
                gun.next_fire = (last_fire + SAFETY_NEXT_FIRE).max(gun.next_fire);
                gun.sound_empty.clone()
            });
            if let Some(sound) = sound {
                world.play_entity(&sound, gun, None);
            }
        }
        return false;
    }
    // Очередь.
    if component.selected_mode == SelectiveFire::Burst {
        component.burst_activated = true;
    }
    if component.burst_activated {
        component.burst_shots_count += shots;
        if component.burst_shots_count >= component.shots_per_burst_modified {
            component.next_fire += component.burst_cooldown;
            component.burst_activated = false;
            component.burst_shots_count = 0;
        }
    }
    world.entity_mut(gun).insert(component);
    let ammo = take.ammo;
    let user_impulse = shoot(
        world,
        gun,
        ammo.clone(),
        from,
        to,
        Some(user),
        attempt.throw_items,
    );
    world.raise(gun, &mut GunShot { user, ammo });
    if !user_impulse || world.get::<Physics>(user).is_none() {
        return true;
    }
    let mut shooter = ShooterImpulse::default();
    world.raise(user, &mut shooter);
    if shooter.push {
        cause_impulse(world, from, to, user);
    }
    true
}

/// Отдача стрелку (`CauseImpulse`).
pub fn cause_impulse(
    world: &mut World,
    from: EntityCoordinates,
    to: EntityCoordinates,
    user: Entity,
) {
    let (Some(from), Some(to)) = (world.to_map_coordinates(from), world.to_map_coordinates(to))
    else {
        return;
    };
    let direction = (to.position - from.position).normalize_or_zero();
    const IMPULSE_STRENGTH: f32 = 25.0;
    world.apply_linear_impulse(user, -direction * IMPULSE_STRENGTH);
}

/// Выстрелить боеприпасами (`GunSystem.Shoot` сервера); `false` — без отдачи стрелку.
pub fn shoot(
    world: &mut World,
    gun: Entity,
    ammo: Vec<(Option<Entity>, Shootable)>,
    from: EntityCoordinates,
    to: EntityCoordinates,
    user: Option<Entity>,
    throw_items: bool,
) -> bool {
    let mut user_impulse = true;
    if let Some(user) = user {
        let mut before = SelfBeforeGunShot {
            shooter: user,
            gun,
            ammo: ammo.clone(),
            cancelled: false,
        };
        world.raise(user, &mut before);
        if before.cancelled {
            return false;
        }
    }
    let (Some(from_map), Some(to_map)) =
        (world.to_map_coordinates(from), world.to_map_coordinates(to))
    else {
        return user_impulse;
    };
    let map_direction = to_map.position - from_map.position;
    let map_angle = to_angle(map_direction);
    let time = now(world);
    let angle = recoil_angle(world, gun, time, map_angle);
    // Снаряд появляется на гриде под стрелком, иначе на карте.
    let Some(from_entity) = world.snap_to_grid_or_map(from_map) else {
        return user_impulse;
    };
    // Направление с учётом отдачи.
    let map_direction = to_vec(angle) * map_direction.length();
    let gun_velocity = world
        .get::<Physics>(from_entity.parent)
        .map_or(Vec2::ZERO, |b| b.linear_velocity);
    let mut shot_projectiles = Vec::with_capacity(ammo.len());
    let sound = world
        .get::<Gun>(gun)
        .and_then(|g| g.sound_gunshot_modified.clone());
    for (entity, shootable) in ammo {
        // Пневмопушка не стреляет, а бросает.
        if throw_items && let Some(entity) = entity {
            shoot_or_throw(world, entity, map_direction, gun_velocity, gun, user);
            continue;
        }
        match shootable {
            Shootable::Cartridge => {
                let Some(entity) = entity else {
                    continue;
                };
                let Some(cartridge) = world.get::<CartridgeAmmo>(entity).cloned() else {
                    continue;
                };
                if !cartridge.spent {
                    if let Ok(uid) = astrocore_map::SpawnWorldExt::spawn_attached(
                        world,
                        &cartridge.prototype,
                        from_entity,
                    ) {
                        create_and_fire(
                            world,
                            gun,
                            uid,
                            cartridge.muzzle_flash.as_deref(),
                            map_angle,
                            map_direction,
                            gun_velocity,
                            from_entity,
                            user,
                            &mut shot_projectiles,
                            sound.as_ref(),
                        );
                    }
                    world.raise(
                        entity,
                        &mut AmmoShot {
                            fired_projectiles: shot_projectiles.clone(),
                        },
                    );
                    crate::gun_ammo::set_cartridge_spent(world, entity, true);
                    if cartridge.delete_on_spawn {
                        world.queue_delete(entity);
                    }
                } else {
                    user_impulse = false;
                    if let Some(sound) = world.get::<Gun>(gun).and_then(|g| g.sound_empty.clone()) {
                        world.play_entity(&sound, gun, None);
                    }
                }
                // Гильза вылетает, если оружие её не держит.
                if !cartridge.delete_on_spawn
                    && world.is_alive(entity)
                    && astrocore_map::ContainerWorldExt::containing_container(world, entity)
                        .is_none()
                {
                    crate::gun_ammo::eject_cartridge(world, entity, Some(Angle(angle)), true);
                }
            }
            Shootable::Ammo => {
                let Some(entity) = entity else {
                    continue;
                };
                let flash = world
                    .get::<Ammo>(entity)
                    .and_then(|a| a.muzzle_flash.clone());
                create_and_fire(
                    world,
                    gun,
                    entity,
                    flash.as_deref(),
                    map_angle,
                    map_direction,
                    gun_velocity,
                    from_entity,
                    user,
                    &mut shot_projectiles,
                    sound.as_ref(),
                );
            }
            Shootable::Hitscan => {
                let Some(entity) = entity else {
                    continue;
                };
                let target = world.get::<Gun>(gun).and_then(|g| g.target);
                world.raise(
                    entity,
                    &mut HitscanTrace {
                        from,
                        shot_direction: map_direction.normalize_or_zero(),
                        gun,
                        shooter: user,
                        target,
                    },
                );
                world.queue_delete(entity);
                if let Some(sound) = &sound {
                    world.play_entity(sound, gun, None);
                }
            }
        }
    }
    world.raise(
        gun,
        &mut AmmoShot {
            fired_projectiles: shot_projectiles,
        },
    );
    user_impulse
}

/// Снаряды одного боеприпаса: дробь веером, иначе один (`CreateAndFireProjectiles`).
#[allow(clippy::too_many_arguments)]
fn create_and_fire(
    world: &mut World,
    gun: Entity,
    ammo: Entity,
    muzzle_flash: Option<&str>,
    map_angle: f32,
    map_direction: Vec2,
    gun_velocity: Vec2,
    from: EntityCoordinates,
    user: Option<Entity>,
    shot: &mut Vec<Entity>,
    sound: Option<&SoundSpecifier>,
) {
    if let Some(spread) = world.get::<ProjectileSpread>(ammo).cloned() {
        let mut event = GunGetAmmoSpread {
            spread: spread.spread,
        };
        world.raise(gun, &mut event);
        let half = event.spread.0 / 2.0;
        let angles = linear_spread(map_angle - half, map_angle + half, spread.count);
        shoot_or_throw(world, ammo, to_vec(angles[0]), gun_velocity, gun, user);
        shot.push(ammo);
        for angle in angles.iter().skip(1) {
            if let Ok(pellet) =
                astrocore_map::SpawnWorldExt::spawn_attached(world, &spread.proto, from)
            {
                shoot_or_throw(world, pellet, to_vec(*angle), gun_velocity, gun, user);
                shot.push(pellet);
            }
        }
    } else {
        shoot_or_throw(world, ammo, map_direction, gun_velocity, gun, user);
        shot.push(ammo);
    }
    muzzle_flash_effect(
        world,
        gun,
        muzzle_flash,
        Angle(to_angle(map_direction)),
        user,
    );
    if let Some(sound) = sound {
        world.play_entity(sound, gun, None);
    }
}

/// Выстрелить снарядом или бросить предмет (`ShootOrThrow`).
fn shoot_or_throw(
    world: &mut World,
    uid: Entity,
    map_direction: Vec2,
    gun_velocity: Vec2,
    gun: Entity,
    user: Option<Entity>,
) {
    // Снаряд пущен в цель под курсором (`TargetedProjectile`).
    if let Some(target) = world.get::<Gun>(gun).and_then(|g| g.target)
        && world.is_alive(target)
    {
        world
            .entity_mut(uid)
            .insert(crate::projectiles::TargetedProjectile { target });
    }
    let speed = world
        .get::<Gun>(gun)
        .map_or(PROJECTILE_SPEED, |g| g.projectile_speed_modified);
    if world.get::<Projectile>(uid).is_none() {
        crate::gun_ammo::remove_shootable(world, uid);
        crate::throwing::try_throw(world, uid, map_direction, speed, user, true);
        return;
    }
    shoot_projectile(
        world,
        uid,
        map_direction,
        gun_velocity,
        Some(gun),
        user,
        speed,
    );
}

/// Равномерные углы от `start` до `end` (`LinearSpread`).
pub fn linear_spread(start: f32, end: f32, intervals: u32) -> Vec<f32> {
    if intervals <= 1 {
        return vec![start];
    }
    (0..intervals)
        .map(|i| start + (end - start) * i as f32 / (intervals - 1) as f32)
        .collect()
}

/// Угол выстрела с разбросом от отдачи (`GetRecoilAngle`).
fn recoil_angle(world: &mut World, gun: Entity, time: f64, direction: f32) -> f32 {
    let Some(mut component) = world.get::<Gun>(gun).cloned() else {
        return direction;
    };
    let since_last = (time - component.last_fire) as f32;
    let theta = (component.current_angle.0 + component.angle_increase_modified.0
        - component.angle_decay_modified.0 * since_last)
        .clamp(
            component.min_angle_modified.0,
            component
                .max_angle_modified
                .0
                .max(component.min_angle_modified.0),
        );
    component.current_angle = Angle(theta);
    component.last_fire = component.next_fire;
    world.entity_mut(gun).insert(component);
    let random = crate::random::random(world).next_f32() - 0.5;
    direction + theta * random
}

/// Вспышка у ствола (`MuzzleFlash`, `CreateEffect`): событие всем, кто видит оружие.
fn muzzle_flash_effect(
    world: &mut World,
    gun: Entity,
    prototype: Option<&str>,
    world_angle: Angle,
    _user: Option<Entity>,
) {
    let mut attempt = GunMuzzleFlashAttempt::default();
    world.raise(gun, &mut attempt);
    let Some(prototype) = prototype else {
        return;
    };
    if attempt.cancelled {
        return;
    }
    let (Some(uid), Some(at)) = (
        world.get::<NetEntity>(gun).copied(),
        world.map_coordinates(gun),
    ) else {
        return;
    };
    let event = MuzzleFlash {
        uid,
        prototype: prototype.to_owned(),
        angle: world_angle,
    };
    for session in crate::popups::sessions_seeing(world, at) {
        world.send_net_event(NetTarget::Session(session), &event);
    }
}

/// Пересчитать модификаторы (`RefreshModifiers`).
pub fn refresh_modifiers(world: &mut World, gun: Entity) {
    let Some(component) = world.get::<Gun>(gun).cloned() else {
        return;
    };
    let mut event = GunRefreshModifiers {
        gun,
        sound_gunshot: component.sound_gunshot.clone(),
        camera_recoil_scalar: component.camera_recoil_scalar,
        angle_increase: component.angle_increase,
        angle_decay: component.angle_decay,
        max_angle: component.max_angle,
        min_angle: component.min_angle,
        shots_per_burst: component.shots_per_burst,
        fire_rate: component.fire_rate,
        projectile_speed: component.projectile_speed,
    };
    world.raise(gun, &mut event);
    if let Some(mut component) = world.get_mut::<Gun>(gun) {
        component.sound_gunshot_modified = event.sound_gunshot;
        component.camera_recoil_scalar_modified = event.camera_recoil_scalar;
        component.angle_increase_modified = event.angle_increase;
        component.angle_decay_modified = event.angle_decay;
        component.max_angle_modified = event.max_angle;
        component.min_angle_modified = event.min_angle;
        component.shots_per_burst_modified = event.shots_per_burst;
        component.fire_rate_modified = event.fire_rate;
        component.projectile_speed_modified = event.projectile_speed;
    }
}

/// Сколько боеприпасов у оружия или магазина (`GetAmmoCount`).
pub fn ammo_count(world: &mut World, uid: Entity) -> GetAmmoCount {
    let mut event = GetAmmoCount::default();
    world.raise(uid, &mut event);
    event
}

// Взаимодействия.

fn mode_name(world: &World, mode: SelectiveFire) -> String {
    loc(world, &format!("gun-{}", mode.name()), &[])
}

fn on_examine(world: &mut World, gun: Entity, event: &mut Examined) {
    let Some(component) = world.get::<Gun>(gun).cloned() else {
        return;
    };
    if !event.is_in_details_range || !component.show_examine_text {
        return;
    }
    let mode = mode_name(world, component.selected_mode);
    let text = loc(
        world,
        "gun-selected-mode-examine",
        &[("color", MODE_EXAMINE_COLOR.into()), ("mode", mode.into())],
    );
    event.push_markup(text, 0);
    let text = loc(
        world,
        "gun-fire-rate-examine",
        &[
            ("color", FIRE_RATE_EXAMINE_COLOR.into()),
            (
                "fireRate",
                format!("{:.1}", component.fire_rate_modified).into(),
            ),
        ],
    );
    event.push_markup(text, 0);
}

/// Следующий доступный режим (`GetNextMode`).
fn next_mode(component: &Gun) -> SelectiveFire {
    let modes: Vec<SelectiveFire> = component.available_modes.modes().collect();
    let index = modes
        .iter()
        .position(|m| *m == component.selected_mode)
        .map_or(0, |i| i + 1);
    modes
        .get(index % modes.len().max(1))
        .copied()
        .unwrap_or(component.selected_mode)
}

/// Выбрать режим (`SelectFire`).
pub fn select_fire(world: &mut World, gun: Entity, fire: SelectiveFire, user: Option<Entity>) {
    let time = now(world);
    let Some(mut component) = world.get_mut::<Gun>(gun) else {
        return;
    };
    if component.selected_mode == fire {
        return;
    }
    component.selected_mode = fire;
    if component.next_fire < time {
        component.next_fire = time + INTERACT_NEXT_FIRE;
    } else {
        component.next_fire += INTERACT_NEXT_FIRE;
    }
    let sound = component.sound_mode.clone();
    if let Some(sound) = sound {
        world.play_entity(&sound, gun, None);
    }
    if let Some(user) = user {
        let mode = mode_name(world, fire);
        let text = loc(world, "gun-selected-mode", &[("mode", mode.into())]);
        world.popup_entity_for(&text, gun, user, PopupType::Small);
    }
}

/// Сменить режим на следующий (`CycleFire`).
pub fn cycle_fire(world: &mut World, gun: Entity, user: Option<Entity>) {
    let Some(component) = world.get::<Gun>(gun) else {
        return;
    };
    if component.available_modes == FireModes::only(component.selected_mode) {
        return;
    }
    let next = next_mode(component);
    select_fire(world, gun, next, user);
}

fn on_alt_verb(world: &mut World, gun: Entity, event: &mut GetVerbs) {
    if event.kind != VerbKind::Alternative
        || !event.can_access
        || !event.can_interact
        || !event.can_complex_interact
        || world.get::<crate::hands::Hands>(event.user).is_none()
    {
        return;
    }
    let Some(component) = world.get::<Gun>(gun) else {
        return;
    };
    if component.available_modes == FireModes::only(component.selected_mode) {
        return;
    }
    let next = next_mode(component);
    let mode = mode_name(world, next);
    let text = loc(world, "gun-selector-verb", &[("mode", mode.into())]);
    let user = event.user;
    let mut verb = Verb::new(VerbKind::Alternative, text, move |world| {
        select_fire(world, gun, next, Some(user));
    });
    verb.icon = Some("/Textures/Interface/VerbIcons/fold.svg.192dpi.png".into());
    event.verbs.push(verb);
}

/// Взял в руку — пауза (`OnGunSelected`).
fn on_gun_selected(world: &mut World, gun: Entity, _event: &mut HandSelected) {
    let time = now(world);
    let Some(mut component) = world.get_mut::<Gun>(gun) else {
        return;
    };
    if component.fire_rate_modified <= 0.0 || !component.reset_on_hand_selected {
        return;
    }
    let delay = 1.0 / f64::from(component.fire_rate_modified);
    let minimum = time + delay;
    if minimum < component.next_fire {
        return;
    }
    component.next_fire = minimum;
}

/// Удар оружием откладывает выстрел (`OnGunMelee`).
fn on_gun_melee(world: &mut World, gun: Entity, _event: &mut crate::combat::MeleeHit) {
    let Some(next_attack) = world
        .get::<crate::combat::MeleeWeapon>(gun)
        .map(|m| m.next_attack)
    else {
        return;
    };
    if let Some(mut component) = world.get_mut::<Gun>(gun)
        && next_attack > component.next_fire
    {
        component.next_fire = next_attack;
    }
}

/// Выстрел откладывает удар (`OnMeleeShot`).
fn on_melee_shot(world: &mut World, gun: Entity, _event: &mut GunShot) {
    let Some(next_fire) = world.get::<Gun>(gun).map(|g| g.next_fire) else {
        return;
    };
    if let Some(mut melee) = world.get_mut::<crate::combat::MeleeWeapon>(gun)
        && next_fire > melee.next_attack
    {
        melee.next_attack = next_fire;
    }
}

fn on_shoot_request(world: &mut World, event: &mut NetEvent<RequestShoot>) {
    let Some(user) = crate::hands::player(world, event.session) else {
        return;
    };
    if !crate::combat::CombatWorldExt::is_in_combat_mode(world, user) {
        return;
    }
    let Some(gun) = try_get_gun(world, user) else {
        return;
    };
    let requested = world
        .get_resource::<NetEntities>()
        .and_then(|n| n.entity(event.event.gun));
    if requested != Some(gun) {
        return;
    }
    let (map, position, z) = event.event.coordinates;
    let Some(to) = to_coordinates(world, user, MapCoordinates { map, position, z }) else {
        return;
    };
    let target = event
        .event
        .target
        .and_then(|n| world.get_resource::<NetEntities>()?.entity(n));
    if let Some(mut component) = world.get_mut::<Gun>(gun) {
        component.shoot_coordinates = Some(to);
        component.target = target;
    }
    attempt_shoot(world, user, gun);
    if event.event.continuous
        && let Some(mut component) = world.get_mut::<Gun>(gun)
    {
        component.shot_counter = 0;
    }
}

fn on_stop_shoot_request(world: &mut World, event: &mut NetEvent<RequestStopShoot>) {
    let Some(user) = crate::hands::player(world, event.session) else {
        return;
    };
    let requested = world
        .get_resource::<NetEntities>()
        .and_then(|n| n.entity(event.event.gun));
    let Some(gun) = try_get_gun(world, user) else {
        return;
    };
    if requested != Some(gun) {
        return;
    }
    // Перестал стрелять (`StopShooting`).
    if let Some(mut component) = world.get_mut::<Gun>(gun)
        && component.shot_counter != 0
    {
        component.shot_counter = 0;
        component.shoot_coordinates = None;
        component.target = None;
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Gun>();
    world.register_net_serde::<Gun>();
    world.register_net_event::<MuzzleFlash>();
    world.register_net_event::<RequestShoot>();
    world.register_net_event::<RequestStopShoot>();
    crate::gun_ammo::install(world, side);
    crate::gun_magazine::install(world, side);
    crate::gun_battery::install(world, side);
    crate::hitscan::install(world, side);
    crate::reflect::install(world, side);
    crate::emitter::install(world, side);
    world.subscribe::<Gun, Examined>(on_examine);
    if !side.is_server() {
        return;
    }
    world.subscribe_net_event::<RequestShoot>(on_shoot_request);
    world.subscribe_net_event::<RequestStopShoot>(on_stop_shoot_request);
    world.subscribe::<Gun, MapInit>(|world, gun, _| refresh_modifiers(world, gun));
    world.subscribe::<Gun, GetVerbs>(on_alt_verb);
    world.subscribe::<Gun, HandSelected>(on_gun_selected);
    world.subscribe::<Gun, crate::combat::MeleeHit>(on_gun_melee);
    world.subscribe::<crate::combat::MeleeWeapon, GunShot>(on_melee_shot);
}

#[cfg(test)]
mod tests;
