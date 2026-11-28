//! Излучатель и устройства с рабочим и холостым потреблением: включение рукой, питание,
//! автострельба, боеприпасы от электросети. Образец — `EmitterSystem`,
//! `GunSystem.AutoFire`, `NetworkPoweredAmmoProviderSystem`,
//! `ServerNetworkPoweredAmmoProviderSystem`, `PowerStateSystem` и `ServerPowerStateSystem`
//! SS14 @ 2f4a2aad.
//!
//! Нет пока: сигналов включения (связь устройств, 5.6б), выбора вида болта излучателя.

use astrocore_ecs::{EventWorldExt, GameTime, GameWorldExt, MapInit, RegistryWorldExt, Update};
use astrocore_map::{AnchorStateChanged, SpawnWorldExt};
use astrocore_net::AppearanceWorldExt;
use astrocore_physics::{BodyType, Physics};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::examine::loc;
use crate::guns::{Gun, TakeAmmo, attempt_shoot_self};
use crate::interaction::ActivateInWorld;
use crate::popups::{PopupType, PopupWorldExt};
use crate::power::{
    ApcPowerReceiver, PowerChanged, PowerConsumer, PowerConsumerReceivedChanged, is_powered,
};

/// Оружие стреляет само, пока включено (`AutoShootGunComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct AutoShootGun {
    #[serde(default)]
    pub enabled: bool,
}

/// Боеприпасы из электросети: каждый выстрел создаёт снаряд прототипа
/// (`NetworkPoweredAmmoProviderComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkPoweredAmmoProvider {
    pub prototype: String,
}

/// Устройство с рабочим и холостым потреблением (`PowerStateComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PowerState {
    #[serde(default)]
    pub is_turned_on: bool,
    #[serde(default)]
    pub is_operating: bool,
    #[serde(default = "idle_draw")]
    pub idle_power_draw: f32,
    #[serde(default = "working_draw")]
    pub working_power_draw: f32,
    #[serde(default = "yes")]
    pub ensure_apc: bool,
    /// Рисунок слоя огней в работе и при нехватке питания.
    #[serde(default = "beam")]
    pub working_state: Option<String>,
    #[serde(default = "underpowered")]
    pub underpowered_state: Option<String>,
}

fn beam() -> Option<String> {
    Some("beam".into())
}
fn underpowered() -> Option<String> {
    Some("underpowered".into())
}

fn idle_draw() -> f32 {
    20.0
}
fn working_draw() -> f32 {
    350.0
}
fn yes() -> bool {
    true
}

/// Излучатель (`EmitterComponent`). Выбора вида болта пока нет.
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Emitter {
    #[serde(default)]
    pub selectable_types: Vec<String>,
}

/// Вид устройства (`PowerStateDeviceVisuals.VisualState`): `On`, `Underpowered`, `Off`.
pub const POWER_STATE_VISUALS: &str = "enum.PowerStateDeviceVisuals.VisualState";

/// Устройство заработало или встало (`OperatingStateChanged`). На устройстве.
#[derive(Debug, Clone, Copy)]
pub struct OperatingStateChanged {
    pub is_operating: bool,
}

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

// Питание.

/// Мощность и наличие питания (`SetPowerLoadGetHasPower`).
fn set_load_get_has_power(world: &mut World, entity: Entity, working: bool) -> bool {
    let Some(state) = world.get::<PowerState>(entity).cloned() else {
        return false;
    };
    let draw = if working {
        state.working_power_draw
    } else {
        state.idle_power_draw
    };
    if let Some(mut receiver) = world.get_mut::<ApcPowerReceiver>(entity) {
        receiver.power_load = draw;
        if is_powered(world, entity) {
            return true;
        }
    }
    let Some(mut consumer) = world.get_mut::<PowerConsumer>(entity) else {
        return false;
    };
    consumer.draw_rate = draw;
    consumer.draw_rate <= consumer.received_power
}

fn set_is_powered_state(world: &mut World, entity: Entity, has_power: bool) {
    let Some(state) = world.get::<PowerState>(entity).cloned() else {
        return;
    };
    let visual = match (has_power, state.is_turned_on) {
        (true, true) => "On",
        (false, true) => "Underpowered",
        _ => "Off",
    };
    world.set_appearance(entity, POWER_STATE_VISUALS, visual);
    let operating = state.is_turned_on && has_power;
    if state.is_operating == operating {
        return;
    }
    if let Some(mut state) = world.get_mut::<PowerState>(entity) {
        state.is_operating = operating;
    }
    world.raise(
        entity,
        &mut OperatingStateChanged {
            is_operating: operating,
        },
    );
}

/// Включить или выключить устройство (`SetWorkingState`).
pub fn set_working_state(world: &mut World, entity: Entity, working: bool) {
    let Some(state) = world.get::<PowerState>(entity) else {
        return;
    };
    if state.is_turned_on == working {
        return;
    }
    if let Some(mut state) = world.get_mut::<PowerState>(entity) {
        state.is_turned_on = working;
    }
    let has_power = set_load_get_has_power(world, entity, working);
    set_is_powered_state(world, entity, has_power);
}

/// Включено ли устройство (`GetWorkingState`).
pub fn working_state(world: &World, entity: Entity) -> bool {
    world
        .get::<PowerState>(entity)
        .is_some_and(|s| s.is_turned_on)
}

// Стрельба.

/// Снаряды из сети (`OnTakeAmmo`): каждый выстрел — новый снаряд у оружия.
fn on_take_ammo(world: &mut World, gun: Entity, event: &mut TakeAmmo) {
    let Some(prototype) = world
        .get::<NetworkPoweredAmmoProvider>(gun)
        .map(|p| p.prototype.clone())
    else {
        return;
    };
    for _ in 0..event.shots {
        if let Ok(ammo) = world.spawn_attached(&prototype, event.coordinates) {
            let shootable = crate::gun_ammo::ensure_shootable(world, ammo);
            event.ammo.push((Some(ammo), shootable));
        }
    }
}

/// Автострельба (`GunSystem.Update`).
fn auto_fire(world: &mut World) {
    let time = now(world);
    let ready: Vec<Entity> = world
        .query::<(Entity, &Gun, &AutoShootGun)>()
        .iter(world)
        .filter(|(_, gun, auto)| auto.enabled && gun.next_fire <= time)
        .map(|(e, _, _)| e)
        .collect();
    for gun in ready {
        attempt_shoot_self(world, gun);
    }
}

fn set_auto_shoot(world: &mut World, gun: Entity, enabled: bool) {
    if let Some(mut auto) = world.get_mut::<AutoShootGun>(gun) {
        auto.enabled = enabled;
    }
}

fn is_static(world: &World, entity: Entity) -> bool {
    world
        .get::<Physics>(entity)
        .is_some_and(|b| b.body_type == BodyType::Static)
}

/// Включить или выключить рукой (`ToggleActive`): только закреплённое устройство.
fn on_activate(world: &mut World, gun: Entity, event: &mut ActivateInWorld) {
    if event.handled || !event.complex {
        return;
    }
    let user = event.user;
    if crate::lock::is_locked(world, gun) {
        let name = astrocore_loc::EntityNameWorldExt::entity_arg(world, gun);
        let text = loc(world, "gun-access-locked", &[("target", name.into())]);
        world.popup_entity_for(&text, gun, user, PopupType::Small);
        return;
    }
    event.handled = true;
    let name = astrocore_loc::EntityNameWorldExt::entity_arg(world, gun);
    if !is_static(world, gun) {
        let text = loc(world, "gun-not-anchored", &[("target", name.into())]);
        world.popup_entity_for(&text, gun, user, PopupType::Small);
        return;
    }
    let working = working_state(world, gun);
    set_working_state(world, gun, !working);
    let key = if working {
        "gun-toggle-off"
    } else {
        "gun-toggle-on"
    };
    let text = loc(world, key, &[("target", name.into())]);
    world.popup_entity_for(&text, gun, user, PopupType::Small);
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<AutoShootGun>();
    world.register_data_component::<NetworkPoweredAmmoProvider>();
    world.register_data_component::<PowerState>();
    world.register_data_component::<Emitter>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<PowerState, MapInit>(|world, entity, _| {
        let Some(state) = world.get::<PowerState>(entity).cloned() else {
            return;
        };
        if state.ensure_apc && world.get::<ApcPowerReceiver>(entity).is_none() {
            world.entity_mut(entity).insert(ApcPowerReceiver {
                needs_power: true,
                power_disabled: false,
                power_load: state.idle_power_draw,
                received_power: 0.0,
            });
        }
        let has_power = set_load_get_has_power(world, entity, state.is_turned_on);
        set_is_powered_state(world, entity, has_power);
    });
    world.subscribe::<PowerState, PowerChanged>(|world, entity, event| {
        if working_state(world, entity) {
            set_is_powered_state(world, entity, event.powered);
        }
    });
    world.subscribe::<PowerState, PowerConsumerReceivedChanged>(|world, entity, event| {
        if working_state(world, entity) {
            set_is_powered_state(world, entity, event.received_power >= event.draw_rate);
        }
    });
    world.subscribe::<NetworkPoweredAmmoProvider, OperatingStateChanged>(|world, gun, event| {
        set_auto_shoot(world, gun, event.is_operating);
    });
    world.subscribe::<NetworkPoweredAmmoProvider, ActivateInWorld>(on_activate);
    world.subscribe::<NetworkPoweredAmmoProvider, TakeAmmo>(on_take_ammo);
    world.subscribe::<NetworkPoweredAmmoProvider, AnchorStateChanged>(|world, gun, event| {
        if !event.anchored {
            set_working_state(world, gun, false);
        }
    });
    world.add_game_systems(Update, auto_fire);
}

#[cfg(test)]
mod tests;
