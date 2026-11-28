//! Статус-эффекты старой системы SS14: словарь «ключ → время» в `StatusEffects` цели,
//! разрешённые ключи (`allowed`) и прототипы `statusEffect` (значок, «всегда можно»). На время
//! эффекта цели добавляется компонент (`Jittering`, `Electrocuted`…) и снимается по
//! окончании. На ней пока дрожь, заикание, удар током, умиротворение (ADR-0019). Образец —
//! `StatusEffectsSystem`, `StatusEffectsComponent`, `StatusEffectPrototype`,
//! `GenericStatusEffect` SS14 @ 2f4a2aad.
//!
//! Новая система (эффекты-сущности) — `status_effect.rs`.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use astrocore_data::DataNode;
use astrocore_ecs::{
    ComponentRegistry, EventWorldExt, GameTime, GameWorldExt, LifecycleWorldExt, RegistryWorldExt,
    Update,
};
use astrocore_prototypes::Prototypes;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::alerts::AlertState;
use crate::damage::Rejuvenate;
use crate::entity_effects::{EffectKind, EffectsWorldExt, number, text};

/// Время эффекта: начало и конец; обновлять ли (`StatusEffectState`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatusEffectState {
    pub cooldown: (Duration, Duration),
    pub cooldown_refresh: bool,
    /// Компонент, добавленный на время эффекта.
    pub relevant_component: Option<String>,
}

/// Статус-эффекты сущности (`StatusEffectsComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StatusEffects {
    /// Эффекты, которые сущность может получить.
    pub allowed: Vec<String>,
    /// Идущие эффекты.
    #[serde(skip)]
    pub active_effects: BTreeMap<String, StatusEffectState>,
}

/// Есть идущие эффекты (`ActiveStatusEffectsComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq)]
pub struct ActiveStatusEffects;

/// Перед добавлением эффекта (`BeforeOldStatusEffectAddedEvent`): обработчик может запретить.
#[derive(Debug, Clone)]
pub struct BeforeStatusEffectAdded {
    pub key: String,
    pub cancelled: bool,
}

/// Эффект добавлен или продлён (`StatusEffectAddedEvent`). На цели.
#[derive(Debug, Clone)]
pub struct StatusEffectAdded {
    pub key: String,
}

/// Эффект кончился (`StatusEffectEndedEvent`). На цели.
#[derive(Debug, Clone)]
pub struct StatusEffectEnded {
    pub key: String,
}

fn now(world: &World) -> Duration {
    world.resource::<GameTime>().cur_time()
}

/// Прототип эффекта: значок и «всегда можно» (`StatusEffectPrototype`).
fn prototype(world: &World, key: &str) -> Option<(Option<String>, bool)> {
    let node = world
        .get_resource::<Prototypes>()?
        .resolved_node("statusEffect", key)?;
    let alert = node
        .get("alert")
        .and_then(DataNode::as_str)
        .map(str::to_owned);
    let always = node.get("alwaysAllowed").and_then(DataNode::as_str) == Some("true");
    Some((alert, always))
}

/// Можно ли наложить эффект (`CanApplyEffect`).
pub fn can_apply_effect(world: &mut World, entity: Entity, key: &str) -> bool {
    if world.get::<StatusEffects>(entity).is_none() {
        return false;
    }
    let mut event = BeforeStatusEffectAdded {
        key: key.to_owned(),
        cancelled: false,
    };
    world.raise(entity, &mut event);
    if event.cancelled {
        return false;
    }
    let Some((_, always_allowed)) = prototype(world, key) else {
        return false;
    };
    always_allowed
        || world
            .get::<StatusEffects>(entity)
            .is_some_and(|effects| effects.allowed.iter().any(|allowed| allowed == key))
}

/// Самое позднее время среди эффектов с этим значком (`GetAlertCooldown`).
fn alert_cooldown(world: &World, entity: Entity, alert: &str) -> Option<(Duration, Duration)> {
    let effects = world.get::<StatusEffects>(entity)?;
    let mut max: Option<(Duration, Duration)> = None;
    for (key, state) in &effects.active_effects {
        let same = prototype(world, key)
            .and_then(|(a, _)| a)
            .is_some_and(|a| a == alert);
        if same && max.is_none_or(|m| state.cooldown.1 > m.1) {
            max = Some(state.cooldown);
        }
    }
    max
}

fn show_effect_alert(world: &mut World, entity: Entity, key: &str) {
    let Some(alert) = prototype(world, key).and_then(|(a, _)| a) else {
        return;
    };
    let cooldown = alert_cooldown(world, entity, &alert);
    crate::alerts::show_alert_state(
        world,
        entity,
        AlertState {
            alert_type: alert,
            severity: None,
            cooldown,
            auto_remove: false,
            show_cooldown: true,
        },
    );
}

/// Наложить или продлить эффект (`TryAddStatusEffect`): `refresh` — продлить до времени,
/// иначе прибавить.
pub fn try_add_status_effect(
    world: &mut World,
    entity: Entity,
    key: &str,
    time: Duration,
    refresh: bool,
) -> bool {
    if !can_apply_effect(world, entity, key) {
        return false;
    }
    let start = now(world);
    let cooldown = (start, start + time);
    let Some(mut effects) = world.get_mut::<StatusEffects>(entity) else {
        return false;
    };
    let mut newly_active = false;
    match effects.active_effects.get_mut(key) {
        Some(state) => {
            state.cooldown_refresh = refresh;
            if refresh {
                if state.cooldown.1.saturating_sub(start) < time {
                    state.cooldown = cooldown;
                }
            } else {
                state.cooldown.1 += time;
            }
        }
        None => {
            effects.active_effects.insert(
                key.to_owned(),
                StatusEffectState {
                    cooldown,
                    cooldown_refresh: refresh,
                    relevant_component: None,
                },
            );
            newly_active = true;
        }
    }
    if newly_active && world.get::<ActiveStatusEffects>(entity).is_none() {
        world.entity_mut(entity).insert(ActiveStatusEffects);
    }
    show_effect_alert(world, entity, key);
    world.raise(
        entity,
        &mut StatusEffectAdded {
            key: key.to_owned(),
        },
    );
    true
}

fn component_info(world: &World, name: &str) -> Option<astrocore_ecs::ComponentInfo> {
    world.resource::<ComponentRegistry>().get(name).cloned()
}

fn has_component(world: &World, entity: Entity, name: &str) -> bool {
    component_info(world, name).is_some_and(|info| world.entity(entity).contains_id(info.id))
}

/// Наложить эффект и добавить компонент по имени (`TryAddStatusEffect(…, component)`).
pub fn try_add_status_effect_with(
    world: &mut World,
    entity: Entity,
    key: &str,
    time: Duration,
    refresh: bool,
    component: &str,
) -> bool {
    if world.get::<StatusEffects>(entity).is_none()
        || !try_add_status_effect(world, entity, key, time, refresh)
    {
        return false;
    }
    if has_component(world, entity, component) {
        return true;
    }
    let Some(info) = component_info(world, component) else {
        return true;
    };
    if let Ok(parsed) = info.parse(&DataNode::map(Default::default())) {
        parsed.component.insert_clone(world, entity);
        world.notify_comp_added(entity, info.id);
    }
    if let Some(mut effects) = world.get_mut::<StatusEffects>(entity)
        && let Some(state) = effects.active_effects.get_mut(key)
    {
        state.relevant_component = Some(component.to_owned());
    }
    true
}

/// Снять эффект и его компонент (`TryRemoveStatusEffect`).
pub fn try_remove_status_effect(world: &mut World, entity: Entity, key: &str) -> bool {
    let Some(state) = world
        .get::<StatusEffects>(entity)
        .and_then(|e| e.active_effects.get(key).cloned())
    else {
        return false;
    };
    let Some((alert, _)) = prototype(world, key) else {
        return false;
    };
    if let Some(name) = &state.relevant_component
        && let Some(info) = component_info(world, name)
    {
        world.remove_comp_id(entity, info.id);
    }
    if let Some(alert) = alert {
        crate::alerts::clear_alert(world, entity, &alert);
    }
    let empty = match world.get_mut::<StatusEffects>(entity) {
        Some(mut effects) => {
            effects.active_effects.remove(key);
            effects.active_effects.is_empty()
        }
        None => true,
    };
    if empty {
        world.entity_mut(entity).remove::<ActiveStatusEffects>();
    }
    world.raise(
        entity,
        &mut StatusEffectEnded {
            key: key.to_owned(),
        },
    );
    true
}

/// Снять все (`TryRemoveAllStatusEffects`); `true` — что-то не снялось.
pub fn try_remove_all_status_effects(world: &mut World, entity: Entity) -> bool {
    let keys: Vec<String> = world
        .get::<StatusEffects>(entity)
        .map(|e| e.active_effects.keys().cloned().collect())
        .unwrap_or_default();
    let mut failed = false;
    for key in keys {
        failed |= !try_remove_status_effect(world, entity, &key);
    }
    failed
}

/// Идёт ли эффект (`HasStatusEffect`).
pub fn has_status_effect(world: &World, entity: Entity, key: &str) -> bool {
    world
        .get::<StatusEffects>(entity)
        .is_some_and(|e| e.active_effects.contains_key(key))
}

/// Время эффекта (`TryGetTime`).
pub fn get_time(world: &World, entity: Entity, key: &str) -> Option<(Duration, Duration)> {
    Some(
        world
            .get::<StatusEffects>(entity)?
            .active_effects
            .get(key)?
            .cooldown,
    )
}

/// Прибавить время (`TryAddTime`).
pub fn try_add_time(world: &mut World, entity: Entity, key: &str, time: Duration) -> bool {
    let Some(mut effects) = world.get_mut::<StatusEffects>(entity) else {
        return false;
    };
    let Some(state) = effects.active_effects.get_mut(key) else {
        return false;
    };
    state.cooldown.1 += time;
    show_effect_alert(world, entity, key);
    true
}

/// Убавить время (`TryRemoveTime`): больше конца — не меняется.
pub fn try_remove_time(world: &mut World, entity: Entity, key: &str, time: Duration) -> bool {
    let Some(mut effects) = world.get_mut::<StatusEffects>(entity) else {
        return false;
    };
    let Some(state) = effects.active_effects.get_mut(key) else {
        return false;
    };
    if time > state.cooldown.1 {
        return false;
    }
    state.cooldown.1 -= time;
    show_effect_alert(world, entity, key);
    true
}

/// Задать время от текущего момента (`TrySetTime`).
pub fn try_set_time(world: &mut World, entity: Entity, key: &str, time: Duration) -> bool {
    let current = now(world);
    let Some(mut effects) = world.get_mut::<StatusEffects>(entity) else {
        return false;
    };
    let Some(state) = effects.active_effects.get_mut(key) else {
        return false;
    };
    state.cooldown = (current, current + time);
    true
}

/// Каждый такт: истёкшие эффекты снимаются (`Update`).
pub fn update(world: &mut World) {
    let time = now(world);
    let active: Vec<Entity> = world
        .query::<(Entity, &ActiveStatusEffects)>()
        .iter(world)
        .map(|(e, _)| e)
        .collect();
    for entity in active {
        let Some(effects) = world.get::<StatusEffects>(entity) else {
            world.entity_mut(entity).remove::<ActiveStatusEffects>();
            continue;
        };
        if effects.active_effects.is_empty() {
            world.entity_mut(entity).remove::<ActiveStatusEffects>();
            continue;
        }
        let ended: Vec<String> = effects
            .active_effects
            .iter()
            .filter(|(_, state)| time > state.cooldown.1)
            .map(|(key, _)| key.clone())
            .collect();
        for key in ended {
            try_remove_status_effect(world, entity, &key);
        }
    }
}

/// Как меняется время эффекта (`StatusEffectMetabolismType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MetabolismType {
    #[default]
    Update,
    Add,
    Remove,
    Set,
}

impl MetabolismType {
    pub fn parse(node: &DataNode) -> Self {
        match text(node, "type").as_deref() {
            Some("Add") => Self::Add,
            Some("Remove") => Self::Remove,
            Some("Set") => Self::Set,
            _ => Self::Update,
        }
    }
}

/// Необязательная длительность эффекта (`TimeSpan?`): нет поля — `default`, `null` — без
/// срока.
pub fn optional_seconds(node: &DataNode, key: &str, default: Option<f32>) -> Option<Duration> {
    match node.get(key).and_then(DataNode::as_str) {
        Some(value) if value.trim() == "null" => None,
        Some(value) => value
            .trim()
            .parse::<f32>()
            .ok()
            .map(|s| Duration::from_secs_f32(s.max(0.0))),
        None => default.map(|s| Duration::from_secs_f32(s.max(0.0))),
    }
}

/// Длительность поля эффекта, секунды (`TimeSpan`).
pub fn seconds_field(node: &DataNode, key: &str, default: f32) -> Duration {
    Duration::from_secs_f32(number(node, key).unwrap_or(default).max(0.0))
}

/// Эффект старой системы (`GenericStatusEffect`).
#[derive(Debug)]
struct GenericStatusEffect {
    key: String,
    component: String,
    time: Duration,
    kind: MetabolismType,
}

impl EffectKind for GenericStatusEffect {
    fn apply(&self, world: &mut World, target: Entity, scale: f32, _: Option<Entity>) {
        let time = self.time.mul_f32(scale.max(0.0));
        match self.kind {
            MetabolismType::Update if !self.component.is_empty() => {
                try_add_status_effect_with(world, target, &self.key, time, true, &self.component);
            }
            MetabolismType::Add if !self.component.is_empty() => {
                try_add_status_effect_with(world, target, &self.key, time, false, &self.component);
            }
            MetabolismType::Remove => {
                try_remove_time(world, target, &self.key, time);
            }
            MetabolismType::Set => {
                try_set_time(world, target, &self.key, time);
            }
            _ => {}
        }
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<StatusEffects>();
    world.register_effect("GenericStatusEffect", |node| {
        Some(Arc::new(GenericStatusEffect {
            key: text(node, "key")?,
            component: text(node, "component").unwrap_or_default(),
            time: seconds_field(node, "time", 2.0),
            kind: MetabolismType::parse(node),
        }))
    });
    if !side.is_server() {
        return;
    }
    world.subscribe::<StatusEffects, Rejuvenate>(|world, entity, _| {
        try_remove_all_status_effects(world, entity);
    });
    world.add_game_systems(Update, update);
}

#[cfg(test)]
mod tests;
