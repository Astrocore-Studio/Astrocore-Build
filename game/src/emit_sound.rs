//! Звуки от предметов по событиям: использование в руке, «использовать» в мире, взяли в руку,
//! выпустили, бросили, приземлился (не в космосе), ударился с силой (громче на скорости),
//! открыли окно, появился, применили к нему предмет из белого списка; звук через случайные
//! промежутки (с питанием, у живых — пока живы). Образец — `SharedEmitSoundSystem`,
//! `EmitSoundSystem` сервера, `BaseEmitSoundComponent` и его виды (`EmitSoundOnUse`,
//! `…OnActivate`, `…OnPickup`, `…OnDrop`, `…OnThrow`, `…OnLand`, `…OnCollide`, `…OnUIOpen`,
//! `…OnSpawn`, `…OnInteractUsing`), `SpamEmitSoundComponent`,
//! `SpamEmitSoundRequirePowerSystem`, `SoundWhileAliveComponent` SS14 @ 2f4a2aad.
//!
//! Нет пока: включения повторяющегося звука от подачи батареи (`PowerNetBatterySupplyEvent`) —
//! вместе с сетевыми батареями.

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{
    EventWorldExt, GameTime, GameWorldExt, MapInit, MetaData, RegistryWorldExt, Update,
};
use astrocore_map::{MapWorldExt, Transform, TransformWorldExt};
use astrocore_physics::{Fixtures, Physics, StartCollide};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::activatable_ui::AfterActivatableUiOpen;
use crate::examine::loc;
use crate::hands::{Dropped, GotEquippedHand};
use crate::interaction::{ActivateInWorld, InteractUsing, UseInHand};
use crate::mobs::{MobState, MobStateChanged};
use crate::popups::{PopupType, PopupWorldExt};
use crate::power::PowerChanged;
use crate::throwing::{Land, Thrown};
use crate::whitelist::EntityWhitelist;

/// Пауза между звуками удара (`CollideCooldown`).
const COLLIDE_COOLDOWN: f64 = 0.2;
const MAX_VOLUME_VELOCITY: f32 = 10.0;
const MIN_VOLUME: f32 = -10.0;
const MAX_VOLUME: f32 = 2.0;

fn yes() -> bool {
    true
}

macro_rules! simple_emit_sound {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase")]
        pub struct $name {
            pub sound: Option<SoundSpecifier>,
            #[serde(default)]
            pub positional: bool,
        }
    };
}

simple_emit_sound!(
    /// Взяли в руку (`EmitSoundOnPickupComponent`).
    EmitSoundOnPickup
);
simple_emit_sound!(
    /// Выпустили из рук (`EmitSoundOnDropComponent`).
    EmitSoundOnDrop
);
simple_emit_sound!(
    /// Бросили (`EmitSoundOnThrowComponent`).
    EmitSoundOnThrow
);
simple_emit_sound!(
    /// Приземлился (`EmitSoundOnLandComponent`).
    EmitSoundOnLand
);
simple_emit_sound!(
    /// Появился (`EmitSoundOnSpawnComponent`).
    EmitSoundOnSpawn
);

/// Использовали в руке (`EmitSoundOnUseComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmitSoundOnUse {
    pub sound: Option<SoundSpecifier>,
    #[serde(default)]
    pub positional: bool,
    #[serde(default = "yes")]
    pub handle: bool,
}

/// «Использовать» в мире (`EmitSoundOnActivateComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmitSoundOnActivate {
    pub sound: Option<SoundSpecifier>,
    #[serde(default)]
    pub positional: bool,
    #[serde(default = "yes")]
    pub handle: bool,
}

/// Применили предмет из белого списка (`EmitSoundOnInteractUsingComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmitSoundOnInteractUsing {
    pub sound: Option<SoundSpecifier>,
    #[serde(default)]
    pub positional: bool,
    pub whitelist: EntityWhitelist,
}

/// Открыли окно; кто в чёрном списке — без звука (`EmitSoundOnUIOpenComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmitSoundOnUiOpen {
    pub sound: Option<SoundSpecifier>,
    #[serde(default)]
    pub positional: bool,
    #[serde(default)]
    pub blacklist: Option<EntityWhitelist>,
}

fn three() -> f32 {
    3.0
}

/// Ударился (`EmitSoundOnCollideComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmitSoundOnCollide {
    pub sound: Option<SoundSpecifier>,
    #[serde(default)]
    pub positional: bool,
    #[serde(rename = "minVelocity", default = "three")]
    pub minimum_velocity: f32,
    #[serde(default)]
    pub next_sound: f64,
}

fn two() -> f64 {
    2.0
}

/// Звук через случайные промежутки (`SpamEmitSoundComponent`). Времена — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpamEmitSound {
    pub sound: Option<SoundSpecifier>,
    #[serde(default)]
    pub positional: bool,
    #[serde(default)]
    pub next_sound: f64,
    #[serde(default = "two", deserialize_with = "crate::signal_timer::seconds")]
    pub min_interval: f64,
    #[serde(default = "two", deserialize_with = "crate::signal_timer::seconds")]
    pub max_interval: f64,
    #[serde(default, rename = "popUp")]
    pub pop_up: Option<String>,
    #[serde(default = "yes")]
    pub enabled: bool,
}

/// Повторяющийся звук — только с питанием (`SpamEmitSoundRequirePowerComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct SpamEmitSoundRequirePower {}

/// Повторяющийся звук и окружение — пока жив (`SoundWhileAliveComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct SoundWhileAlive {}

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

/// Проиграть звук (`TryEmitSound`): от сущности или из её точки. Предсказания нет — все
/// звуки играет сервер.
pub fn try_emit_sound(
    world: &mut World,
    entity: Entity,
    sound: Option<&SoundSpecifier>,
    positional: bool,
) {
    let Some(sound) = sound else {
        return;
    };
    if positional {
        if let Some(at) = world.map_coordinates(entity) {
            world.play_at(sound, at, None);
        }
    } else {
        world.play_entity(sound, entity, None);
    }
}

/// Приземлился (`OnEmitSoundOnLand`): только на гриде и не в космосе.
fn on_land(world: &mut World, entity: Entity, event: &mut Land) {
    if !event.play_sound || !lands_with_sound(world, entity) {
        return;
    }
    let Some(component) = world.get::<EmitSoundOnLand>(entity).cloned() else {
        return;
    };
    try_emit_sound(
        world,
        entity,
        component.sound.as_ref(),
        component.positional,
    );
}

/// Звучит ли падение здесь: на гриде и не в космосе; грид-карта звучит всегда.
pub fn lands_with_sound(world: &mut World, entity: Entity) -> bool {
    let Some(transform) = world.get::<Transform>(entity) else {
        return false;
    };
    let (Some(grid), map) = (transform.grid(), transform.map()) else {
        return false;
    };
    if Some(grid) == map {
        return true;
    }
    let tile = world
        .map_coordinates(entity)
        .and_then(|at| world.tile_at(at))
        .map(|tile| tile.tile.type_id);
    match tile {
        Some(type_id) => type_id != 0 && !crate::atmos::is_space_tile(world, type_id),
        None => false,
    }
}

/// Удар (`OnEmitSoundOnCollide`): твёрдые фикстуры, скорость не меньше порога, громкость от
/// −10 до +2 по скорости, пауза 0,2 с.
fn on_collide(world: &mut World, entity: Entity, event: &mut StartCollide) {
    let Some(component) = world.get::<EmitSoundOnCollide>(entity).cloned() else {
        return;
    };
    let hard = |world: &World, owner: Entity, fixture: &str| {
        world
            .get::<Fixtures>(owner)
            .and_then(|f| f.fixtures.get(fixture))
            .is_some_and(|f| f.hard)
    };
    if !hard(world, entity, &event.our_fixture)
        || !hard(world, event.other_entity, &event.other_fixture)
    {
        return;
    }
    let Some(speed) = world
        .get::<Physics>(entity)
        .map(|p| p.linear_velocity.length())
    else {
        return;
    };
    let time = now(world);
    let paused = world.get::<MetaData>(entity).is_some_and(MetaData::paused);
    if speed < component.minimum_velocity || time < component.next_sound || paused {
        return;
    }
    let fraction = ((speed - component.minimum_velocity) / MAX_VOLUME_VELOCITY).min(1.0);
    let volume = MIN_VOLUME + (MAX_VOLUME - MIN_VOLUME) * fraction;
    if let Some(mut stored) = world.get_mut::<EmitSoundOnCollide>(entity) {
        stored.next_sound = time + COLLIDE_COOLDOWN;
    }
    if let Some(sound) = &component.sound {
        let mut params = sound.params();
        params.volume += volume;
        world.play_entity(&sound.clone().with_params(params), entity, None);
    }
}

/// Новый промежуток (`SpamEmitSoundReset`).
fn spam_reset(world: &mut World, entity: Entity) {
    let Some(component) = world.get::<SpamEmitSound>(entity).cloned() else {
        return;
    };
    let interval = if component.min_interval < component.max_interval {
        component.min_interval
            + (component.max_interval - component.min_interval)
                * crate::random::random(world).next_f64()
    } else {
        component.max_interval
    };
    let next = now(world) + interval;
    if let Some(mut stored) = world.get_mut::<SpamEmitSound>(entity) {
        stored.next_sound = next;
    }
}

/// Включить или выключить повторяющийся звук (`SetEnabled`).
pub fn set_spam_enabled(world: &mut World, entity: Entity, enabled: bool) {
    let changed = match world.get_mut::<SpamEmitSound>(entity) {
        Some(mut component) if component.enabled != enabled => {
            component.enabled = enabled;
            true
        }
        _ => false,
    };
    if changed && enabled {
        spam_reset(world, entity);
    }
}

fn update(world: &mut World) {
    let time = now(world);
    let due: Vec<(Entity, SpamEmitSound)> = world
        .query::<(Entity, &SpamEmitSound)>()
        .iter(world)
        .filter(|(_, s)| s.enabled && time >= s.next_sound)
        .map(|(e, s)| (e, s.clone()))
        .collect();
    for (entity, spam) in due {
        if let Some(key) = &spam.pop_up {
            let text = loc(world, key, &[]);
            world.popup_entity(&text, entity, PopupType::Small);
        }
        try_emit_sound(world, entity, spam.sound.as_ref(), spam.positional);
        spam_reset(world, entity);
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<EmitSoundOnUse>();
    world.register_data_component::<EmitSoundOnActivate>();
    world.register_data_component::<EmitSoundOnPickup>();
    world.register_data_component::<EmitSoundOnDrop>();
    world.register_data_component::<EmitSoundOnThrow>();
    world.register_data_component::<EmitSoundOnLand>();
    world.register_data_component::<EmitSoundOnSpawn>();
    world.register_data_component::<EmitSoundOnCollide>();
    world.register_data_component::<EmitSoundOnInteractUsing>();
    world.register_data_component_as::<EmitSoundOnUiOpen>("EmitSoundOnUIOpen");
    world.register_data_component::<SpamEmitSound>();
    world.register_data_component::<SpamEmitSoundRequirePower>();
    world.register_data_component::<SoundWhileAlive>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<EmitSoundOnSpawn, MapInit>(|world, entity, _| {
        let Some(c) = world.get::<EmitSoundOnSpawn>(entity).cloned() else {
            return;
        };
        try_emit_sound(world, entity, c.sound.as_ref(), c.positional);
    });
    world.subscribe::<EmitSoundOnLand, Land>(on_land);
    // Обработанность намеренно не проверяется — как в SS14.
    world.subscribe::<EmitSoundOnUse, UseInHand>(|world, entity, event| {
        let Some(c) = world.get::<EmitSoundOnUse>(entity).cloned() else {
            return;
        };
        try_emit_sound(world, entity, c.sound.as_ref(), c.positional);
        if c.handle {
            event.handled = true;
        }
    });
    world.subscribe::<EmitSoundOnThrow, Thrown>(|world, entity, _| {
        let Some(c) = world.get::<EmitSoundOnThrow>(entity).cloned() else {
            return;
        };
        try_emit_sound(world, entity, c.sound.as_ref(), c.positional);
    });
    world.subscribe::<EmitSoundOnActivate, ActivateInWorld>(|world, entity, event| {
        let Some(c) = world.get::<EmitSoundOnActivate>(entity).cloned() else {
            return;
        };
        try_emit_sound(world, entity, c.sound.as_ref(), c.positional);
        if c.handle {
            event.handled = true;
        }
    });
    world.subscribe::<EmitSoundOnPickup, GotEquippedHand>(|world, entity, _| {
        let Some(c) = world.get::<EmitSoundOnPickup>(entity).cloned() else {
            return;
        };
        try_emit_sound(world, entity, c.sound.as_ref(), c.positional);
    });
    world.subscribe::<EmitSoundOnDrop, Dropped>(|world, entity, _| {
        let Some(c) = world.get::<EmitSoundOnDrop>(entity).cloned() else {
            return;
        };
        try_emit_sound(world, entity, c.sound.as_ref(), c.positional);
    });
    world.subscribe::<EmitSoundOnInteractUsing, InteractUsing>(|world, entity, event| {
        let Some(c) = world.get::<EmitSoundOnInteractUsing>(entity).cloned() else {
            return;
        };
        if c.whitelist.is_valid(world, event.used) {
            try_emit_sound(world, entity, c.sound.as_ref(), c.positional);
        }
    });
    world.subscribe::<EmitSoundOnUiOpen, AfterActivatableUiOpen>(|world, entity, event| {
        let Some(c) = world.get::<EmitSoundOnUiOpen>(entity).cloned() else {
            return;
        };
        let blacklisted = c
            .blacklist
            .as_ref()
            .is_some_and(|b| b.is_valid(world, event.user));
        if !blacklisted {
            try_emit_sound(world, entity, c.sound.as_ref(), c.positional);
        }
    });
    world.subscribe::<EmitSoundOnCollide, StartCollide>(on_collide);
    world.subscribe::<SpamEmitSound, MapInit>(|world, entity, _| {
        spam_reset(world, entity);
        // Разброс, чтобы одинаковые звучали не разом.
        let max = world
            .get::<SpamEmitSound>(entity)
            .map_or(0.0, |s| s.max_interval);
        let shift = max * crate::random::random(world).next_f64();
        if let Some(mut stored) = world.get_mut::<SpamEmitSound>(entity) {
            stored.next_sound -= shift;
        }
    });
    world.subscribe::<SpamEmitSoundRequirePower, PowerChanged>(|world, entity, event| {
        set_spam_enabled(world, entity, event.powered);
    });
    world.subscribe::<SoundWhileAlive, MobStateChanged>(|world, entity, event| {
        // Не убирается, а выключается: могут оживить.
        if let Some(mut spam) = world.get_mut::<SpamEmitSound>(entity) {
            spam.enabled = event.new_state == MobState::Alive;
        }
        let alive = event.new_state != MobState::Dead;
        if let Some(mut ambient) = world.get_mut::<astrocore_audio::AmbientSound>(entity)
            && ambient.enabled != alive
        {
            ambient.enabled = alive;
        }
    });
    world.add_game_systems(Update, update);
}

#[cfg(test)]
mod tests;
