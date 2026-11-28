//! Энергооружие и подзарядка: выстрелы из заряда батареи оружия или батарейки в его слоте
//! (число выстрелов — заряд на цену выстрела, обновляется по изменению заряда и по таймеру
//! самозарядки), режимы огня батарейного оружия (смена в руке и глаголом, по доступу),
//! подзарядка запаса снарядов со временем и рукой. Образец — `SharedGunSystem.Battery`,
//! `BatteryAmmoProviderComponent`, `BatteryWeaponFireModesSystem`,
//! `BatteryWeaponFireModesComponent`, `RechargeBasicEntityAmmoSystem`,
//! `RechargeBasicEntityAmmoComponent`, `RechargeCycleAmmoSystem`,
//! `SharedBatterySystem.ChangeCharge`/`GetCharge` (с пересылкой в батарейку слота) SS14 @
//! 2f4a2aad.
//!
//! Нет пока: урона выстрела при осмотре, режимов, запрещённых умиротворённым
//! (`PacifismAllowedMode`, вместе с умиротворением).

use astrocore_audio::{AudioParams, AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{
    ComponentStartup, EventWorldExt, GameTime, GameWorldExt, MapInit, RegistryWorldExt, Update,
};
use astrocore_map::SpawnWorldExt;
use astrocore_net::{AppearanceWorldExt, NetRegistryWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::battery::ChargeChanged;
use crate::examine::{Examined, loc};
use crate::gun_ammo::{
    AMMO_COUNT, AMMO_HAS, AMMO_IS_FULL, AMMO_MAX, BasicEntityAmmoProvider, ensure_shootable,
    update_basic_entity_ammo_count,
};
use crate::guns::{AMMO_EXAMINE_COLOR, GetAmmoCount, TakeAmmo};
use crate::interaction::{ActivateInWorld, UseInHand};
use crate::popups::{PopupType, PopupWorldExt};
use crate::power::Battery;
use crate::power_cell::PowerCellChanged;
use crate::verbs::{GetVerbs, Verb, VerbKind};

/// Вид режима огня (`BatteryWeaponFireModeVisuals.State`).
pub const FIRE_MODE_VISUALS: &str = "enum.BatteryWeaponFireModeVisuals.State";

fn fire_cost() -> f32 {
    100.0
}

/// Выстрелы из заряда (`BatteryAmmoProviderComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatteryAmmoProvider {
    #[serde(rename = "proto")]
    pub prototype: String,
    #[serde(default = "fire_cost")]
    pub fire_cost: f32,
    /// Когда пересчитать выстрелы (самозарядка), с.
    #[serde(default)]
    pub next_update: Option<f64>,
    /// Время зарядки одного выстрела, с.
    #[serde(default)]
    pub charge_time: f64,
    #[serde(default)]
    pub shots: u32,
    #[serde(default)]
    pub capacity: u32,
}

/// Режим огня батарейного оружия (`BatteryWeaponFireMode`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatteryWeaponFireMode {
    #[serde(rename = "proto")]
    pub prototype: String,
    #[serde(default = "fire_cost")]
    pub fire_cost: f32,
    #[serde(default)]
    pub pacifism_allowed_mode: bool,
}

/// Режимы огня (`BatteryWeaponFireModesComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatteryWeaponFireModes {
    pub fire_modes: Vec<BatteryWeaponFireMode>,
    #[serde(default)]
    pub current_fire_mode: usize,
}

fn recharge_cooldown() -> f32 {
    1.5
}
fn recharge_sound() -> Option<SoundSpecifier> {
    Some(
        SoundSpecifier::path("/Audio/Magic/forcewall.ogg").with_params(AudioParams {
            volume: -5.0,
            ..AudioParams::default()
        }),
    )
}
fn yes() -> bool {
    true
}

/// Запас снарядов прибавляется со временем (`RechargeBasicEntityAmmoComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RechargeBasicEntityAmmo {
    #[serde(default = "recharge_cooldown")]
    pub recharge_cooldown: f32,
    #[serde(default = "recharge_sound")]
    pub recharge_sound: Option<SoundSpecifier>,
    /// Когда прибавить снаряд, с.
    #[serde(default)]
    pub next_charge: Option<f64>,
    #[serde(default = "yes")]
    pub show_examine_text: bool,
}

/// Подзарядка запаса рукой (`RechargeCycleAmmoComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct RechargeCycleAmmo {}

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

/// Батарея оружия или батарейка в его слоте (`GetChargeEvent`, `ChangeChargeEvent`).
fn charge_source(world: &World, uid: Entity) -> Option<Entity> {
    if world.get::<Battery>(uid).is_some() {
        return Some(uid);
    }
    crate::power_cell::battery_in_slot(world, uid)
}

/// Заряд и ёмкость (`GetCharge`).
pub fn get_charge(world: &World, uid: Entity) -> (f32, f32) {
    let Some(source) = charge_source(world, uid) else {
        return (0.0, 0.0);
    };
    let max = world.get::<Battery>(source).map_or(0.0, |b| b.max_charge);
    (crate::battery::charge(world, source), max)
}

/// Снять заряд (`TakeCharge`).
pub fn take_charge(world: &mut World, gun: Entity, fire_cost: f32, shots: u32) {
    if let Some(source) = charge_source(world, gun) {
        crate::battery::change_charge(world, source, -fire_cost * shots as f32);
    }
}

/// Выстрелов сейчас и всего (`GetShots`).
pub fn get_shots(world: &World, uid: Entity) -> (u32, u32) {
    let Some(cost) = world.get::<BatteryAmmoProvider>(uid).map(|b| b.fire_cost) else {
        return (0, 0);
    };
    let (charge, max) = get_charge(world, uid);
    ((charge / cost) as u32, (max / cost) as u32)
}

/// Пересчитать выстрелы и вид (`UpdateShots`).
pub fn update_shots(world: &mut World, uid: Entity) {
    let (shots, capacity) = get_shots(world, uid);
    let Some(mut component) = world.get_mut::<BatteryAmmoProvider>(uid) else {
        return;
    };
    if component.shots == shots && component.capacity == capacity {
        return;
    }
    component.shots = shots;
    // Без батарейки ёмкость не обнуляется: иначе вид «полон».
    if capacity > 0 {
        component.capacity = capacity;
    }
    let capacity = component.capacity;
    if world.get::<astrocore_net::Appearance>(uid).is_none() {
        return;
    }
    world.set_appearance(uid, AMMO_HAS, shots != 0);
    world.set_appearance(uid, AMMO_IS_FULL, shots == capacity);
    world.set_appearance(uid, AMMO_COUNT, i64::from(shots));
    if capacity > 0 {
        world.set_appearance(uid, AMMO_MAX, i64::from(capacity));
    }
}

/// Когда пересчитать выстрелы по самозарядке (`UpdateNextUpdate`).
fn update_next_update(world: &mut World, uid: Entity, event: &ChargeChanged) {
    let time = now(world);
    let Some(mut component) = world.get_mut::<BatteryAmmoProvider>(uid) else {
        return;
    };
    component.next_update = None;
    let cost = component.fire_cost;
    let rate = event.current_charge_rate;
    let charge = event.current_charge;
    if rate > 0.0 && charge != event.max_charge {
        component.next_update = Some(time + f64::from((cost - charge % cost) / rate));
        component.charge_time = f64::from(cost / rate);
    } else if rate < 0.0 && charge != 0.0 {
        component.next_update = Some(time + f64::from(-(charge % cost) / rate));
        component.charge_time = f64::from(-cost / rate);
    }
}

fn on_battery_take_ammo(world: &mut World, uid: Entity, event: &mut TakeAmmo) {
    let Some(component) = world.get::<BatteryAmmoProvider>(uid).cloned() else {
        return;
    };
    let shots = event.shots.min(component.shots);
    if shots == 0 {
        return;
    }
    let Some(at) = astrocore_map::TransformWorldExt::to_map_coordinates(world, event.coordinates)
    else {
        return;
    };
    for _ in 0..shots {
        if let Ok(ammo) = world.spawn_on_map(&component.prototype, at) {
            let shootable = ensure_shootable(world, ammo);
            event.ammo.push((Some(ammo), shootable));
        }
    }
    take_charge(world, uid, component.fire_cost, shots);
    // Без события изменения заряда (заряд по сети) — пересчитать сразу.
    update_shots(world, uid);
}

/// Пересчёт по таймеру самозарядки (`UpdateBattery`).
fn update_battery(world: &mut World) {
    let time = now(world);
    let due: Vec<Entity> = world
        .query::<(Entity, &BatteryAmmoProvider)>()
        .iter(world)
        .filter(|(_, b)| b.next_update.is_some_and(|t| time >= t))
        .map(|(e, _)| e)
        .collect();
    for uid in due {
        update_shots(world, uid);
        if let Some(mut component) = world.get_mut::<BatteryAmmoProvider>(uid) {
            let step = component.charge_time;
            if let Some(next) = &mut component.next_update {
                *next += step;
            }
        }
    }
}

// Режимы огня.

/// Название прототипа (`EntityPrototype.Name`).
fn prototype_name(world: &World, id: &str) -> String {
    world
        .get_resource::<astrocore_loc::EntityNames>()
        .and_then(|names| names.get(id)?.name.clone())
        .unwrap_or_else(|| id.to_owned())
}

/// Задать режим (`TrySetFireMode`): по доступу.
pub fn try_set_fire_mode(
    world: &mut World,
    uid: Entity,
    index: usize,
    user: Option<Entity>,
) -> bool {
    let Some(modes) = world.get::<BatteryWeaponFireModes>(uid).cloned() else {
        return false;
    };
    let Some(mode) = modes.fire_modes.get(index).cloned() else {
        return false;
    };
    if let Some(user) = user
        && !crate::access::is_allowed(world, user, uid)
    {
        return false;
    }
    if let Some(mut component) = world.get_mut::<BatteryWeaponFireModes>(uid) {
        component.current_fire_mode = index;
    }
    let has_prototype = world
        .get_resource::<astrocore_prototypes::Prototypes>()
        .is_some_and(|p| p.entity(&mode.prototype).is_some());
    if has_prototype {
        if world.get::<astrocore_net::Appearance>(uid).is_some() {
            world.set_appearance(uid, FIRE_MODE_VISUALS, mode.prototype.as_str());
        }
        if let Some(user) = user {
            let name = prototype_name(world, &mode.prototype);
            let text = loc(world, "gun-set-fire-mode-popup", &[("mode", name.into())]);
            world.popup_entity_for(&text, uid, user, PopupType::Small);
        }
    }
    if let Some(mut provider) = world.get_mut::<BatteryAmmoProvider>(uid) {
        provider.prototype = mode.prototype.clone();
        provider.fire_cost = mode.fire_cost;
        update_shots(world, uid);
    }
    true
}

/// Следующий режим (`TryCycleFireMode`).
pub fn try_cycle_fire_mode(world: &mut World, uid: Entity, user: Option<Entity>) {
    let Some(modes) = world.get::<BatteryWeaponFireModes>(uid) else {
        return;
    };
    if modes.fire_modes.len() < 2 {
        return;
    }
    let index = (modes.current_fire_mode + 1) % modes.fire_modes.len();
    try_set_fire_mode(world, uid, index, user);
}

fn on_fire_modes_verbs(world: &mut World, uid: Entity, event: &mut GetVerbs) {
    if event.kind != VerbKind::Other
        || !event.can_access
        || !event.can_interact
        || !event.can_complex_interact
    {
        return;
    }
    let Some(modes) = world.get::<BatteryWeaponFireModes>(uid).cloned() else {
        return;
    };
    if modes.fire_modes.len() < 2 || !crate::access::is_allowed(world, event.user, uid) {
        return;
    }
    let user = event.user;
    for (index, mode) in modes.fire_modes.iter().enumerate() {
        let mut verb = Verb::new(
            VerbKind::Other,
            prototype_name(world, &mode.prototype),
            move |world| {
                try_set_fire_mode(world, uid, index, Some(user));
            },
        );
        verb.priority = 1;
        verb.category = Some("verb-categories-select-type".into());
        verb.disabled = index == modes.current_fire_mode;
        verb.do_contact_interaction = Some(true);
        event.verbs.push(verb);
    }
}

fn on_fire_modes_examine(world: &mut World, uid: Entity, event: &mut Examined) {
    let Some(modes) = world.get::<BatteryWeaponFireModes>(uid).cloned() else {
        return;
    };
    if modes.fire_modes.len() < 2 {
        return;
    }
    let Some(mode) = modes.fire_modes.get(modes.current_fire_mode) else {
        return;
    };
    let name = prototype_name(world, &mode.prototype);
    let text = loc(world, "gun-set-fire-mode-examine", &[("mode", name.into())]);
    event.push_markup(text, 0);
}

// Подзарядка запаса.

/// Начать отсчёт подзарядки после выстрела (`Reset`).
pub fn reset_recharge(world: &mut World, uid: Entity) {
    let time = now(world);
    let Some(mut recharge) = world.get_mut::<RechargeBasicEntityAmmo>(uid) else {
        return;
    };
    if recharge.next_charge.is_none_or(|next| next < time) {
        recharge.next_charge = Some(time + f64::from(recharge.recharge_cooldown));
    }
}

fn update_recharge(world: &mut World) {
    let time = now(world);
    let due: Vec<(Entity, u32)> = world
        .query::<(Entity, &RechargeBasicEntityAmmo, &BasicEntityAmmoProvider)>()
        .iter(world)
        .filter_map(|(e, recharge, ammo)| {
            let count = ammo.count?;
            (Some(count) != ammo.capacity && recharge.next_charge.is_some_and(|t| t <= time))
                .then_some((e, count))
        })
        .collect();
    for (uid, count) in due {
        if update_basic_entity_ammo_count(world, uid, count + 1)
            && let Some(sound) = world
                .get::<RechargeBasicEntityAmmo>(uid)
                .and_then(|r| r.recharge_sound.clone())
        {
            world.play_entity(&sound, uid, None);
        }
        let full = world
            .get::<BasicEntityAmmoProvider>(uid)
            .is_some_and(|a| a.count == a.capacity);
        if let Some(mut recharge) = world.get_mut::<RechargeBasicEntityAmmo>(uid) {
            recharge.next_charge = if full {
                None
            } else {
                recharge
                    .next_charge
                    .map(|t| t + f64::from(recharge.recharge_cooldown))
            };
        }
    }
}

fn on_recharge_examine(world: &mut World, uid: Entity, event: &mut Examined) {
    let Some(recharge) = world.get::<RechargeBasicEntityAmmo>(uid).cloned() else {
        return;
    };
    if !recharge.show_examine_text {
        return;
    }
    let full = world
        .get::<BasicEntityAmmoProvider>(uid)
        .is_none_or(|a| a.count == a.capacity);
    let Some(next) = recharge.next_charge.filter(|_| !full) else {
        event.push_markup(loc(world, "recharge-basic-entity-ammo-full", &[]), 0);
        return;
    };
    let left = ((next - now(world)) * 10.0).round() / 10.0;
    let text = loc(
        world,
        "recharge-basic-entity-ammo-can-recharge",
        &[("seconds", left.into())],
    );
    event.push_markup(text, 0);
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<BatteryAmmoProvider>();
    world.register_net_serde::<BatteryAmmoProvider>();
    world.register_data_component::<BatteryWeaponFireModes>();
    world.register_net_serde::<BatteryWeaponFireModes>();
    world.register_data_component::<RechargeBasicEntityAmmo>();
    world.register_data_component::<RechargeCycleAmmo>();
    world.subscribe::<BatteryAmmoProvider, Examined>(|world, uid, event| {
        let shots = world.get::<BatteryAmmoProvider>(uid).map_or(0, |b| b.shots);
        let text = loc(
            world,
            "gun-battery-examine",
            &[
                ("color", AMMO_EXAMINE_COLOR.into()),
                ("count", shots.into()),
            ],
        );
        event.push_markup(text, 0);
    });
    world.subscribe::<BatteryWeaponFireModes, Examined>(on_fire_modes_examine);
    world.subscribe::<RechargeBasicEntityAmmo, Examined>(on_recharge_examine);
    if !side.is_server() {
        return;
    }
    world.subscribe::<BatteryAmmoProvider, ComponentStartup>(|world, uid, _| {
        update_shots(world, uid);
    });
    world.subscribe::<BatteryAmmoProvider, TakeAmmo>(on_battery_take_ammo);
    world.subscribe::<BatteryAmmoProvider, GetAmmoCount>(|world, uid, event| {
        if let Some(component) = world.get::<BatteryAmmoProvider>(uid) {
            event.count = component.shots;
            event.capacity = component.capacity;
        }
    });
    world.subscribe::<BatteryAmmoProvider, PowerCellChanged>(|world, uid, _| {
        update_shots(world, uid);
    });
    world.subscribe::<BatteryAmmoProvider, ChargeChanged>(|world, uid, event| {
        update_shots(world, uid);
        let event = *event;
        update_next_update(world, uid, &event);
    });
    world.subscribe::<BatteryWeaponFireModes, UseInHand>(|world, uid, event| {
        if event.handled {
            return;
        }
        event.handled = true;
        try_cycle_fire_mode(world, uid, Some(event.user));
    });
    world.subscribe::<BatteryWeaponFireModes, GetVerbs>(on_fire_modes_verbs);
    world.subscribe::<RechargeBasicEntityAmmo, MapInit>(|world, uid, _| {
        let time = now(world);
        if let Some(mut recharge) = world.get_mut::<RechargeBasicEntityAmmo>(uid) {
            recharge.next_charge = Some(time);
        }
    });
    world.subscribe::<RechargeCycleAmmo, ActivateInWorld>(|world, uid, event| {
        if !event.complex || event.handled {
            return;
        }
        let Some(provider) = world.get::<BasicEntityAmmoProvider>(uid).cloned() else {
            return;
        };
        let Some(count) = provider.count else {
            return;
        };
        if provider.capacity.is_some_and(|c| count >= c) {
            return;
        }
        update_basic_entity_ammo_count(world, uid, count + 1);
        event.handled = true;
    });
    world.add_game_systems(Update, (update_battery, update_recharge));
}

#[cfg(test)]
mod tests;
