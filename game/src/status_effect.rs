//! Статус-эффекты на сущностях (новая система SS14): эффект — сущность из прототипа
//! (`StatusEffectStunned`, `StatusEffectKnockdown`…) в контейнере `status-effects` цели, со
//! временем начала и конца и белым/чёрным списком целей. Эффект начинает действовать в
//! момент начала (`StatusEffectApplied`), истёкший удаляется, при выемке из контейнера
//! поднимается `StatusEffectRemoved`. События цели пересылаются эффектам обёрткой
//! [`StatusEffectRelayed`] (ADR-0019). Образец — `StatusEffectsSystem`,
//! `StatusEffectSystem.API`, `StatusEffectSystem.Relay`, `StatusEffectAlertSystem`,
//! `PermanentStatusEffectsSystem`, `ExaminableStatusEffectSystem`, компоненты
//! `Content.Shared/StatusEffectNew` SS14 @ 2f4a2aad.
//!
//! Как в SS14: значок отложенного эффекта появляется сразу — его ставит смена конца эффекта.
//!
//! Старая система (словарь ключей в `StatusEffects`) — `status_effects.rs`.

use std::time::Duration;

use astrocore_ecs::{
    ComponentRemove, EventWorldExt, GameTime, GameWorldExt, LifecycleWorldExt, MapInit, MetaData,
    RegistryWorldExt, Update,
};
use astrocore_map::{
    ContainerKind, ContainerManager, ContainerWorldExt, EntInsertedIntoContainer,
    EntRemovedFromContainer, EntityCoordinates, SpawnWorldExt,
};
use astrocore_math::Vec2;
use astrocore_net::NetRegistryWorldExt;
use astrocore_prototypes::Prototypes;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::damage::Rejuvenate;
use crate::examine::{Examined, loc};
use crate::whitelist::{EntityWhitelist, check_both};

/// Контейнер эффектов на цели (`StatusEffectContainerComponent.ContainerId`).
pub const CONTAINER_ID: &str = "status-effects";

/// Время эффекта для клиента (сетевые поля `StatusEffectComponent`, ADR-0021): секунды
/// времени сервера. Сетевой компонент на сущности эффекта.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct StatusEffectTimes {
    pub start_effect_time: f64,
    pub end_effect_time: Option<f64>,
}

/// Переписать время эффектов в сетевой компонент, где оно поменялось.
fn sync_times(world: &mut World) {
    let changed: Vec<(Entity, StatusEffectTimes)> = world
        .query::<(Entity, &StatusEffect, Option<&StatusEffectTimes>)>()
        .iter(world)
        .filter_map(|(e, status, times)| {
            let wanted = StatusEffectTimes {
                start_effect_time: status.start_effect_time.as_secs_f64(),
                end_effect_time: status.end_effect_time.map(|t| t.as_secs_f64()),
            };
            (times != Some(&wanted)).then_some((e, wanted))
        })
        .collect();
    for (entity, times) in changed {
        world.entity_mut(entity).insert(times);
    }
}

/// Статус-эффект (`StatusEffectComponent`). Время — от начала игры.
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusEffect {
    /// На ком эффект.
    #[serde(skip)]
    pub applied_to: Option<Entity>,
    #[serde(skip)]
    pub start_effect_time: Duration,
    /// Конец; `None` — бессрочно.
    #[serde(skip)]
    pub end_effect_time: Option<Duration>,
    /// Эффект начал действовать.
    #[serde(default)]
    pub applied: bool,
    #[serde(default)]
    pub whitelist: Option<EntityWhitelist>,
    #[serde(default)]
    pub blacklist: Option<EntityWhitelist>,
}

/// У сущности есть контейнер эффектов (`StatusEffectContainerComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct StatusEffectContainer {}

/// Эффект снимается при полном исцелении (`RejuvenateRemovedStatusEffectComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct RejuvenateRemovedStatusEffect {}

/// Эффект переносится на клона (`CloneableStatusEffectComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct CloneableStatusEffect {}

fn yes() -> bool {
    true
}

/// Значок тревоги на время эффекта (`StatusEffectAlertComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusEffectAlert {
    #[serde(default)]
    pub alert: String,
    #[serde(default = "yes")]
    pub show_duration: bool,
}

/// Эффекты, которые у сущности всегда (`PermanentStatusEffectsComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermanentStatusEffects {
    #[serde(default)]
    pub status_effects: Vec<String>,
}

/// Строка при осмотре цели (`ExaminableStatusEffectComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExaminableStatusEffect {
    #[serde(default)]
    pub message_id: String,
    #[serde(default)]
    pub requires_conciousness: bool,
}

/// Эффект начал действовать (`StatusEffectAppliedEvent`). На эффекте.
#[derive(Debug, Clone, Copy)]
pub struct StatusEffectApplied {
    pub target: Entity,
}

/// Эффект снят (`StatusEffectRemovedEvent`). На эффекте.
#[derive(Debug, Clone, Copy)]
pub struct StatusEffectRemoved {
    pub target: Entity,
}

/// Перед добавлением эффекта (`BeforeStatusEffectAddedEvent`). На цели.
#[derive(Debug, Clone)]
pub struct BeforeStatusEffectAdded {
    pub effect: String,
    pub cancelled: bool,
}

/// Конец эффекта изменился (`StatusEffectEndTimeUpdatedEvent`). На эффекте.
#[derive(Debug, Clone, Copy)]
pub struct StatusEffectEndTimeUpdated {
    pub target: Entity,
    pub end_time: Option<Duration>,
}

/// Начало эффекта изменилось (`StatusEffectStartTimeUpdatedEvent`). На эффекте.
#[derive(Debug, Clone, Copy)]
pub struct StatusEffectStartTimeUpdated {
    pub target: Entity,
    pub start_time: Duration,
}

/// Событие цели, пересланное эффекту (`StatusEffectRelayedEvent<T>`). Обработчик может
/// менять `args` — изменения вернутся цели.
#[derive(Debug, Clone)]
pub struct StatusEffectRelayed<E> {
    pub args: E,
    pub applied_to: Entity,
}

fn now(world: &World) -> Duration {
    world.resource::<GameTime>().cur_time()
}

/// Эффекты цели в порядке добавления.
pub fn effects_of(world: &World, target: Entity) -> Vec<Entity> {
    if world.get::<StatusEffectContainer>(target).is_none() {
        return Vec::new();
    }
    world
        .container(target, CONTAINER_ID)
        .map(|c| c.entities().to_vec())
        .unwrap_or_default()
}

fn prototype_of(world: &World, entity: Entity) -> Option<String> {
    world
        .get::<MetaData>(entity)
        .and_then(|m| m.prototype.as_deref().map(str::to_owned))
}

/// Переслать событие эффектам цели (`RelayEvent`).
pub fn relay<E: Clone + 'static>(world: &mut World, target: Entity, args: &mut E) {
    let effects = effects_of(world, target);
    if effects.is_empty() {
        return;
    }
    let mut event = StatusEffectRelayed {
        args: args.clone(),
        applied_to: target,
    };
    for effect in effects {
        world.raise(effect, &mut event);
    }
    *args = event.args;
}

/// Пересылать событие `E` с цели её эффектам (строка `InitializeRelay`).
pub fn relay_event<E: Clone + Send + Sync + 'static>(world: &mut World) {
    world.subscribe::<StatusEffectContainer, E>(|world, target, event| {
        relay(world, target, event);
    });
}

/// Поля `StatusEffect` прототипа эффекта, без создания сущности.
fn prototype_status(world: &World, effect: &str) -> Option<StatusEffect> {
    let prototype = world.get_resource::<Prototypes>()?.entity(effect)?.clone();
    let component = prototype.component("StatusEffect")?;
    astrocore_data::from_node::<StatusEffect>(&component.node).ok()
}

/// Можно ли наложить эффект (`CanAddStatusEffect`).
pub fn can_add_status_effect(world: &mut World, target: Entity, effect: &str) -> bool {
    let Some(status) = prototype_status(world, effect) else {
        return false;
    };
    if !check_both(
        world,
        target,
        status.blacklist.as_ref(),
        status.whitelist.as_ref(),
    ) {
        return false;
    }
    let mut event = BeforeStatusEffectAdded {
        effect: effect.to_owned(),
        cancelled: false,
    };
    world.raise(target, &mut event);
    !event.cancelled
}

/// Эффект начинает действовать, если пора (`TryApplyStatusEffect`).
fn try_apply(world: &mut World, effect: Entity) -> bool {
    let Some(status) = world.get::<StatusEffect>(effect).cloned() else {
        return false;
    };
    let Some(target) = status.applied_to else {
        return false;
    };
    if status.applied || now(world) < status.start_effect_time {
        return false;
    }
    world.raise(effect, &mut StatusEffectApplied { target });
    if let Some(mut status) = world.get_mut::<StatusEffect>(effect) {
        status.applied = true;
    }
    true
}

fn set_end_time(world: &mut World, effect: Entity, end_time: Option<Duration>) {
    let Some(mut status) = world.get_mut::<StatusEffect>(effect) else {
        return;
    };
    if status.end_effect_time == end_time {
        return;
    }
    status.end_effect_time = end_time;
    let Some(target) = status.applied_to else {
        return;
    };
    world.raise(effect, &mut StatusEffectEndTimeUpdated { target, end_time });
}

fn set_start_time(world: &mut World, effect: Entity, start_time: Duration) {
    let Some(mut status) = world.get_mut::<StatusEffect>(effect) else {
        return;
    };
    if status.start_effect_time == start_time {
        return;
    }
    status.start_effect_time = start_time;
    let Some(target) = status.applied_to else {
        return;
    };
    world.raise(
        effect,
        &mut StatusEffectStartTimeUpdated { target, start_time },
    );
}

/// Продлить к текущему концу (`AddStatusEffectTime`); бессрочный не меняется.
fn add_time(world: &mut World, effect: Entity, delta: Duration, negative: bool) {
    let Some(end) = world
        .get::<StatusEffect>(effect)
        .and_then(|s| s.end_effect_time)
    else {
        return;
    };
    let end = if negative {
        end.saturating_sub(delta)
    } else {
        end + delta
    };
    set_end_time(world, effect, Some(end));
}

/// Конец не раньше `now + duration` (`UpdateStatusEffectTime`): `None` — бессрочно.
fn update_time(world: &mut World, effect: Entity, duration: Option<Duration>) {
    let Some(status) = world.get::<StatusEffect>(effect) else {
        return;
    };
    let Some(current) = status.end_effect_time else {
        return;
    };
    let new_end = match duration {
        Some(duration) => {
            let end = now(world) + duration;
            if current >= end {
                return;
            }
            Some(end)
        }
        None => None,
    };
    set_end_time(world, effect, new_end);
}

/// Отсрочка не позже `now + delay` (`UpdateStatusEffectDelay`).
fn update_delay(world: &mut World, effect: Entity, delay: Option<Duration>) {
    let time = now(world);
    let Some(start) = world
        .get::<StatusEffect>(effect)
        .map(|s| s.start_effect_time)
    else {
        return;
    };
    if time >= start {
        return;
    }
    let mut new_start = Duration::ZERO;
    if let Some(delay) = delay {
        new_start = time + delay;
        if start < new_start {
            return;
        }
    }
    set_start_time(world, effect, new_start);
}

/// Наложить новый эффект (`TryAddStatusEffect`): сущность в контейнер цели.
fn try_add(
    world: &mut World,
    target: Entity,
    effect: &str,
    duration: Option<Duration>,
    delay: Option<Duration>,
) -> Option<Entity> {
    if duration.is_some_and(|d| d.is_zero()) || !can_add_status_effect(world, target, effect) {
        return None;
    }
    if world.get::<StatusEffectContainer>(target).is_none() {
        world.entity_mut(target).insert(StatusEffectContainer {});
    }
    ensure_effects_container(world, target);
    let spawned = world
        .spawn_attached(effect, EntityCoordinates::new(target, Vec2::ZERO))
        .ok()?;
    if world.get::<StatusEffect>(spawned).is_none()
        || world
            .insert_into_container(spawned, target, CONTAINER_ID)
            .is_err()
    {
        world.delete_entity(spawned);
        return None;
    }
    let time = now(world);
    let end = duration.map(|d| time + delay.unwrap_or_default() + d);
    set_end_time(world, spawned, end);
    set_start_time(world, spawned, time + delay.unwrap_or_default());
    try_apply(world, spawned);
    Some(spawned)
}

/// Контейнер эффектов: виден снаружи и не загораживает свет (`OnStatusContainerInit`).
fn ensure_effects_container(world: &mut World, target: Entity) {
    world.ensure_container(target, CONTAINER_ID, ContainerKind::List);
    if let Some(mut manager) = world.get_mut::<ContainerManager>(target)
        && let Some(container) = manager.containers.get_mut(CONTAINER_ID)
        && (!container.show_ents || container.occludes_light)
    {
        container.show_ents = true;
        container.occludes_light = false;
    }
}

/// Добавить время или наложить (`TryAddStatusEffectDuration`).
pub fn try_add_status_effect_duration(
    world: &mut World,
    target: Entity,
    effect: &str,
    duration: Duration,
    delay: Option<Duration>,
) -> Option<Entity> {
    if duration.is_zero() {
        return None;
    }
    let Some(existing) = get_status_effect(world, target, effect) else {
        return try_add(world, target, effect, Some(duration), delay);
    };
    add_time(world, existing, duration, false);
    update_delay(world, existing, delay);
    Some(existing)
}

/// Задать длительность или наложить (`TrySetStatusEffectDuration`); `None` — бессрочно.
pub fn try_set_status_effect_duration(
    world: &mut World,
    target: Entity,
    effect: &str,
    duration: Option<Duration>,
    delay: Option<Duration>,
) -> Option<Entity> {
    if duration.is_some_and(|d| d.is_zero()) {
        return None;
    }
    let Some(existing) = get_status_effect(world, target, effect) else {
        return try_add(world, target, effect, duration, delay);
    };
    let applied = world.get::<StatusEffect>(existing)?.applied;
    let time = now(world);
    let end = duration.map(|d| match delay {
        Some(delay) if !applied => time + delay + d,
        _ => time + d,
    });
    set_end_time(world, existing, end);
    update_delay(world, existing, delay);
    Some(existing)
}

/// Продлить до длительности, но не укоротить (`TryUpdateStatusEffectDuration`); `None` —
/// бессрочно.
pub fn try_update_status_effect_duration(
    world: &mut World,
    target: Entity,
    effect: &str,
    duration: Option<Duration>,
    delay: Option<Duration>,
) -> Option<Entity> {
    if duration.is_some_and(|d| d.is_zero()) {
        return None;
    }
    let Some(existing) = get_status_effect(world, target, effect) else {
        return try_add(world, target, effect, duration, delay);
    };
    let applied = world.get::<StatusEffect>(existing)?.applied;
    let duration = duration.map(|d| match delay {
        Some(delay) if !applied => delay + d,
        _ => d,
    });
    update_time(world, existing, duration);
    update_delay(world, existing, delay);
    Some(existing)
}

/// Снять эффект (`TryRemoveStatusEffect`).
pub fn try_remove_status_effect(world: &mut World, target: Entity, effect: &str) -> bool {
    let Some(found) = get_status_effect(world, target, effect) else {
        return false;
    };
    if world.get::<StatusEffect>(found).is_none() {
        return false;
    }
    world.queue_delete(found);
    true
}

/// Есть ли эффект (`HasStatusEffect`).
pub fn has_status_effect(world: &World, target: Entity, effect: &str) -> bool {
    get_status_effect(world, target, effect).is_some()
}

/// Сущность эффекта (`TryGetStatusEffect`).
pub fn get_status_effect(world: &World, target: Entity, effect: &str) -> Option<Entity> {
    effects_of(world, target)
        .into_iter()
        .find(|e| prototype_of(world, *e).as_deref() == Some(effect))
}

/// Время эффекта: сущность, конец, начало (`TryGetTime`).
pub fn get_time(
    world: &World,
    target: Entity,
    effect: &str,
) -> Option<(Entity, Option<Duration>, Duration)> {
    let found = get_status_effect(world, target, effect)?;
    let status = world.get::<StatusEffect>(found)?;
    Some((found, status.end_effect_time, status.start_effect_time))
}

/// Добавить время (`TryAddTime`).
pub fn try_add_time(world: &mut World, target: Entity, effect: &str, time: Duration) -> bool {
    let Some(found) = get_status_effect(world, target, effect) else {
        return false;
    };
    add_time(world, found, time, false);
    true
}

/// Убавить время; `None` — снять (`TryRemoveTime`).
pub fn try_remove_time(
    world: &mut World,
    target: Entity,
    effect: &str,
    time: Option<Duration>,
) -> bool {
    let Some(time) = time else {
        return try_remove_status_effect(world, target, effect);
    };
    let Some(found) = get_status_effect(world, target, effect) else {
        return false;
    };
    add_time(world, found, time, true);
    true
}

/// Задать конец (`TrySetTime`).
pub fn try_set_time(world: &mut World, target: Entity, effect: &str, end: Duration) -> bool {
    let Some(found) = get_status_effect(world, target, effect) else {
        return false;
    };
    set_end_time(world, found, Some(end));
    true
}

/// Есть ли эффект с компонентом `T` (`HasEffectComp<T>`).
pub fn has_effect_comp<T: Component>(world: &World, target: Entity) -> bool {
    effects_of(world, target)
        .into_iter()
        .any(|e| world.get::<T>(e).is_some())
}

/// Эффекты с компонентом `T` (`TryEffectsWithComp<T>`).
pub fn effects_with_comp<T: Component>(world: &World, target: Entity) -> Vec<Entity> {
    effects_of(world, target)
        .into_iter()
        .filter(|e| world.get::<StatusEffect>(*e).is_some() && world.get::<T>(*e).is_some())
        .collect()
}

/// Самый поздний конец эффектов с `T`; `Some(None)` — бессрочный (`TryGetEffectsEndTimeWithComp`).
pub fn effects_end_time_with_comp<T: Component>(
    world: &World,
    target: Entity,
) -> Option<Option<Duration>> {
    let mut end = now(world);
    let mut found = false;
    for effect in effects_with_comp::<T>(world, target) {
        found = true;
        match world
            .get::<StatusEffect>(effect)
            .and_then(|s| s.end_effect_time)
        {
            None => return Some(None),
            Some(time) if time > end => end = time,
            Some(_) => {}
        }
    }
    found.then_some(Some(end))
}

/// Каждый такт: эффекты начинают действовать в срок, истёкшие удаляются (`Update`).
pub fn update(world: &mut World) {
    let time = now(world);
    let effects: Vec<Entity> = world
        .query::<(Entity, &StatusEffect)>()
        .iter(world)
        .map(|(e, _)| e)
        .collect();
    for effect in effects {
        try_apply(world, effect);
        let Some(status) = world.get::<StatusEffect>(effect) else {
            continue;
        };
        if let Some(end) = status.end_effect_time
            && time >= end
            && status.applied_to.is_some()
            && world.is_alive(effect)
        {
            world.queue_delete(effect);
        }
    }
}

/// Эффект реагента (`ModifyStatusEffect`).
#[derive(Debug)]
struct ModifyStatusEffect {
    effect_proto: String,
    time: Option<Duration>,
    kind: crate::status_effects::MetabolismType,
    delay: Duration,
}

impl crate::entity_effects::EffectKind for ModifyStatusEffect {
    fn apply(&self, world: &mut World, target: Entity, scale: f32, _: Option<Entity>) {
        use crate::status_effects::MetabolismType;
        let time = self.time.map(|t| t.mul_f32(scale.max(0.0)));
        let delay = Some(self.delay);
        let proto = &self.effect_proto;
        match self.kind {
            MetabolismType::Update => {
                try_update_status_effect_duration(world, target, proto, time, delay);
            }
            MetabolismType::Add => match time {
                Some(time) => {
                    try_add_status_effect_duration(world, target, proto, time, delay);
                }
                None => {
                    try_update_status_effect_duration(world, target, proto, None, delay);
                }
            },
            MetabolismType::Remove => {
                try_remove_time(world, target, proto, time);
            }
            MetabolismType::Set => {
                try_set_status_effect_duration(world, target, proto, time, delay);
            }
        }
    }
}

pub fn install(world: &mut World, side: Side) {
    {
        use crate::entity_effects::{EffectsWorldExt, text};
        use crate::status_effects::{MetabolismType, optional_seconds};
        world.register_effect("ModifyStatusEffect", |node| {
            Some(std::sync::Arc::new(ModifyStatusEffect {
                effect_proto: text(node, "effectProto")?,
                time: optional_seconds(node, "time", Some(2.0)),
                kind: MetabolismType::parse(node),
                delay: optional_seconds(node, "delay", Some(0.0)).unwrap_or_default(),
            }))
        });
    }
    world.register_data_component::<StatusEffect>();
    world.register_data_component::<StatusEffectContainer>();
    world.register_data_component::<RejuvenateRemovedStatusEffect>();
    world.register_data_component::<CloneableStatusEffect>();
    world.register_data_component::<StatusEffectAlert>();
    world.register_data_component::<PermanentStatusEffects>();
    world.register_data_component::<ExaminableStatusEffect>();
    world.register_net_serde::<StatusEffectTimes>();
    if !side.is_server() {
        return;
    }
    // Эффект в контейнере знает цель (`OnEntityInserted`); вынутый — снят (`OnEntityRemoved`).
    world.subscribe::<StatusEffectContainer, EntInsertedIntoContainer>(|world, target, event| {
        if &*event.container != CONTAINER_ID {
            return;
        }
        if let Some(mut status) = world.get_mut::<StatusEffect>(event.entity)
            && status.applied_to != Some(target)
        {
            status.applied_to = Some(target);
        }
    });
    world.subscribe::<StatusEffectContainer, EntRemovedFromContainer>(|world, target, event| {
        if &*event.container != CONTAINER_ID || world.get::<StatusEffect>(event.entity).is_none() {
            return;
        }
        world.raise(event.entity, &mut StatusEffectRemoved { target });
        if let Some(mut status) = world.get_mut::<StatusEffect>(event.entity) {
            status.applied_to = None;
        }
    });
    // Полное исцеление снимает дебаффы.
    relay_event::<Rejuvenate>(world);
    world.subscribe::<RejuvenateRemovedStatusEffect, StatusEffectRelayed<Rejuvenate>>(
        |world, effect, _| world.queue_delete(effect),
    );
    // Значок на время эффекта (`StatusEffectAlertSystem`).
    world.subscribe::<StatusEffectAlert, StatusEffectApplied>(|world, effect, event| {
        let Some(alert) = world.get::<StatusEffectAlert>(effect).cloned() else {
            return;
        };
        let end = world
            .get::<StatusEffect>(effect)
            .and_then(|s| s.end_effect_time);
        let cooldown = if alert.show_duration { end } else { None };
        crate::alerts::update_alert(world, event.target, &alert.alert, None, cooldown, false);
    });
    world.subscribe::<StatusEffectAlert, StatusEffectRemoved>(|world, effect, event| {
        if let Some(alert) = world
            .get::<StatusEffectAlert>(effect)
            .map(|a| a.alert.clone())
        {
            crate::alerts::clear_alert(world, event.target, &alert);
        }
    });
    world.subscribe::<StatusEffectAlert, StatusEffectEndTimeUpdated>(|world, effect, event| {
        let Some(alert) = world.get::<StatusEffectAlert>(effect).cloned() else {
            return;
        };
        let cooldown = if alert.show_duration {
            event.end_time
        } else {
            None
        };
        crate::alerts::update_alert(world, event.target, &alert.alert, None, cooldown, false);
    });
    // Постоянные эффекты (`PermanentStatusEffectsSystem`).
    world.subscribe::<PermanentStatusEffects, MapInit>(|world, entity, _| {
        let effects = world
            .get::<PermanentStatusEffects>(entity)
            .map(|p| p.status_effects.clone())
            .unwrap_or_default();
        for effect in effects {
            try_set_status_effect_duration(world, entity, &effect, None, None);
        }
    });
    world.subscribe::<PermanentStatusEffects, ComponentRemove>(|world, entity, _| {
        let effects = world
            .get::<PermanentStatusEffects>(entity)
            .map(|p| p.status_effects.clone())
            .unwrap_or_default();
        for effect in effects {
            try_remove_status_effect(world, entity, &effect);
        }
    });
    // Строка при осмотре (`ExaminableStatusEffectSystem`).
    relay_event::<Examined>(world);
    world.subscribe::<ExaminableStatusEffect, StatusEffectRelayed<Examined>>(
        |world, effect, event| {
            let Some(component) = world.get::<ExaminableStatusEffect>(effect).cloned() else {
                return;
            };
            let target = event.applied_to;
            if component.requires_conciousness
                && !crate::mobs::MobStateWorldExt::is_mob_alive(world, target)
            {
                return;
            }
            let arg = astrocore_loc::EntityNameWorldExt::entity_arg(world, target);
            let text = loc(world, &component.message_id, &[("target", arg.into())]);
            event.args.push_markup(text, 0);
        },
    );
    world.add_game_systems(Update, (update, sync_times));
}

#[cfg(test)]
mod tests;
