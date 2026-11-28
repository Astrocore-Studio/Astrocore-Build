//! Магазины, патронник и барабан: оружие берёт патроны из вставленного магазина (слот
//! `gun_magazine`), из патронника с затвором (`gun_chamber`: передёрнуть, открыть и закрыть
//! затвор, затвор открывается, когда патроны кончились), из барабана револьвера (зарядка по
//! одному и ускорителем, вытряхнуть, крутануть) или из контейнера. Образец —
//! `SharedGunSystem.Magazine`, `SharedGunSystem.ChamberMagazine`, `SharedGunSystem.Revolver`,
//! `GunSystem.Revolver` сервера, `SharedGunSystem.Container`, `MagazineAmmoProviderComponent`,
//! `ChamberMagazineAmmoProviderComponent`, `RevolverAmmoProviderComponent`,
//! `SpeedLoaderComponent`, `ContainerAmmoProviderComponent` SS14 @ 2f4a2aad.
//!
//! Патроны барабана — содержимое контейнера `revolver-ammo`, гнездо каждого — в
//! `ammo_slots` (в SS14 список сущностей сохраняется с картой; здесь при загрузке
//! содержимое раскладывается по пустым гнёздам по порядку). Нет пока подачи из надетой
//! вещи (`ClothingSlotAmmoProvider`).

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{ComponentInit, EventWorldExt, MapInit, RegistryWorldExt};
use astrocore_map::{
    ContainerKind, ContainerWorldExt, EntInsertedIntoContainer, EntRemovedFromContainer,
    SpawnWorldExt, TransformWorldExt,
};
use astrocore_net::{AppearanceValue, AppearanceWorldExt, NetRegistryWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::examine::{Examined, loc};
use crate::gun_ammo::{
    AMMO_COUNT, AMMO_HAS, AMMO_IS_FULL, AMMO_MAX, Ammo, CartridgeAmmo, eject_cartridge,
    ensure_shootable, set_cartridge_spent,
};
use crate::guns::{AMMO_EXAMINE_COLOR, CHAMBER_SLOT, GetAmmoCount, MAGAZINE_SLOT, TakeAmmo};
use crate::interaction::{ActivateInWorld, InteractUsing, UseInHand};
use crate::popups::{PopupType, PopupWorldExt};
use crate::verbs::{GetVerbs, Verb, VerbKind};
use crate::whitelist::EntityWhitelist;

/// Контейнер барабана (`RevolverContainer`).
pub const REVOLVER_CONTAINER: &str = "revolver-ammo";
pub const AMMO_MAG_LOADED: &str = "enum.AmmoVisuals.MagLoaded";
pub const AMMO_BOLT_CLOSED: &str = "enum.AmmoVisuals.BoltClosed";

fn auto_eject_sound() -> Option<SoundSpecifier> {
    Some(SoundSpecifier::path(
        "/Audio/Weapons/Guns/EmptyAlarm/smg_empty_alarm.ogg",
    ))
}
fn yes() -> bool {
    true
}
fn bolt_closed_default() -> Option<bool> {
    Some(false)
}
fn bolt_closed_sound() -> Option<SoundSpecifier> {
    Some(SoundSpecifier::path(
        "/Audio/Weapons/Guns/Bolt/rifle_bolt_closed.ogg",
    ))
}
fn bolt_opened_sound() -> Option<SoundSpecifier> {
    Some(SoundSpecifier::path(
        "/Audio/Weapons/Guns/Bolt/rifle_bolt_open.ogg",
    ))
}
fn rack_sound() -> Option<SoundSpecifier> {
    Some(SoundSpecifier::path(
        "/Audio/Weapons/Guns/Cock/ltrifle_cock.ogg",
    ))
}

/// Патроны из вставленного магазина (`MagazineAmmoProviderComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MagazineAmmoProvider {
    #[serde(default = "auto_eject_sound")]
    pub sound_auto_eject: Option<SoundSpecifier>,
    /// Пустой магазин выпадает сам.
    #[serde(default)]
    pub auto_eject: bool,
}

/// Патронник и магазин (`ChamberMagazineAmmoProviderComponent`). Затвор: `None` — нет
/// затвора.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChamberMagazineAmmoProvider {
    #[serde(default = "auto_eject_sound")]
    pub sound_auto_eject: Option<SoundSpecifier>,
    #[serde(default)]
    pub auto_eject: bool,
    #[serde(default = "bolt_closed_default")]
    pub bolt_closed: Option<bool>,
    /// Досылает патрон сам после выстрела (иначе — продольно-скользящий затвор).
    #[serde(default = "yes")]
    pub auto_cycle: bool,
    #[serde(default = "yes")]
    pub can_rack: bool,
    #[serde(default = "bolt_closed_sound", rename = "soundBoltClosed")]
    pub bolt_closed_sound: Option<SoundSpecifier>,
    #[serde(default = "bolt_opened_sound", rename = "soundBoltOpened")]
    pub bolt_opened_sound: Option<SoundSpecifier>,
    #[serde(default = "rack_sound", rename = "soundRack")]
    pub rack_sound: Option<SoundSpecifier>,
}

fn magnum() -> Option<String> {
    Some("CartridgeMagnum".into())
}
fn six() -> usize {
    6
}
fn revolver_eject() -> Option<SoundSpecifier> {
    Some(SoundSpecifier::path(
        "/Audio/Weapons/Guns/MagOut/revolver_magout.ogg",
    ))
}
fn revolver_insert() -> Option<SoundSpecifier> {
    Some(SoundSpecifier::path(
        "/Audio/Weapons/Guns/MagIn/revolver_magin.ogg",
    ))
}
fn revolver_spin() -> Option<SoundSpecifier> {
    Some(SoundSpecifier::path(
        "/Audio/Weapons/Guns/Misc/revolver_spin.ogg",
    ))
}

/// Барабан (`RevolverAmmoProviderComponent`). `chambers`: `Some(true)` — невыданный целый
/// патрон, `Some(false)` — стреляный, `None` — пусто (или патрон-сущность в гнезде).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RevolverAmmoProvider {
    #[serde(default)]
    pub whitelist: Option<EntityWhitelist>,
    #[serde(default, rename = "currentSlot")]
    pub current_index: usize,
    #[serde(default = "six")]
    pub capacity: usize,
    /// В данных — список `null` по числу гнёзд.
    #[serde(
        default,
        rename = "ammoSlots",
        skip_serializing,
        deserialize_with = "empty_slots"
    )]
    pub ammo_slots: Vec<Option<Entity>>,
    #[serde(default)]
    pub chambers: Vec<Option<bool>>,
    #[serde(default = "magnum", rename = "proto")]
    pub fill_prototype: Option<String>,
    #[serde(default = "revolver_eject")]
    pub sound_eject: Option<SoundSpecifier>,
    #[serde(default = "revolver_insert")]
    pub sound_insert: Option<SoundSpecifier>,
    #[serde(default = "revolver_spin")]
    pub sound_spin: Option<SoundSpecifier>,
}

/// Гнёзда из данных: сущностей в прототипах нет, только пустые.
fn empty_slots<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<Option<Entity>>, D::Error> {
    let slots: Vec<Option<serde::de::IgnoredAny>> = Deserialize::deserialize(deserializer)?;
    Ok(vec![None; slots.len()])
}

/// Ускоритель заряжания барабана (`SpeedLoaderComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct SpeedLoader {}

/// Патроны из контейнера (`ContainerAmmoProviderComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerAmmoProvider {
    pub container: String,
    #[serde(skip)]
    pub provider_uid: Option<Entity>,
}

// Магазин.

/// Вставленный магазин (`GetMagazineEntity`).
pub fn magazine_entity(world: &World, uid: Entity) -> Option<Entity> {
    crate::item_slots::slot_item(world, uid, MAGAZINE_SLOT)
}

/// Патронов и места в магазине (`GetMagazineCountCapacity`): ёмкость — с патронником.
fn magazine_count_capacity(world: &mut World, uid: Entity) -> (u32, u32) {
    let mut count = 0;
    let mut capacity = 1;
    if let Some(magazine) = magazine_entity(world, uid) {
        let ammo = crate::guns::ammo_count(world, magazine);
        count += ammo.count;
        capacity += ammo.capacity;
    }
    (count, capacity)
}

fn set_magazine_appearance(
    world: &mut World,
    uid: Entity,
    loaded: bool,
    count: i64,
    capacity: i64,
) {
    if world.get::<astrocore_net::Appearance>(uid).is_none() {
        return;
    }
    world.set_appearance(uid, AMMO_MAG_LOADED, loaded);
    world.set_appearance(uid, AMMO_HAS, count != 0);
    world.set_appearance(uid, AMMO_IS_FULL, count == capacity);
    world.set_appearance(uid, AMMO_COUNT, count);
    world.set_appearance(uid, AMMO_MAX, capacity);
}

fn int_appearance(world: &World, entity: Entity, key: &str) -> i64 {
    match world.appearance(entity, key) {
        Some(AppearanceValue::Int(value)) => *value,
        _ => 0,
    }
}

/// Вид оружия по виду магазина (`UpdateMagazineAppearance`).
fn update_magazine_appearance(world: &mut World, uid: Entity, magazine: Entity) {
    let count = int_appearance(world, magazine, AMMO_COUNT);
    let capacity = int_appearance(world, magazine, AMMO_MAX);
    set_magazine_appearance(world, uid, true, count, capacity);
}

/// Магазин вставили или вынули (`MagazineSlotChanged`).
fn magazine_slot_changed(world: &mut World, uid: Entity) {
    if world.get::<astrocore_net::Appearance>(uid).is_none() {
        return;
    }
    let magazine = magazine_entity(world, uid);
    world.set_appearance(uid, AMMO_MAG_LOADED, magazine.is_some());
    if let Some(magazine) = magazine {
        update_magazine_appearance(world, uid, magazine);
    }
}

fn auto_eject_of(world: &World, uid: Entity) -> Option<(bool, Option<SoundSpecifier>)> {
    if let Some(m) = world.get::<MagazineAmmoProvider>(uid) {
        return Some((m.auto_eject, m.sound_auto_eject.clone()));
    }
    world
        .get::<ChamberMagazineAmmoProvider>(uid)
        .map(|m| (m.auto_eject, m.sound_auto_eject.clone()))
}

/// После выстрела из магазина: пустой выпадает, если надо (`FinaliseMagazineTakeAmmo`).
fn finalise_magazine_take_ammo(
    world: &mut World,
    uid: Entity,
    count: u32,
    capacity: u32,
    user: Option<Entity>,
) {
    let Some((auto_eject, sound)) = auto_eject_of(world, uid) else {
        return;
    };
    let eject = auto_eject && count == 0;
    if eject {
        if magazine_entity(world, uid).is_some() {
            crate::item_slots::try_eject_to_hands(world, uid, MAGAZINE_SLOT, None);
        }
        if let Some(sound) = sound {
            world.play_entity(&sound, uid, user);
        }
    }
    set_magazine_appearance(world, uid, !eject, i64::from(count), i64::from(capacity));
}

fn on_magazine_take_ammo(world: &mut World, uid: Entity, event: &mut TakeAmmo) {
    let Some(magazine) = magazine_entity(world, uid) else {
        if world.get::<astrocore_net::Appearance>(uid).is_some() {
            world.set_appearance(uid, AMMO_MAG_LOADED, false);
        }
        return;
    };
    world.raise(magazine, event);
    let ammo = crate::guns::ammo_count(world, magazine);
    finalise_magazine_take_ammo(world, uid, ammo.count, ammo.capacity, event.user);
}

fn on_magazine_examine(world: &mut World, uid: Entity, event: &mut Examined) {
    if !event.is_in_details_range {
        return;
    }
    let (count, _) = magazine_count_capacity(world, uid);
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

/// Использовать в руке — передаётся магазину (`OnMagazineUse`).
fn on_magazine_use(world: &mut World, uid: Entity, event: &mut UseInHand) {
    let Some(magazine) = magazine_entity(world, uid) else {
        return;
    };
    world.raise(magazine, event);
    update_magazine_appearance(world, uid, magazine);
}

/// Глаголы Alt — от магазина (`OnMagazineVerb`).
fn on_magazine_verb(world: &mut World, uid: Entity, event: &mut GetVerbs) {
    if event.kind != VerbKind::Alternative || !event.can_interact || !event.can_access {
        return;
    }
    if let Some(magazine) = magazine_entity(world, uid) {
        world.raise(magazine, event);
        update_magazine_appearance(world, magazine, magazine);
    }
}

// Патронник.

/// Патрон в патроннике (`GetChamberEntity`).
pub fn chamber_entity(world: &World, uid: Entity) -> Option<Entity> {
    crate::item_slots::slot_item(world, uid, CHAMBER_SLOT)
}

/// Вынуть патрон из патронника (`TryTakeChamberEntity`).
fn try_take_chamber_entity(world: &mut World, uid: Entity) -> Option<Entity> {
    let entity = chamber_entity(world, uid)?;
    world.remove_from_container(entity, None).ok()?;
    Some(entity)
}

fn try_insert_chamber(world: &mut World, uid: Entity, ammo: Entity) -> bool {
    world.insert_into_container(ammo, uid, CHAMBER_SLOT).is_ok()
}

/// Дослать патрон из магазина в пустой патронник (`CycleCartridge`).
fn cycle_cartridge(world: &mut World, uid: Entity, user: Option<Entity>) -> bool {
    let magazine = magazine_entity(world, uid);
    let chambered = chamber_entity(world, uid);
    let (Some(magazine), None) = (magazine, chambered) else {
        return false;
    };
    let Some(coordinates) = world.coordinates(uid) else {
        return false;
    };
    let mut relayed = TakeAmmo {
        shots: 1,
        ammo: Vec::new(),
        reason: None,
        coordinates,
        user,
    };
    world.raise(magazine, &mut relayed);
    if let Some((Some(round), _)) = relayed.ammo.first().copied() {
        try_insert_chamber(world, uid, round);
        let ammo = crate::guns::ammo_count(world, magazine);
        finalise_magazine_take_ammo(world, uid, ammo.count, ammo.capacity, user);
    }
    true
}

/// Открыть или закрыть затвор (`SetBoltClosed`).
pub fn set_bolt_closed(world: &mut World, uid: Entity, value: bool, user: Option<Entity>) {
    let Some(component) = world.get::<ChamberMagazineAmmoProvider>(uid).cloned() else {
        return;
    };
    if component.bolt_closed.is_none_or(|closed| closed == value) {
        return;
    }
    if world.get::<astrocore_net::Appearance>(uid).is_some() {
        world.set_appearance(uid, AMMO_BOLT_CLOSED, value);
    }
    let has_slots = world.get::<crate::item_slots::ItemSlots>(uid).is_some();
    if value {
        cycle_cartridge(world, uid, user);
        if let Some(user) = user {
            let text = loc(world, "gun-chamber-bolt-closed", &[]);
            world.popup_entity_for(&text, uid, user, PopupType::Small);
        }
        if has_slots {
            crate::item_slots::set_lock(world, uid, CHAMBER_SLOT, true);
        }
        if let Some(sound) = &component.bolt_closed_sound {
            world.play_entity(sound, uid, None);
        }
    } else {
        if let Some(chambered) = try_take_chamber_entity(world, uid) {
            eject_cartridge(world, chambered, None, true);
        }
        if let Some(user) = user {
            let text = loc(world, "gun-chamber-bolt-opened", &[]);
            world.popup_entity_for(&text, uid, user, PopupType::Small);
        }
        if has_slots {
            crate::item_slots::set_lock(world, uid, CHAMBER_SLOT, false);
        }
        if let Some(sound) = &component.bolt_opened_sound {
            world.play_entity(sound, uid, None);
        }
    }
    if let Some(mut component) = world.get_mut::<ChamberMagazineAmmoProvider>(uid) {
        component.bolt_closed = Some(value);
    }
}

/// Переключить затвор (`ToggleBolt`).
pub fn toggle_bolt(world: &mut World, uid: Entity, user: Option<Entity>) {
    let Some(closed) = world
        .get::<ChamberMagazineAmmoProvider>(uid)
        .and_then(|c| c.bolt_closed)
    else {
        return;
    };
    set_bolt_closed(world, uid, !closed, user);
}

/// Передёрнуть: гильза вон, новый патрон в патронник (`UseChambered`).
pub fn use_chambered(world: &mut World, uid: Entity, user: Option<Entity>) {
    let Some(component) = world.get::<ChamberMagazineAmmoProvider>(uid).cloned() else {
        return;
    };
    if component.bolt_closed == Some(false) {
        toggle_bolt(world, uid, user);
        return;
    }
    if let Some(chambered) = try_take_chamber_entity(world, uid) {
        eject_cartridge(world, chambered, None, true);
    }
    cycle_cartridge(world, uid, user);
    if component.bolt_closed != Some(false)
        && let Some(sound) = &component.rack_sound
    {
        world.play_entity(sound, uid, None);
    }
}

fn on_chamber_take_ammo(world: &mut World, uid: Entity, event: &mut TakeAmmo) {
    let Some(component) = world.get::<ChamberMagazineAmmoProvider>(uid).cloned() else {
        return;
    };
    if component.bolt_closed == Some(false) {
        event.reason = Some(loc(world, "gun-chamber-bolt-ammo", &[]));
        return;
    }
    // Патронник — как верх стопки: первый выстрел из него, следующий патрон досылается.
    if component.auto_cycle {
        let Some(chambered) = try_take_chamber_entity(world, uid) else {
            return;
        };
        let shootable = ensure_shootable(world, chambered);
        event.ammo.push((Some(chambered), shootable));
        let Some(magazine) = magazine_entity(world, uid) else {
            if world.get::<astrocore_net::Appearance>(uid).is_some() {
                world.set_appearance(uid, AMMO_MAG_LOADED, false);
            }
            return;
        };
        let mut relayed = TakeAmmo {
            shots: event.shots,
            ammo: Vec::new(),
            reason: None,
            coordinates: event.coordinates,
            user: event.user,
        };
        world.raise(magazine, &mut relayed);
        if let Some((Some(next), _)) = relayed.ammo.last().copied() {
            try_insert_chamber(world, uid, next);
        }
        let fired = relayed.ammo.len().saturating_sub(1);
        event.ammo.extend(relayed.ammo.iter().take(fired).copied());
        // Патроны кончились — затвор открыт.
        if relayed.ammo.is_empty() {
            set_bolt_closed(world, uid, false, event.user);
        }
        let ammo = crate::guns::ammo_count(world, magazine);
        finalise_magazine_take_ammo(world, uid, ammo.count, ammo.capacity, event.user);
    } else if let Some(chambered) = chamber_entity(world, uid) {
        // Продольный затвор: патрон остаётся, стреляный не выпадает сам.
        let shootable = ensure_shootable(world, chambered);
        event.ammo.push((Some(chambered), shootable));
    }
}

fn on_chamber_examine(world: &mut World, uid: Entity, event: &mut Examined) {
    if !event.is_in_details_range {
        return;
    }
    let Some(component) = world.get::<ChamberMagazineAmmoProvider>(uid).cloned() else {
        return;
    };
    let chambered = u32::from(chamber_entity(world, uid).is_some());
    let (magazine, _) = magazine_count_capacity(world, uid);
    if let Some(closed) = component.bolt_closed {
        // Как в SS14: закрытый затвор описан строкой «открыт», и наоборот.
        let state = if closed {
            loc(world, "gun-chamber-bolt-open-state", &[])
        } else {
            loc(world, "gun-chamber-bolt-closed-state", &[])
        };
        let color = if closed { "#94e1f2" } else { "#f29d94" };
        let text = loc(
            world,
            "gun-chamber-bolt",
            &[("bolt", state.into()), ("color", color.into())],
        );
        event.push_markup(text, 0);
    }
    let text = loc(
        world,
        "gun-magazine-examine",
        &[
            ("color", AMMO_EXAMINE_COLOR.into()),
            ("count", (chambered + magazine).into()),
        ],
    );
    event.push_markup(text, 0);
}

fn on_chamber_verbs(world: &mut World, uid: Entity, event: &mut GetVerbs) {
    let Some(component) = world.get::<ChamberMagazineAmmoProvider>(uid).cloned() else {
        return;
    };
    if event.kind == VerbKind::Alternative {
        on_magazine_verb(world, uid, event);
        return;
    }
    if !event.can_access
        || !event.can_interact
        || !event.can_complex_interact
        || world.get::<crate::hands::Hands>(event.user).is_none()
    {
        return;
    }
    let Some(closed) = component.bolt_closed else {
        return;
    };
    let user = event.user;
    match event.kind {
        VerbKind::Activation if component.can_rack => {
            let text = loc(world, "gun-chamber-rack", &[]);
            event
                .verbs
                .push(Verb::new(VerbKind::Activation, text, move |world| {
                    use_chambered(world, uid, Some(user));
                }));
        }
        VerbKind::Interaction => {
            let key = if closed {
                "gun-chamber-bolt-open"
            } else {
                "gun-chamber-bolt-close"
            };
            let text = loc(world, key, &[]);
            event
                .verbs
                .push(Verb::new(VerbKind::Interaction, text, move |world| {
                    toggle_bolt(world, uid, Some(user));
                }));
        }
        _ => {}
    }
}

// Барабан.

/// Сколько гнёзд не пусто (`GetRevolverCount`).
pub fn revolver_count(component: &RevolverAmmoProvider) -> usize {
    (0..component.capacity)
        .filter(|&i| {
            component.chambers.get(i).is_some_and(Option::is_some)
                || component.ammo_slots.get(i).is_some_and(Option::is_some)
        })
        .count()
}

fn update_revolver_appearance(world: &mut World, uid: Entity) {
    let Some(component) = world.get::<RevolverAmmoProvider>(uid) else {
        return;
    };
    if world.get::<astrocore_net::Appearance>(uid).is_none() {
        return;
    }
    let count = revolver_count(component);
    let capacity = component.capacity;
    world.set_appearance(uid, AMMO_HAS, count != 0);
    world.set_appearance(uid, AMMO_IS_FULL, count == capacity);
    world.set_appearance(uid, AMMO_COUNT, count as i64);
    world.set_appearance(uid, AMMO_MAX, capacity as i64);
}

fn chamber_state(world: &World, ammo: Entity) -> Option<bool> {
    Some(world.get::<CartridgeAmmo>(ammo).is_some_and(|c| !c.spent))
}

/// Зарядить в гнездо (`TryRevolverInsert`): патрон или ускоритель.
pub fn try_revolver_insert(
    world: &mut World,
    uid: Entity,
    inserted: Entity,
    user: Option<Entity>,
) -> bool {
    let Some(component) = world.get::<RevolverAmmoProvider>(uid).cloned() else {
        return false;
    };
    if component
        .whitelist
        .as_ref()
        .is_some_and(|w| !w.is_valid(world, inserted))
    {
        return false;
    }
    let popup = |world: &mut World, key: &str| {
        if let Some(user) = user {
            let text = loc(world, key, &[]);
            world.popup_entity_for(&text, uid, user, PopupType::Small);
        }
    };
    let free: Vec<usize> = (0..component.capacity)
        .map(|i| (component.current_index + i) % component.capacity)
        .filter(|&i| component.ammo_slots[i].is_none() && component.chambers[i].is_none())
        .collect();
    if world.get::<SpeedLoader>(inserted).is_some() {
        if free.is_empty() {
            popup(world, "gun-revolver-full");
            return false;
        }
        let Some(coordinates) = world.coordinates(inserted) else {
            return false;
        };
        let mut take = TakeAmmo {
            shots: free.len() as u32,
            ammo: Vec::new(),
            reason: None,
            coordinates,
            user,
        };
        world.raise(inserted, &mut take);
        if take.ammo.is_empty() {
            popup(world, "gun-speedloader-empty");
            return false;
        }
        for index in free {
            let Some((ammo, _)) = take.ammo.pop() else {
                break;
            };
            let Some(ammo) = ammo else {
                continue;
            };
            place_in_chamber(world, uid, ammo, index);
        }
        update_revolver_appearance(world, uid);
        if let Some(sound) = &component.sound_insert {
            world.play_entity(sound, uid, user);
        }
        popup(world, "gun-revolver-insert");
        return true;
    }
    let Some(&index) = free.first() else {
        popup(world, "gun-revolver-full");
        return false;
    };
    place_in_chamber(world, uid, inserted, index);
    if let Some(sound) = &component.sound_insert {
        world.play_entity(sound, uid, user);
    }
    popup(world, "gun-revolver-insert");
    update_revolver_appearance(world, uid);
    true
}

fn place_in_chamber(world: &mut World, uid: Entity, ammo: Entity, index: usize) {
    if world
        .insert_into_container(ammo, uid, REVOLVER_CONTAINER)
        .is_err()
    {
        return;
    }
    let state = chamber_state(world, ammo);
    if let Some(mut component) = world.get_mut::<RevolverAmmoProvider>(uid) {
        component.ammo_slots[index] = Some(ammo);
        // Как в SS14: гнездо с сущностью помечается целым или стреляным (`SetChamber`).
        component.chambers[index] = state;
    }
}

/// Вытряхнуть барабан (`EmptyRevolver`).
pub fn empty_revolver(world: &mut World, uid: Entity, user: Option<Entity>) {
    let Some(component) = world.get::<RevolverAmmoProvider>(uid).cloned() else {
        return;
    };
    let Some(at) = world.map_coordinates(uid) else {
        return;
    };
    let mut any = false;
    for i in 0..component.capacity {
        let chamber = component.chambers[i];
        match component.ammo_slots[i] {
            None => {
                let Some(chamber) = chamber else {
                    continue;
                };
                if let Some(proto) = &component.fill_prototype
                    && let Ok(round) = world.spawn_on_map(proto, at)
                {
                    if world.get::<CartridgeAmmo>(round).is_some() {
                        set_cartridge_spent(world, round, !chamber);
                    }
                    eject_cartridge(world, round, None, true);
                }
            }
            Some(slot) => {
                let _ = world.remove_from_container(slot, None);
                eject_cartridge(world, slot, None, true);
            }
        }
        if let Some(mut component) = world.get_mut::<RevolverAmmoProvider>(uid) {
            component.ammo_slots[i] = None;
            component.chambers[i] = None;
        }
        any = true;
    }
    if any {
        if let Some(sound) = &component.sound_eject {
            world.play_entity(sound, uid, user);
        }
        update_revolver_appearance(world, uid);
    }
}

/// Крутануть барабан (`SpinRevolver` сервера): случайное гнездо.
pub fn spin_revolver(world: &mut World, uid: Entity, user: Option<Entity>) {
    let Some(component) = world.get::<RevolverAmmoProvider>(uid).cloned() else {
        return;
    };
    if let Some(sound) = &component.sound_spin {
        world.play_entity(sound, uid, user);
    }
    if let Some(user) = user {
        let text = loc(world, "gun-revolver-spun", &[]);
        world.popup_entity_for(&text, uid, user, PopupType::Small);
    }
    let index = crate::random::random(world).range(0, component.capacity as i32) as usize;
    if let Some(mut component) = world.get_mut::<RevolverAmmoProvider>(uid) {
        component.current_index = index;
    }
}

fn on_revolver_take_ammo(world: &mut World, uid: Entity, event: &mut TakeAmmo) {
    let Some(mut component) = world.get::<RevolverAmmoProvider>(uid).cloned() else {
        return;
    };
    let current = component.current_index;
    component.current_index = (current + event.shots as usize) % component.capacity.max(1);
    for i in 0..event.shots as usize {
        let index = (current + i) % component.capacity;
        let chamber = component.chambers[index];
        let mut ammo = None;
        if let Some(slot) = component.ammo_slots[index] {
            ammo = Some(slot);
            component.chambers[index] = Some(false);
        } else if chamber == Some(true)
            && let Some(proto) = component.fill_prototype.clone()
            && let Ok(round) = world.spawn_attached(&proto, event.coordinates)
        {
            // Невыданный патрон становится сущностью в гнезде.
            ammo = Some(round);
            if world
                .insert_into_container(round, uid, REVOLVER_CONTAINER)
                .is_ok()
            {
                component.ammo_slots[index] = Some(round);
            }
            component.chambers[index] = Some(false);
        }
        let Some(ammo) = ammo else {
            continue;
        };
        if let Some(cartridge) = world.get::<CartridgeAmmo>(ammo).cloned() {
            if cartridge.spent {
                continue;
            }
            set_cartridge_spent(world, ammo, true);
            if let Some(at) = world.to_map_coordinates(event.coordinates)
                && let Ok(spawned) = world.spawn_on_map(&cartridge.prototype, at)
            {
                if world.get::<Ammo>(spawned).is_none() {
                    world.entity_mut(spawned).insert(Ammo::default());
                }
                event
                    .ammo
                    .push((Some(spawned), crate::gun_ammo::Shootable::Ammo));
            }
            if cartridge.delete_on_spawn {
                component.ammo_slots[index] = None;
                component.chambers[index] = None;
            }
        } else {
            component.ammo_slots[index] = None;
            component.chambers[index] = None;
            let _ = world.remove_from_container(ammo, None);
            if world.get::<Ammo>(ammo).is_none() {
                world.entity_mut(ammo).insert(Ammo::default());
            }
            event
                .ammo
                .push((Some(ammo), crate::gun_ammo::Shootable::Ammo));
        }
    }
    world.entity_mut(uid).insert(component);
    update_revolver_appearance(world, uid);
}

fn on_revolver_init(world: &mut World, uid: Entity) {
    world.ensure_container(uid, REVOLVER_CONTAINER, ContainerKind::List);
    let contained: Vec<Entity> = world
        .container(uid, REVOLVER_CONTAINER)
        .map(|c| c.entities().to_vec())
        .unwrap_or_default();
    let Some(mut component) = world.get_mut::<RevolverAmmoProvider>(uid) else {
        return;
    };
    let capacity = component.capacity;
    component.ammo_slots.resize(capacity, None);
    // Загруженное с картой содержимое — по пустым гнёздам.
    let mut loaded = contained.into_iter();
    for slot in component.ammo_slots.iter_mut() {
        if slot.is_none() {
            *slot = loaded.next();
        }
    }
    component.chambers = vec![None; capacity];
    if component.fill_prototype.is_some() {
        for i in 0..capacity {
            component.chambers[i] = if component.ammo_slots[i].is_some() {
                None
            } else {
                Some(true)
            };
        }
    }
}

fn on_revolver_verbs(world: &mut World, uid: Entity, event: &mut GetVerbs) {
    if event.kind != VerbKind::Alternative
        || !event.can_access
        || !event.can_interact
        || world.get::<crate::hands::Hands>(event.user).is_none()
    {
        return;
    }
    let Some(component) = world.get::<RevolverAmmoProvider>(uid) else {
        return;
    };
    let any = revolver_count(component) > 0;
    let user = event.user;
    let mut empty = Verb::new(
        VerbKind::Alternative,
        loc(world, "gun-revolver-empty", &[]),
        move |world| empty_revolver(world, uid, Some(user)),
    );
    empty.disabled = !any;
    empty.priority = 1;
    event.verbs.push(empty);
    event.verbs.push(Verb::new(
        VerbKind::Alternative,
        loc(world, "gun-revolver-spin", &[]),
        move |world| spin_revolver(world, uid, Some(user)),
    ));
}

// Контейнер.

fn container_of(world: &World, uid: Entity) -> Option<(Entity, String)> {
    let component = world.get::<ContainerAmmoProvider>(uid)?;
    Some((
        component.provider_uid.unwrap_or(uid),
        component.container.clone(),
    ))
}

fn on_container_take_ammo(world: &mut World, uid: Entity, event: &mut TakeAmmo) {
    let Some((owner, id)) = container_of(world, uid) else {
        return;
    };
    for _ in 0..event.shots {
        let Some(&ammo) = world
            .container(owner, &id)
            .and_then(|c| c.entities().first())
        else {
            break;
        };
        let _ = world.remove_from_container(ammo, None);
        let shootable = ensure_shootable(world, ammo);
        event.ammo.push((Some(ammo), shootable));
    }
}

fn on_container_ammo_count(world: &mut World, uid: Entity, event: &mut GetAmmoCount) {
    let Some((owner, id)) = container_of(world, uid) else {
        return;
    };
    match world.container(owner, &id) {
        Some(container) => {
            event.capacity = i32::MAX as u32;
            event.count = container.len() as u32;
        }
        None => {
            event.capacity = 0;
            event.count = 0;
        }
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<MagazineAmmoProvider>();
    world.register_data_component::<ChamberMagazineAmmoProvider>();
    world.register_net_serde::<ChamberMagazineAmmoProvider>();
    world.register_data_component::<RevolverAmmoProvider>();
    world.register_net_serde::<RevolverAmmoProvider>();
    world.register_data_component::<SpeedLoader>();
    world.register_data_component::<ContainerAmmoProvider>();
    world.subscribe::<MagazineAmmoProvider, Examined>(on_magazine_examine);
    world.subscribe::<ChamberMagazineAmmoProvider, Examined>(on_chamber_examine);
    if !side.is_server() {
        return;
    }
    // Магазин.
    world.subscribe::<MagazineAmmoProvider, MapInit>(|world, uid, _| {
        magazine_slot_changed(world, uid);
    });
    world.subscribe::<MagazineAmmoProvider, TakeAmmo>(on_magazine_take_ammo);
    world.subscribe::<MagazineAmmoProvider, GetAmmoCount>(|world, uid, event| {
        if let Some(magazine) = magazine_entity(world, uid) {
            world.raise(magazine, event);
        }
    });
    world.subscribe::<MagazineAmmoProvider, GetVerbs>(on_magazine_verb);
    world.subscribe::<MagazineAmmoProvider, UseInHand>(on_magazine_use);
    for_slot_changes::<MagazineAmmoProvider>(world);
    // Патронник.
    world.subscribe::<ChamberMagazineAmmoProvider, ComponentInit>(|world, uid, _| {
        let closed = world
            .get::<ChamberMagazineAmmoProvider>(uid)
            .and_then(|c| c.bolt_closed);
        if let Some(closed) = closed
            && world.get::<astrocore_net::Appearance>(uid).is_some()
        {
            world.set_appearance(uid, AMMO_BOLT_CLOSED, closed);
        }
    });
    world.subscribe::<ChamberMagazineAmmoProvider, TakeAmmo>(on_chamber_take_ammo);
    world.subscribe::<ChamberMagazineAmmoProvider, GetAmmoCount>(|world, uid, event| {
        if let Some(magazine) = magazine_entity(world, uid) {
            world.raise(magazine, event);
        }
        event.capacity += 1;
        if chamber_entity(world, uid).is_some() {
            event.count += 1;
        }
    });
    world.subscribe::<ChamberMagazineAmmoProvider, GetVerbs>(on_chamber_verbs);
    world.subscribe::<ChamberMagazineAmmoProvider, ActivateInWorld>(|world, uid, event| {
        if event.handled || !event.complex {
            return;
        }
        event.handled = true;
        toggle_bolt(world, uid, Some(event.user));
    });
    world.subscribe::<ChamberMagazineAmmoProvider, UseInHand>(|world, uid, event| {
        if event.handled {
            return;
        }
        event.handled = true;
        let can_rack = world
            .get::<ChamberMagazineAmmoProvider>(uid)
            .is_some_and(|c| c.can_rack);
        if can_rack {
            use_chambered(world, uid, Some(event.user));
        } else {
            toggle_bolt(world, uid, Some(event.user));
        }
    });
    for_slot_changes::<ChamberMagazineAmmoProvider>(world);
    // Барабан.
    world.subscribe::<RevolverAmmoProvider, ComponentInit>(|world, uid, _| {
        on_revolver_init(world, uid);
    });
    world.subscribe::<RevolverAmmoProvider, TakeAmmo>(on_revolver_take_ammo);
    world.subscribe::<RevolverAmmoProvider, GetAmmoCount>(|world, uid, event| {
        if let Some(component) = world.get::<RevolverAmmoProvider>(uid) {
            event.count += revolver_count(component) as u32;
            event.capacity += component.capacity as u32;
        }
    });
    world.subscribe::<RevolverAmmoProvider, GetVerbs>(on_revolver_verbs);
    world.subscribe::<RevolverAmmoProvider, InteractUsing>(|world, uid, event| {
        if !event.handled && try_revolver_insert(world, uid, event.used, Some(event.user)) {
            event.handled = true;
        }
    });
    world.subscribe::<RevolverAmmoProvider, UseInHand>(|world, uid, event| {
        if event.handled
            || !crate::use_delay::try_reset_delay(world, uid, false, crate::use_delay::DEFAULT_ID)
        {
            return;
        }
        event.handled = true;
        if let Some(mut component) = world.get_mut::<RevolverAmmoProvider>(uid) {
            component.current_index = (component.current_index + 1) % component.capacity.max(1);
        }
    });
    // Контейнер.
    world.subscribe::<ContainerAmmoProvider, TakeAmmo>(on_container_take_ammo);
    world.subscribe::<ContainerAmmoProvider, GetAmmoCount>(on_container_ammo_count);
}

/// Магазин вставили или вынули (`OnMagazineSlotChange`).
fn for_slot_changes<C: Component>(world: &mut World) {
    world.subscribe::<C, EntInsertedIntoContainer>(|world, uid, event| {
        if &*event.container == MAGAZINE_SLOT {
            magazine_slot_changed(world, uid);
        }
    });
    world.subscribe::<C, EntRemovedFromContainer>(|world, uid, event| {
        if &*event.container == MAGAZINE_SLOT {
            magazine_slot_changed(world, uid);
        }
    });
}

#[cfg(test)]
mod tests;
