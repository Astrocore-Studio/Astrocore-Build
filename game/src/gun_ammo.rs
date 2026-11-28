//! Боеприпасы оружия: патроны и гильзы, снаряды-боеприпасы, дробь, бесконечные и
//! считаемые запасы (`BasicEntityAmmoProvider`), обоймы и трубчатые магазины
//! (`BallisticAmmoProvider`: зарядка патронами, передёргивание, перекладывание из
//! коробки). Образец — `SharedGunSystem.Cartridges`, `SharedGunSystem.BasicEntity`,
//! `SharedGunSystem.Ballistic`, `GunSystem.Ballistic` сервера (`Cycle`), `EjectCartridge`,
//! `EnsureShootable`, `SetCartridgeSpent`, `AmmoComponent`, `CartridgeAmmoComponent`,
//! `ProjectileSpreadComponent`, `BasicEntityAmmoProviderComponent`,
//! `BallisticAmmoProviderComponent` SS14 @ 2f4a2aad.
//!
//! Патроны обоймы — содержимое контейнера `ballistic-ammo` (в SS14 ещё и список
//! `Entities`, копия того же). Нет пока: самозарядки (`BallisticAmmoSelfRefiller`),
//! урона снаряда при осмотре патрона.

use astrocore_audio::{AudioParams, AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{
    ComponentInit, EventWorldExt, GameTime, LifecycleWorldExt, MapInit, RegistryWorldExt,
};
use astrocore_map::{
    ContainerKind, ContainerWorldExt, EntityCoordinates, MapCoordinates, MapWorldExt,
    SpawnWorldExt, TransformWorldExt,
};
use astrocore_math::{Angle, Vec2};
use astrocore_net::{AppearanceWorldExt, NetRegistryWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::do_after::{DoAfterArgs, DoAfterDone, DoAfterWorldExt};
use crate::examine::{Examined, loc};
use crate::guns::{AMMO_EXAMINE_COLOR, GetAmmoCount, Gun, TakeAmmo};
use crate::interaction::{AfterInteract, InteractUsing, InteractionWorldExt, UseInHand};
use crate::popups::{PopupType, PopupWorldExt};
use crate::stack::{Stack, StackWorldExt};
use crate::tag::TagWorldExt;
use crate::verbs::{GetVerbs, Verb, VerbKind};
use crate::whitelist::EntityWhitelist;

/// Контейнер патронов обоймы.
pub const BALLISTIC_CONTAINER: &str = "ballistic-ammo";
/// Разлёт гильз, тайлы (`EjectOffset`).
const EJECT_OFFSET: f32 = 0.4;
/// Разброс высоты звука по умолчанию (`SharedContentAudioSystem.DefaultVariation`).
const DEFAULT_VARIATION: f32 = 0.125;
const TRASH_TAG: &str = "Trash";

/// Ключи вида (`AmmoVisuals`).
pub const AMMO_SPENT: &str = "enum.AmmoVisuals.Spent";
pub const AMMO_COUNT: &str = "enum.AmmoVisuals.AmmoCount";
pub const AMMO_MAX: &str = "enum.AmmoVisuals.AmmoMax";
pub const AMMO_HAS: &str = "enum.AmmoVisuals.HasAmmo";
pub const AMMO_IS_FULL: &str = "enum.AmmoVisuals.IsFull";

/// Чем стреляют (`IShootable`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shootable {
    /// Патрон: создаёт снаряд и остаётся гильзой.
    Cartridge,
    /// Сам себе снаряд.
    Ammo,
    /// Луч.
    Hitscan,
}

fn muzzle_flash() -> Option<String> {
    Some("MuzzleFlashEffect".into())
}

/// Боеприпас, который стреляет собой (`AmmoComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ammo {
    #[serde(default = "muzzle_flash")]
    pub muzzle_flash: Option<String>,
}

impl Default for Ammo {
    fn default() -> Self {
        Self {
            muzzle_flash: muzzle_flash(),
        }
    }
}

fn yes() -> bool {
    true
}
fn casing_eject() -> Option<SoundSpecifier> {
    Some(SoundSpecifier::collection("CasingEject"))
}

/// Патрон (`CartridgeAmmoComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CartridgeAmmo {
    #[serde(rename = "proto")]
    pub prototype: String,
    #[serde(default)]
    pub spent: bool,
    #[serde(default = "yes")]
    pub mark_spent_as_trash: bool,
    #[serde(default)]
    pub delete_on_spawn: bool,
    #[serde(default = "casing_eject", rename = "soundEject")]
    pub eject_sound: Option<SoundSpecifier>,
    #[serde(default = "muzzle_flash")]
    pub muzzle_flash: Option<String>,
}

fn one_count() -> u32 {
    1
}
fn fifteen_degrees() -> Angle {
    Angle::degrees(15.0)
}

/// Дробь: ещё снаряды веером (`ProjectileSpreadComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectileSpread {
    pub proto: String,
    #[serde(default = "one_count")]
    pub count: u32,
    #[serde(default = "fifteen_degrees")]
    pub spread: Angle,
}

/// Запас снарядов прототипа (`BasicEntityAmmoProviderComponent`): без числа — бесконечный.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BasicEntityAmmoProvider {
    pub proto: String,
    #[serde(default)]
    pub capacity: Option<u32>,
    #[serde(default)]
    pub count: Option<u32>,
}

fn rack() -> Option<SoundSpecifier> {
    Some(SoundSpecifier::path(
        "/Audio/Weapons/Guns/Cock/smg_cock.ogg",
    ))
}
fn insert() -> Option<SoundSpecifier> {
    Some(SoundSpecifier::path(
        "/Audio/Weapons/Guns/MagIn/bullet_insert.ogg",
    ))
}
fn thirty() -> u32 {
    30
}
fn fill_delay() -> f64 {
    0.5
}

/// Обойма или трубчатый магазин (`BallisticAmmoProviderComponent`). Невыданные патроны
/// прототипа считаются числом, вставленные — лежат в контейнере.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BallisticAmmoProvider {
    #[serde(default = "rack")]
    pub sound_rack: Option<SoundSpecifier>,
    #[serde(default = "insert")]
    pub sound_insert: Option<SoundSpecifier>,
    #[serde(default)]
    pub proto: Option<String>,
    #[serde(default = "thirty")]
    pub capacity: u32,
    #[serde(default)]
    pub unspawned_count: u32,
    #[serde(default)]
    pub whitelist: Option<EntityWhitelist>,
    #[serde(default = "yes")]
    pub cycleable: bool,
    /// Можно перекладывать патроны в другую обойму.
    #[serde(default)]
    pub may_transfer: bool,
    #[serde(default = "fill_delay")]
    pub fill_delay: f64,
}

/// Вид магазина на спрайте оружия (`MagazineVisualsComponent` клиента): слои
/// `enum.GunVisualLayers.Mag` и `MagUnshaded` по доле патронов.
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MagazineVisuals {
    #[serde(default)]
    pub mag_state: Option<String>,
    #[serde(default, rename = "steps")]
    pub mag_steps: i32,
    #[serde(default)]
    pub zero_visible: bool,
}

fn base_state() -> String {
    "base".into()
}

/// Вид стреляной гильзы (`SpentAmmoVisualsComponent` клиента).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpentAmmoVisuals {
    #[serde(default = "yes")]
    pub suffix: bool,
    #[serde(default = "base_state")]
    pub state: String,
}

/// Перед зарядкой патрона (`BeforeAmmoLoadedEvent`). На патроне.
#[derive(Debug, Clone, Copy)]
pub struct BeforeAmmoLoaded {
    pub can_load: bool,
    pub ammo_override: Option<Entity>,
}

/// Обойму передёрнули (`GunCycledEvent`). На обойме.
#[derive(Debug, Clone, Copy, Default)]
pub struct GunCycled;

/// Переложить патрон из обоймы в обойму (`AmmoFillDoAfterEvent`).
#[derive(Debug, Clone, Copy, Default)]
pub struct AmmoFillDoAfter;

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

/// Чем стреляет сущность; без патрона и луча — делается боеприпасом (`EnsureShootable`).
pub fn ensure_shootable(world: &mut World, uid: Entity) -> Shootable {
    if world.get::<CartridgeAmmo>(uid).is_some() {
        return Shootable::Cartridge;
    }
    if world.get::<crate::hitscan::HitscanAmmo>(uid).is_some() {
        return Shootable::Hitscan;
    }
    if world.get::<Ammo>(uid).is_none() {
        world.entity_mut(uid).insert(Ammo::default());
    }
    Shootable::Ammo
}

/// Больше не боеприпас (`RemoveShootable`).
pub fn remove_shootable(world: &mut World, uid: Entity) {
    world.entity_mut(uid).remove::<CartridgeAmmo>();
    world.entity_mut(uid).remove::<Ammo>();
}

/// Патрон выстрелен или нет (`SetCartridgeSpent`): вид и метка мусора.
pub fn set_cartridge_spent(world: &mut World, uid: Entity, spent: bool) {
    let Some(mark_trash) = world.get_mut::<CartridgeAmmo>(uid).map(|mut c| {
        c.spent = spent;
        c.mark_spent_as_trash
    }) else {
        return;
    };
    world.set_appearance(uid, AMMO_SPENT, spent);
    if !mark_trash {
        return;
    }
    if spent {
        world.add_tag(uid, TRASH_TAG);
    } else {
        world.remove_tag(uid, TRASH_TAG);
    }
}

/// Выбросить гильзу (`EjectCartridge`): рядом, со случайным поворотом; с углом — бросок
/// вправо-назад от ствола.
pub fn eject_cartridge(world: &mut World, entity: Entity, angle: Option<Angle>, play_sound: bool) {
    let (offset, rotation) = {
        let mut random = crate::random::random(world);
        let magnitude = random.next_f32() * EJECT_OFFSET;
        let direction = random.next_f32() * std::f32::consts::TAU;
        let rotation = random.next_f32() * std::f32::consts::TAU;
        (
            Angle(direction).rotate(Vec2::new(magnitude, 0.0)),
            Angle(rotation),
        )
    };
    if let Some(at) = world.map_coordinates(entity) {
        let at = MapCoordinates {
            position: at.position + offset,
            ..at
        };
        if let Some(place) = world.snap_to_grid_or_map(at) {
            let _ = world.set_coordinates(entity, place, Some(rotation));
        }
    }
    if let Some(angle) = angle {
        // 212 градусов: вправо и чуть назад от ствола.
        let eject = angle.0 + 3.7;
        let direction = Vec2::new(eject.cos(), eject.sin()).normalize_or_zero() / 100.0;
        crate::throwing::try_throw(world, entity, direction, 5.0, None, false);
    }
    if play_sound
        && let Some(sound) = world
            .get::<CartridgeAmmo>(entity)
            .and_then(|c| c.eject_sound.clone())
    {
        let base = sound.params();
        let params = AudioParams {
            volume: base.volume - 1.0,
            variation: Some(DEFAULT_VARIATION),
            ..base
        };
        world.play_entity(&sound.with_params(params), entity, None);
    }
}

/// Один предмет из стопки (`SharedStackSystem.GetOne`).
fn get_one(world: &mut World, entity: Entity) -> Entity {
    if world.get::<Stack>(entity).is_some() && world.stack_count(entity) > 1 {
        return world.split_stack(entity, 1, entity, None).unwrap_or(entity);
    }
    entity
}

// Запас снарядов прототипа.

fn update_basic_appearance(world: &mut World, uid: Entity) {
    let Some(provider) = world.get::<BasicEntityAmmoProvider>(uid).cloned() else {
        return;
    };
    if world.get::<astrocore_net::Appearance>(uid).is_none() {
        return;
    }
    let count = provider.count.map_or(i64::from(i32::MAX), i64::from);
    let capacity = provider.capacity.map_or(i64::from(i32::MAX), i64::from);
    world.set_appearance(uid, AMMO_HAS, provider.count != Some(0));
    world.set_appearance(uid, AMMO_IS_FULL, provider.count == provider.capacity);
    world.set_appearance(uid, AMMO_COUNT, count);
    world.set_appearance(uid, AMMO_MAX, capacity);
}

fn on_basic_take_ammo(world: &mut World, uid: Entity, event: &mut TakeAmmo) {
    for _ in 0..event.shots {
        let Some(proto) = world
            .get_mut::<BasicEntityAmmoProvider>(uid)
            .and_then(|mut p| {
                if p.count == Some(0) {
                    return None;
                }
                if let Some(count) = &mut p.count {
                    *count -= 1;
                }
                Some(p.proto.clone())
            })
        else {
            break;
        };
        let Some(at) = world.to_map_coordinates(event.coordinates) else {
            continue;
        };
        if let Ok(ammo) = world.spawn_on_map(&proto, at) {
            let shootable = ensure_shootable(world, ammo);
            event.ammo.push((Some(ammo), shootable));
        }
    }
    crate::gun_battery::reset_recharge(world, uid);
    update_basic_appearance(world, uid);
}

/// Изменить число снарядов (`ChangeBasicEntityAmmoCount`).
pub fn change_basic_entity_ammo_count(world: &mut World, uid: Entity, delta: i32) -> bool {
    let Some(count) = world
        .get::<BasicEntityAmmoProvider>(uid)
        .and_then(|p| p.count)
    else {
        return false;
    };
    let Ok(count) = u32::try_from(count as i64 + i64::from(delta)) else {
        return false;
    };
    update_basic_entity_ammo_count(world, uid, count)
}

/// Задать число снарядов (`UpdateBasicEntityAmmoCount`).
pub fn update_basic_entity_ammo_count(world: &mut World, uid: Entity, count: u32) -> bool {
    let Some(mut provider) = world.get_mut::<BasicEntityAmmoProvider>(uid) else {
        return false;
    };
    if provider.capacity.is_some_and(|c| count > c) {
        return false;
    }
    provider.count = Some(count);
    update_basic_appearance(world, uid);
    true
}

// Обойма.

fn ballistic_entities(world: &World, uid: Entity) -> Vec<Entity> {
    world
        .container(uid, BALLISTIC_CONTAINER)
        .map(|c| c.entities().to_vec())
        .unwrap_or_default()
}

/// Сколько патронов (`GetBallisticShots`).
pub fn ballistic_shots(world: &World, uid: Entity) -> u32 {
    let unspawned = world
        .get::<BallisticAmmoProvider>(uid)
        .map_or(0, |b| b.unspawned_count);
    ballistic_entities(world, uid).len() as u32 + unspawned
}

/// Вид обоймы (`UpdateBallisticAppearance`).
pub fn update_ballistic_appearance(world: &mut World, uid: Entity) {
    let Some(capacity) = world.get::<BallisticAmmoProvider>(uid).map(|b| b.capacity) else {
        return;
    };
    let shots = ballistic_shots(world, uid);
    world.set_appearance(uid, AMMO_COUNT, i64::from(shots));
    world.set_appearance(uid, AMMO_MAX, i64::from(capacity));
}

/// Последний вставленный патрон или новый из запаса — вынутым рядом.
fn take_one(world: &mut World, uid: Entity, at: EntityCoordinates) -> Option<Entity> {
    if let Some(&last) = ballistic_entities(world, uid).last() {
        world.remove_from_container(last, None).ok()?;
        return Some(last);
    }
    let proto = world
        .get_mut::<BallisticAmmoProvider>(uid)
        .and_then(|mut b| {
            if b.unspawned_count == 0 {
                return None;
            }
            b.unspawned_count -= 1;
            b.proto.clone()
        })?;
    world.spawn_attached(&proto, at).ok()
}

fn on_ballistic_take_ammo(world: &mut World, uid: Entity, event: &mut TakeAmmo) {
    for _ in 0..event.shots {
        let Some(ammo) = take_one(world, uid, event.coordinates) else {
            continue;
        };
        let shootable = ensure_shootable(world, ammo);
        event.ammo.push((Some(ammo), shootable));
    }
    update_ballistic_appearance(world, uid);
}

/// Обойма полна (`IsFull`).
pub fn is_full(world: &World, uid: Entity) -> bool {
    world
        .get::<BallisticAmmoProvider>(uid)
        .is_some_and(|b| ballistic_shots(world, uid) >= b.capacity)
}

/// Можно ли вставить (`CanInsertBallistic`): подходит под белый список и есть место.
pub fn can_insert_ballistic(world: &World, uid: Entity, inserted: Entity) -> bool {
    let Some(provider) = world.get::<BallisticAmmoProvider>(uid) else {
        return false;
    };
    provider
        .whitelist
        .as_ref()
        .is_some_and(|w| w.is_valid(world, inserted))
        && !is_full(world, uid)
}

/// Вставить патрон (`TryBallisticInsert`).
pub fn try_ballistic_insert(
    world: &mut World,
    uid: Entity,
    inserted: Entity,
    user: Option<Entity>,
    suppress_sound: bool,
) -> bool {
    let inserted = get_one(world, inserted);
    let mut before = BeforeAmmoLoaded {
        can_load: true,
        ammo_override: None,
    };
    world.raise(inserted, &mut before);
    if !before.can_load {
        return false;
    }
    let ammo = before.ammo_override.unwrap_or(inserted);
    if !can_insert_ballistic(world, uid, ammo) {
        return false;
    }
    if world
        .insert_into_container(ammo, uid, BALLISTIC_CONTAINER)
        .is_err()
    {
        return false;
    }
    if !suppress_sound
        && let Some(sound) = world
            .get::<BallisticAmmoProvider>(uid)
            .and_then(|b| b.sound_insert.clone())
    {
        world.play_entity(&sound, uid, user);
    }
    update_ballistic_appearance(world, uid);
    true
}

/// Задать число невыданных патронов (`SetBallisticUnspawned`).
pub fn set_ballistic_unspawned(world: &mut World, uid: Entity, count: u32) {
    let Some(mut provider) = world.get_mut::<BallisticAmmoProvider>(uid) else {
        return;
    };
    if provider.unspawned_count == count {
        return;
    }
    provider.unspawned_count = count;
    update_ballistic_appearance(world, uid);
}

/// Передёрнуть (`Cycle` сервера): патрон выпадает.
fn cycle(world: &mut World, uid: Entity, at: MapCoordinates) {
    let ammo = if let Some(&last) = ballistic_entities(world, uid).last() {
        world.remove_from_container(last, None).ok().map(|()| last)
    } else {
        let proto = world
            .get_mut::<BallisticAmmoProvider>(uid)
            .and_then(|mut b| {
                if b.unspawned_count == 0 {
                    return None;
                }
                b.unspawned_count -= 1;
                b.proto.clone()
            });
        proto.and_then(|proto| world.spawn_on_map(&proto, at).ok())
    };
    if let Some(ammo) = ammo {
        ensure_shootable(world, ammo);
        eject_cartridge(world, ammo, None, true);
    }
    world.raise(uid, &mut GunCycled);
}

/// Передёрнуть рукой (`ManualCycle`).
pub fn manual_cycle(world: &mut World, uid: Entity, at: MapCoordinates, user: Option<Entity>) {
    let Some(provider) = world.get::<BallisticAmmoProvider>(uid).cloned() else {
        return;
    };
    if !provider.cycleable {
        return;
    }
    // Передёрнул — выстрел не сразу.
    let time = now(world);
    if let Some(mut gun) = world.get_mut::<Gun>(uid)
        && gun.fire_rate_modified > 0.0
    {
        gun.next_fire = time + 1.0 / f64::from(gun.fire_rate_modified);
    }
    if let Some(sound) = &provider.sound_rack {
        world.play_entity(sound, uid, user);
    }
    let shots = ballistic_shots(world, uid);
    cycle(world, uid, at);
    let key = if shots == 0 {
        "gun-ballistic-cycled-empty"
    } else {
        "gun-ballistic-cycled"
    };
    if let Some(user) = user {
        let text = loc(world, key, &[]);
        world.popup_entity_for(&text, uid, user, PopupType::Small);
    }
    update_ballistic_appearance(world, uid);
}

fn on_ballistic_use(world: &mut World, uid: Entity, event: &mut UseInHand) {
    if event.handled {
        return;
    }
    if let Some(at) = world.map_coordinates(uid) {
        manual_cycle(world, uid, at, Some(event.user));
    }
    event.handled = true;
}

fn on_ballistic_interact_using(world: &mut World, uid: Entity, event: &mut InteractUsing) {
    if event.handled {
        return;
    }
    if try_ballistic_insert(world, uid, event.used, Some(event.user), false) {
        event.handled = true;
    }
}

/// Перекладывать из коробки в обойму (`OnBallisticAfterInteract`).
fn on_ballistic_after_interact(world: &mut World, uid: Entity, event: &mut AfterInteract) {
    let Some(provider) = world.get::<BallisticAmmoProvider>(uid).cloned() else {
        return;
    };
    let Some(target) = event.target else {
        return;
    };
    if event.handled
        || !provider.may_transfer
        || event.used == target
        || !world.is_alive(target)
        || world
            .get::<BallisticAmmoProvider>(target)
            .is_none_or(|t| t.whitelist.is_none())
    {
        return;
    }
    event.handled = true;
    let mut args = DoAfterArgs::new(
        event.user,
        provider.fill_delay,
        Some(target),
        Some(uid),
        Some(uid),
    );
    args.break_on_move = true;
    args.break_on_damage = false;
    args.need_hand = true;
    world.try_start_do_after(args, AmmoFillDoAfter);
}

fn on_ammo_fill(world: &mut World, uid: Entity, event: &mut DoAfterDone<AmmoFillDoAfter>) {
    if event.handled || event.cancelled {
        return;
    }
    let Some(target) = event.target.filter(|t| world.is_alive(*t)) else {
        return;
    };
    let Some(whitelist) = world
        .get::<BallisticAmmoProvider>(target)
        .and_then(|t| t.whitelist.clone())
    else {
        return;
    };
    let user = event.user;
    let target_capacity = world
        .get::<BallisticAmmoProvider>(target)
        .map_or(0, |t| t.capacity);
    if ballistic_shots(world, target) == target_capacity {
        let name = astrocore_loc::EntityNameWorldExt::entity_arg(world, target);
        let text = loc(
            world,
            "gun-ballistic-transfer-target-full",
            &[("entity", name.into())],
        );
        world.popup_entity_for(&text, target, user, PopupType::Small);
        return;
    }
    if ballistic_shots(world, uid) == 0 {
        let name = astrocore_loc::EntityNameWorldExt::entity_arg(world, uid);
        let text = loc(
            world,
            "gun-ballistic-transfer-empty",
            &[("entity", name.into())],
        );
        world.popup_entity_for(&text, uid, user, PopupType::Small);
        return;
    }
    let Some(from) = world.coordinates(uid) else {
        return;
    };
    let mut take = TakeAmmo {
        shots: 1,
        ammo: Vec::new(),
        reason: None,
        coordinates: from,
        user: Some(user),
    };
    world.raise(uid, &mut take);
    for (ammo, _) in take.ammo {
        let Some(ammo) = ammo else {
            continue;
        };
        if !whitelist.is_valid(world, ammo) {
            let ammo_name = astrocore_loc::EntityNameWorldExt::entity_arg(world, ammo);
            let target_name = astrocore_loc::EntityNameWorldExt::entity_arg(world, target);
            let text = loc(
                world,
                "gun-ballistic-transfer-invalid",
                &[
                    ("ammoEntity", ammo_name.into()),
                    ("targetEntity", target_name.into()),
                ],
            );
            world.popup_entity_for(&text, uid, user, PopupType::Small);
            // Обратно в свою обойму.
            if let Some(at) = world.map_coordinates(uid) {
                world.interact_using(user, ammo, uid, at);
            }
        } else {
            if let Some(sound) = world
                .get::<BallisticAmmoProvider>(uid)
                .and_then(|b| b.sound_insert.clone())
            {
                world.play_entity(&sound, uid, None);
            }
            if let Some(at) = world.map_coordinates(target) {
                world.interact_using(user, ammo, target, at);
            }
        }
    }
    // Повторить, пока есть место и патроны.
    let more_space = ballistic_shots(world, target) < target_capacity;
    let more_ammo = ballistic_shots(world, uid) > 0;
    event.repeat = more_space && more_ammo;
}

fn on_ballistic_verb(world: &mut World, uid: Entity, event: &mut GetVerbs) {
    if event.kind != VerbKind::Other
        || !event.can_access
        || !event.can_interact
        || world.get::<crate::hands::Hands>(event.user).is_none()
    {
        return;
    }
    if !world
        .get::<BallisticAmmoProvider>(uid)
        .is_some_and(|b| b.cycleable)
    {
        return;
    }
    let user = event.user;
    let text = loc(world, "gun-ballistic-cycle", &[]);
    let mut verb = Verb::new(VerbKind::Other, text, move |world| {
        if let Some(at) = world.map_coordinates(uid) {
            manual_cycle(world, uid, at, Some(user));
        }
    });
    verb.disabled = ballistic_shots(world, uid) == 0;
    event.verbs.push(verb);
}

fn on_ballistic_examine(world: &mut World, uid: Entity, event: &mut Examined) {
    if !event.is_in_details_range {
        return;
    }
    let count = ballistic_shots(world, uid);
    let text = loc(
        world,
        "gun-magazine-examine",
        &[
            ("color", AMMO_EXAMINE_COLOR.into()),
            ("count", count.into()),
        ],
    );
    event.push_markup(text, 0);
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Ammo>();
    world.register_data_component::<CartridgeAmmo>();
    world.register_net_serde::<CartridgeAmmo>();
    world.register_data_component::<ProjectileSpread>();
    world.register_data_component::<MagazineVisuals>();
    world.register_data_component::<SpentAmmoVisuals>();
    world.register_data_component::<BasicEntityAmmoProvider>();
    world.register_net_serde::<BasicEntityAmmoProvider>();
    world.register_data_component::<BallisticAmmoProvider>();
    world.register_net_serde::<BallisticAmmoProvider>();
    world.subscribe::<CartridgeAmmo, Examined>(|world, uid, event| {
        let spent = world.get::<CartridgeAmmo>(uid).is_some_and(|c| c.spent);
        let key = if spent {
            "gun-cartridge-spent"
        } else {
            "gun-cartridge-unspent"
        };
        event.push_markup(loc(world, key, &[]), 0);
    });
    world.subscribe::<BallisticAmmoProvider, Examined>(on_ballistic_examine);
    if !side.is_server() {
        return;
    }
    world.subscribe::<BasicEntityAmmoProvider, MapInit>(|world, uid, _| {
        if let Some(mut provider) = world.get_mut::<BasicEntityAmmoProvider>(uid)
            && provider.count.is_none()
        {
            provider.count = provider.capacity;
        }
        update_basic_appearance(world, uid);
    });
    world.subscribe::<BasicEntityAmmoProvider, TakeAmmo>(on_basic_take_ammo);
    world.subscribe::<BasicEntityAmmoProvider, GetAmmoCount>(|world, uid, event| {
        let Some(provider) = world.get::<BasicEntityAmmoProvider>(uid) else {
            return;
        };
        event.capacity = provider.capacity.unwrap_or(i32::MAX as u32);
        event.count = provider.count.unwrap_or(i32::MAX as u32);
    });
    world.subscribe::<BallisticAmmoProvider, ComponentInit>(|world, uid, _| {
        world.ensure_container(uid, BALLISTIC_CONTAINER, ContainerKind::List);
        update_ballistic_appearance(world, uid);
    });
    world.subscribe::<BallisticAmmoProvider, MapInit>(|world, uid, _| {
        let contained = ballistic_entities(world, uid).len() as u32;
        if let Some(mut provider) = world.get_mut::<BallisticAmmoProvider>(uid)
            && provider.proto.is_some()
        {
            provider.unspawned_count = provider.capacity.saturating_sub(contained);
        }
        update_ballistic_appearance(world, uid);
    });
    world.subscribe::<BallisticAmmoProvider, TakeAmmo>(on_ballistic_take_ammo);
    world.subscribe::<BallisticAmmoProvider, GetAmmoCount>(|world, uid, event| {
        event.count = ballistic_shots(world, uid);
        event.capacity = world
            .get::<BallisticAmmoProvider>(uid)
            .map_or(0, |b| b.capacity);
    });
    world.subscribe::<BallisticAmmoProvider, GetVerbs>(on_ballistic_verb);
    world.subscribe::<BallisticAmmoProvider, InteractUsing>(on_ballistic_interact_using);
    world.subscribe::<BallisticAmmoProvider, AfterInteract>(on_ballistic_after_interact);
    world.subscribe::<BallisticAmmoProvider, DoAfterDone<AmmoFillDoAfter>>(on_ammo_fill);
    world.subscribe::<BallisticAmmoProvider, UseInHand>(on_ballistic_use);
}
