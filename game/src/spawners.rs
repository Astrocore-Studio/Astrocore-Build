//! Спавнеры: при появлении на карте условный спавнер (`ConditionalSpawner`) ставит один из
//! прототипов, если нет правил или одно из них идёт (и снова — при старте правила из списка);
//! случайный (`RandomSpawner`) — редкий с шансом 5 %, иначе обычный с шансом, со сдвигом до
//! 0,2 и удаляется; по таблице (`EntityTableSpawner`) — всё, что выпало по таблице, со сдвигом
//! (стопки — одной кучей при `autoStack`) и удаляется; по таймеру (`TimedSpawner`) — раз в
//! интервал с шансом от минимума до максимума (не включая максимум, как `Next` в C#) рядом или
//! в своём контейнере; при исчезновении по времени (`SpawnOnDespawn`) — прототип на месте.
//! Повёрнуто, как спавнер. Образец — `ConditionalSpawnerSystem`, `SpawnerSystem`,
//! `SpawnOnDespawnSystem`, `ConditionalSpawnerComponent`, `RandomSpawnerComponent`,
//! `EntityTableSpawnerComponent`, `TimedSpawnerComponent`, `SpawnOnDespawnComponent`,
//! `TimedDespawnEvent` SS14 @ 2f4a2aad.
//!
//! Нет пока: спавнера декалей (`RandomDecalSpawner`) — вместе с декалями маппинга.

use std::collections::BTreeMap;

use astrocore_data::DataNode;
use astrocore_ecs::{
    EventWorldExt, GameTime, GameWorldExt, LifecycleWorldExt, MapInit, MetaData, RegistryWorldExt,
    Update,
};
use astrocore_map::{MapCoordinates, SpawnWorldExt, TransformWorldExt};
use astrocore_math::{Angle, Vec2};
use astrocore_prototypes::Prototypes;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::game_ticker::{ActiveGameRule, GameRuleEvent};
use crate::random::random;

fn one() -> f32 {
    1.0
}
fn rare() -> f32 {
    0.05
}
fn offset() -> f32 {
    0.2
}
fn yes() -> bool {
    true
}
fn minute() -> f64 {
    60.0
}
fn one_int() -> i32 {
    1
}

/// Условный спавнер (`ConditionalSpawnerComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConditionalSpawner {
    #[serde(default)]
    pub prototypes: Vec<String>,
    #[serde(default)]
    pub game_rules: Vec<String>,
    #[serde(default = "one")]
    pub chance: f32,
}

/// Случайный спавнер (`RandomSpawnerComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RandomSpawner {
    #[serde(default)]
    pub prototypes: Vec<String>,
    #[serde(default)]
    pub game_rules: Vec<String>,
    #[serde(default = "one")]
    pub chance: f32,
    #[serde(default)]
    pub rare_prototypes: Vec<String>,
    #[serde(default = "rare")]
    pub rare_chance: f32,
    #[serde(default = "offset")]
    pub offset: f32,
    #[serde(default = "yes")]
    pub delete_spawner_after_spawn: bool,
}

/// Спавнер по таблице (`EntityTableSpawnerComponent`): таблица — запись данных.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntityTableSpawner {
    pub table: DataNode,
    #[serde(default = "offset")]
    pub offset: f32,
    #[serde(default = "yes")]
    pub delete_spawner_after_spawn: bool,
    #[serde(default)]
    pub auto_stack: bool,
}

/// Спавнер по таймеру (`TimedSpawnerComponent`). Времена — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimedSpawner {
    #[serde(default)]
    pub prototypes: Vec<String>,
    #[serde(default = "one")]
    pub chance: f32,
    #[serde(default = "minute", deserialize_with = "crate::signal_timer::seconds")]
    pub interval_seconds: f64,
    #[serde(default = "one_int")]
    pub minimum_entities_spawned: i32,
    #[serde(default = "one_int")]
    pub maximum_entities_spawned: i32,
    #[serde(default)]
    pub next_fire: f64,
    #[serde(default)]
    pub allow_container_placement: bool,
}

/// Прототип при исчезновении по времени (`SpawnOnDespawnComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpawnOnDespawn {
    pub prototype: String,
}

/// Сущность исчезает по времени (`TimedDespawnEvent`). На сущности, до удаления.
#[derive(Debug, Clone, Copy)]
pub struct TimedDespawnEvent;

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

/// Идёт ли правило (`IsGameRuleActive`).
pub fn is_game_rule_active(world: &mut World, rule: &str) -> bool {
    world
        .query_filtered::<&MetaData, bevy_ecs::query::With<ActiveGameRule>>()
        .iter(world)
        .any(|m| m.prototype.as_deref() == Some(rule))
}

/// Место и поворот спавнера в мире.
fn placement(world: &World, spawner: Entity) -> Option<(MapCoordinates, f32)> {
    let coordinates = world.map_coordinates(spawner)?;
    let rotation = world.world_transform(spawner).map_or(0.0, |t| t.rotation.0);
    Some((coordinates, rotation))
}

/// Создать в точке карты с поворотом в мире (`Spawn(proto, coords, rotation)`).
fn spawn_rotated(
    world: &mut World,
    prototype: &str,
    at: MapCoordinates,
    rotation: f32,
) -> Option<Entity> {
    let entity = match world.spawn_on_map(prototype, at) {
        Ok(entity) => entity,
        Err(error) => {
            eprintln!("спавнер {prototype}: {error}");
            return None;
        }
    };
    let parent = world
        .parent(entity)
        .and_then(|p| world.world_transform(p))
        .map_or(0.0, |t| t.rotation.0);
    if rotation != parent {
        let _ = world.set_local_rotation(entity, Angle(rotation - parent));
    }
    Some(entity)
}

/// Случайный сдвиг в квадрате (`GetRandomOffset`, `NextVector2Box`).
fn random_offset(world: &mut World, at: MapCoordinates, offset: f32) -> MapCoordinates {
    let mut rng = random(world);
    let dx = rng.next_f32_range(-offset, offset);
    let dy = rng.next_f32_range(-offset, offset);
    MapCoordinates {
        position: at.position + Vec2::new(dx, dy),
        ..at
    }
}

fn pick(world: &mut World, list: &[String]) -> Option<String> {
    if list.is_empty() {
        return None;
    }
    let index = random(world).range(0, list.len() as i32) as usize;
    Some(list[index].clone())
}

fn conditional_spawn(world: &mut World, spawner: Entity, component: &ConditionalSpawner) {
    if component.chance != 1.0 && !random(world).prob(component.chance) {
        return;
    }
    if component.prototypes.is_empty() {
        eprintln!("у условного спавнера {spawner:?} пустой список прототипов");
        return;
    }
    if world.get_entity(spawner).is_err() {
        return;
    }
    let Some((at, rotation)) = placement(world, spawner) else {
        return;
    };
    if let Some(prototype) = pick(world, &component.prototypes) {
        spawn_rotated(world, &prototype, at, rotation);
    }
}

/// Условный спавнер на карте (`TrySpawn`): без правил — сразу, иначе — если одно идёт.
fn conditional_try_spawn(world: &mut World, spawner: Entity) {
    let Some(component) = world.get::<ConditionalSpawner>(spawner).cloned() else {
        return;
    };
    if component.game_rules.is_empty() {
        conditional_spawn(world, spawner, &component);
        return;
    }
    for rule in &component.game_rules {
        if is_game_rule_active(world, rule) {
            conditional_spawn(world, spawner, &component);
            return;
        }
    }
}

/// Что поставит случайный спавнер (`GetPrototypes`).
fn random_prototypes(world: &mut World, component: &RandomSpawner) -> Option<Vec<String>> {
    if !component.rare_prototypes.is_empty()
        && (component.rare_chance == 1.0 || random(world).prob(component.rare_chance))
    {
        return Some(component.rare_prototypes.clone());
    }
    if component.prototypes.is_empty() {
        eprintln!("у случайного спавнера пустой список прототипов");
        return None;
    }
    if component.chance == 1.0 || random(world).prob(component.chance) {
        return Some(component.prototypes.clone());
    }
    None
}

fn random_spawn(world: &mut World, spawner: Entity) {
    let Some(component) = world.get::<RandomSpawner>(spawner).cloned() else {
        return;
    };
    if let Some(list) = random_prototypes(world, &component)
        && let Some(prototype) = pick(world, &list)
        && let Some((at, rotation)) = placement(world, spawner)
    {
        let at = random_offset(world, at, component.offset);
        spawn_rotated(world, &prototype, at, rotation);
    }
    if component.delete_spawner_after_spawn {
        world.queue_delete(spawner);
    }
}

/// Тип стопки прототипа и наибольший размер.
fn stack_of(world: &World, prototype: &str) -> Option<(String, i32)> {
    let prototypes = world.get_resource::<Prototypes>()?;
    let stack = prototypes
        .entity(prototype)?
        .component("Stack")?
        .node
        .get("stackType")?
        .as_str()?
        .to_owned();
    let max = prototypes
        .resolved_node("stack", &stack)
        .and_then(|n| n.get("maxCount"))
        .and_then(DataNode::as_str)
        .and_then(|v| v.parse::<i32>().ok())
        .unwrap_or(i32::MAX)
        .max(1);
    Some((stack, max))
}

fn table_spawn(world: &mut World, spawner: Entity) {
    let Some(component) = world.get::<EntityTableSpawner>(spawner).cloned() else {
        return;
    };
    if !world.is_alive(spawner) {
        return;
    }
    let Some((at, rotation)) = placement(world, spawner) else {
        return;
    };
    let spawns = world.resource_scope(|world, prototypes: bevy_ecs::world::Mut<Prototypes>| {
        crate::container_fill::table_spawns(&component.table, &prototypes, &mut random(world))
    });
    if !component.auto_stack {
        for prototype in spawns {
            let at = random_offset(world, at, component.offset);
            spawn_rotated(world, &prototype, at, rotation);
        }
    } else {
        // Стопки одного вида — вместе (`SpawnStackedWhenPossible`): по последнему прототипу
        // вида, как в SS14.
        let mut stacks: BTreeMap<String, (String, i32, i32)> = BTreeMap::new();
        let mut order: Vec<String> = Vec::new();
        for prototype in spawns {
            match stack_of(world, &prototype) {
                Some((kind, max)) => {
                    let entry = stacks.entry(kind.clone()).or_insert_with(|| {
                        order.push(kind.clone());
                        (prototype.clone(), 0, max)
                    });
                    entry.0 = prototype;
                    entry.1 += 1;
                }
                None => {
                    let at = random_offset(world, at, component.offset);
                    spawn_rotated(world, &prototype, at, rotation);
                }
            }
        }
        for kind in order {
            let (prototype, count, max) = stacks[&kind].clone();
            let at = random_offset(world, at, component.offset);
            // `SpawnMultipleAtPosition`: по наибольшей стопке.
            let mut left = count;
            while left > 0 {
                let amount = left.min(max);
                left -= amount;
                if let Some(stack) = spawn_rotated(world, &prototype, at, 0.0) {
                    crate::stack::StackWorldExt::set_stack_count(world, stack, amount);
                }
            }
        }
    }
    if component.delete_spawner_after_spawn && world.is_alive(spawner) {
        world.queue_delete(spawner);
    }
}

/// Спавнеры по таймеру (`SpawnerSystem.Update`).
fn update_timed(world: &mut World) {
    let time = now(world);
    let due: Vec<(Entity, TimedSpawner)> = world
        .query::<(Entity, &TimedSpawner)>()
        .iter(world)
        .filter(|(_, t)| t.next_fire <= time)
        .map(|(e, t)| (e, t.clone()))
        .collect();
    for (spawner, component) in due {
        on_timer_fired(world, spawner, &component);
        if let Some(mut stored) = world.get_mut::<TimedSpawner>(spawner) {
            stored.next_fire += stored.interval_seconds;
        }
    }
}

fn on_timer_fired(world: &mut World, spawner: Entity, component: &TimedSpawner) {
    if !random(world).prob(component.chance) {
        return;
    }
    // Как `Next(min, max)` в C#: максимум не выпадает.
    let number = random(world).range(
        component.minimum_entities_spawned,
        component.maximum_entities_spawned,
    );
    let Some(coordinates) = world.coordinates(spawner) else {
        return;
    };
    for _ in 0..number {
        let Some(prototype) = pick(world, &component.prototypes) else {
            return;
        };
        if component.allow_container_placement {
            spawn_next_to_or_drop(world, &prototype, spawner);
        } else {
            let _ = world.spawn_attached(&prototype, coordinates);
        }
    }
}

/// Рядом или в том же контейнере (`SpawnNextToOrDrop`).
fn spawn_next_to_or_drop(world: &mut World, prototype: &str, near: Entity) {
    use astrocore_map::ContainerWorldExt;
    let holder = world
        .containing_container(near)
        .map(|c| (c.owner, c.id.to_string()));
    let Some(spawned) = crate::entity_effects::spawn_next_to(world, prototype, near) else {
        return;
    };
    if let Some((owner, id)) = holder {
        let _ = world.insert_into_container(spawned, owner, &id);
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<ConditionalSpawner>();
    world.register_data_component::<RandomSpawner>();
    world.register_data_component::<EntityTableSpawner>();
    world.register_data_component::<TimedSpawner>();
    world.register_data_component::<SpawnOnDespawn>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<ConditionalSpawner, MapInit>(|world, spawner, _| {
        conditional_try_spawn(world, spawner);
    });
    world.subscribe::<RandomSpawner, MapInit>(|world, spawner, _| random_spawn(world, spawner));
    world.subscribe::<EntityTableSpawner, MapInit>(|world, spawner, _| {
        table_spawn(world, spawner);
    });
    world.subscribe::<TimedSpawner, MapInit>(|world, spawner, _| {
        let time = now(world);
        if let Some(mut timed) = world.get_mut::<TimedSpawner>(spawner) {
            timed.next_fire = time + timed.interval_seconds;
        }
    });
    world.subscribe::<SpawnOnDespawn, TimedDespawnEvent>(|world, entity, _| {
        let Some(prototype) = world
            .get::<SpawnOnDespawn>(entity)
            .map(|s| s.prototype.clone())
        else {
            return;
        };
        if let Some(at) = world.coordinates(entity) {
            let _ = world.spawn_attached(&prototype, at);
        }
    });
    // Правило запущено (`OnRuleStarted`): условные спавнеры с ним — ставят.
    world.subscribe_broadcast::<GameRuleEvent>(|world, event| {
        let GameRuleEvent::Started(rule) = *event else {
            return;
        };
        let Some(id) = world
            .get::<MetaData>(rule)
            .and_then(|m| m.prototype.as_deref().map(str::to_owned))
        else {
            return;
        };
        let spawners: Vec<(Entity, ConditionalSpawner)> = world
            .query::<(Entity, &ConditionalSpawner)>()
            .iter(world)
            .map(|(e, c)| (e, c.clone()))
            .collect();
        for (spawner, component) in spawners {
            if component.game_rules.contains(&id) {
                conditional_spawn(world, spawner, &component);
            }
        }
    });
    world.add_game_systems(Update, update_timed);
}

#[cfg(test)]
mod tests;
