//! Номера в именах: группа (`nameIdentifierGroup`) раздаёт за раунд неповторяющиеся номера из
//! своего диапазона (или по набору слов) в случайном порядке; сущность с `NameIdentifier`
//! получает номер при появлении на карте («мартышка (MK-912)»), при удалении номер
//! возвращается в случайное место очереди; после рестарта раунда очереди заполняются заново.
//! Образец — `NameIdentifierSystem`, `SharedNameIdentifierSystem`, `NameIdentifierComponent`,
//! `NameIdentifierGroupPrototype` SS14 @ 2f4a2aad.

use std::collections::BTreeMap;

use astrocore_data::DataNode;
use astrocore_ecs::{ComponentShutdown, EventWorldExt, MapInit, RegistryWorldExt};
use astrocore_loc::LocArg;
use astrocore_prototypes::Prototypes;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::examine::loc;
use crate::name_modifier::{RefreshNameModifiers, refresh_name_modifiers};

fn unset() -> i32 {
    -1
}

/// Номер в имени (`NameIdentifierComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NameIdentifier {
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default = "unset")]
    pub identifier: i32,
    #[serde(default)]
    pub full_identifier: String,
}

/// Группа номеров (`NameIdentifierGroupPrototype`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NameIdentifierGroup {
    pub id: String,
    pub full_name: bool,
    pub prefix: bool,
    pub format: Option<String>,
    pub max_value: i32,
    pub min_value: i32,
    pub identifier_dataset: Option<String>,
}

/// Свободные номера групп (`CurrentIds`): берутся с конца. Ресурс сервера.
#[derive(Resource, Debug, Clone, Default)]
pub struct NameIdentifiers {
    pub current_ids: BTreeMap<String, Vec<i32>>,
}

fn flag(node: &DataNode, key: &str) -> bool {
    node.get(key)
        .and_then(DataNode::as_str)
        .is_some_and(|v| v.eq_ignore_ascii_case("true"))
}

fn text(node: &DataNode, key: &str) -> Option<String> {
    node.get(key).and_then(DataNode::as_str).map(str::to_owned)
}

fn int(node: &DataNode, key: &str, default: i32) -> i32 {
    node.get(key)
        .and_then(DataNode::as_str)
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

/// Группа по прототипу `nameIdentifierGroup`.
pub fn group(world: &World, id: &str) -> Option<NameIdentifierGroup> {
    let node = world
        .get_resource::<Prototypes>()?
        .resolved_node("nameIdentifierGroup", id)?;
    Some(NameIdentifierGroup {
        id: id.to_owned(),
        full_name: flag(node, "fullName"),
        prefix: flag(node, "prefix"),
        format: text(node, "format"),
        max_value: int(node, "maxValue", 1000),
        min_value: int(node, "minValue", 0),
        identifier_dataset: text(node, "identifierDataset"),
    })
}

/// Набор слов: приставка ключей и их число.
fn dataset(world: &World, id: &str) -> Option<(String, i32)> {
    let values = world
        .get_resource::<Prototypes>()?
        .resolved_node("localizedDataset", id)?
        .get("values")?;
    Some((text(values, "prefix")?, int(values, "count", 0)))
}

/// Очередь группы (`GetOrCreateIdList` + `FillGroup`): диапазон или 1..=число слов,
/// перемешанный.
fn ids_mut<'w>(
    world: &'w mut World,
    proto: &NameIdentifierGroup,
) -> bevy_ecs::world::Mut<'w, NameIdentifiers> {
    let filled = world
        .get_resource::<NameIdentifiers>()
        .is_some_and(|n| n.current_ids.contains_key(&proto.id));
    if !filled {
        let (min, max) = match proto
            .identifier_dataset
            .as_deref()
            .and_then(|d| dataset(world, d))
        {
            Some((_, count)) => (1, count),
            None => (proto.min_value, proto.max_value),
        };
        let mut values: Vec<i32> = (min..=max).collect();
        crate::random::random(world).shuffle(&mut values);
        world
            .get_resource_or_insert_with(NameIdentifiers::default)
            .current_ids
            .insert(proto.id.clone(), values);
    }
    world.resource_mut::<NameIdentifiers>()
}

/// Номер строкой (`FormatAndLocalize`): слово набора и формат группы.
fn format_and_localize(world: &World, value: i32, proto: &NameIdentifierGroup) -> String {
    let mut formatted = value.to_string();
    if let Some((prefix, _)) = proto
        .identifier_dataset
        .as_deref()
        .and_then(|d| dataset(world, d))
    {
        formatted = loc(world, &format!("{prefix}{formatted}"), &[]);
    }
    match &proto.format {
        Some(format) => loc(world, format, &[("number", LocArg::from(formatted))]),
        None => formatted,
    }
}

/// Новый номер группы (`GenerateUniqueNameModifier`): строка и число; номера кончились — пустая
/// строка и `-1`.
pub fn generate_unique_name_modifier(world: &mut World, group_id: &str) -> (String, i32) {
    let Some(proto) = group(world, group_id) else {
        return (String::new(), -1);
    };
    let Some(value) = ids_mut(world, &proto)
        .current_ids
        .get_mut(&proto.id)
        .and_then(Vec::pop)
    else {
        return (String::new(), -1);
    };
    (format_and_localize(world, value, &proto), value)
}

fn on_map_init(world: &mut World, entity: Entity) {
    let Some(component) = world.get::<NameIdentifier>(entity).cloned() else {
        return;
    };
    let Some(proto) = component.group.as_deref().and_then(|g| group(world, g)) else {
        return;
    };
    // Свой номер остаётся, если он ещё свободен.
    let kept = component.identifier != -1 && {
        let mut ids = ids_mut(world, &proto);
        let list = ids.current_ids.entry(proto.id.clone()).or_default();
        match list.iter().position(|v| *v == component.identifier) {
            Some(index) => {
                list.remove(index);
                true
            }
            None => false,
        }
    };
    let (full, identifier) = if kept {
        (
            format_and_localize(world, component.identifier, &proto),
            component.identifier,
        )
    } else {
        generate_unique_name_modifier(world, &proto.id)
    };
    if let Some(mut stored) = world.get_mut::<NameIdentifier>(entity) {
        stored.full_identifier = full;
        stored.identifier = identifier;
    }
    refresh_name_modifiers(world, entity);
}

fn on_shutdown(world: &mut World, entity: Entity) {
    let Some(component) = world.get::<NameIdentifier>(entity).cloned() else {
        return;
    };
    let Some(group_id) = component.group else {
        return;
    };
    if component.identifier == -1 {
        return;
    }
    let exists = world
        .get_resource::<NameIdentifiers>()
        .is_some_and(|n| n.current_ids.contains_key(&group_id));
    if !exists {
        return;
    }
    let count = world.resource::<NameIdentifiers>().current_ids[&group_id].len();
    // Не в конец и не перемешивая: в случайное место, а стоявший там — в конец.
    let index = (count > 0).then(|| crate::random::random(world).range(0, count as i32) as usize);
    let mut ids = world.resource_mut::<NameIdentifiers>();
    let list = ids.current_ids.get_mut(&group_id).expect("проверено");
    match index {
        Some(index) => {
            let random = list[index];
            list[index] = component.identifier;
            list.push(random);
        }
        None => list.push(component.identifier),
    }
}

/// Приписка номера (`OnRefreshNameModifiers`).
fn on_refresh(world: &mut World, entity: Entity, event: &mut RefreshNameModifiers) {
    let Some(component) = world.get::<NameIdentifier>(entity) else {
        return;
    };
    if component.full_identifier.trim().is_empty() {
        return;
    }
    let Some(proto) = component.group.as_deref().and_then(|g| group(world, g)) else {
        return;
    };
    let format = if proto.full_name {
        "name-identifier-format-full"
    } else if proto.prefix {
        "name-identifier-format-prepend"
    } else {
        "name-identifier-format-append"
    };
    event.add_modifier(
        format,
        -10,
        vec![(
            "identifier".to_owned(),
            LocArg::from(component.full_identifier.clone()),
        )],
    );
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<NameIdentifier>();
    world.subscribe::<NameIdentifier, RefreshNameModifiers>(on_refresh);
    if !side.is_server() {
        return;
    }
    world.subscribe::<NameIdentifier, MapInit>(|world, entity, _| on_map_init(world, entity));
    world.subscribe::<NameIdentifier, ComponentShutdown>(|world, entity, _| {
        on_shutdown(world, entity);
    });
    world.subscribe_broadcast::<crate::game_ticker::RoundRestartCleanup>(|world, _| {
        world.insert_resource(NameIdentifiers::default());
    });
}

#[cfg(test)]
mod tests;
