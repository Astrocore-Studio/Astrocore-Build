//! Особенности должности после выдачи снаряжения (`special` должности): добавить компоненты
//! (по умолчанию заменяя такие же), убрать компоненты, наложить статус-эффекты без срока.
//! Образец — `JobSpecial`, `AddComponentSpecial`, `RemoveComponentSpecial`,
//! `ApplyStatusEffectSpecial`, `StationSpawningSystem.DoJobSpecials` SS14 @ 2f4a2aad.
//!
//! `CommandStaffComponent` здесь же — метка командного состава для будущей революции.
//!
//! Нет пока: имплантов (`AddImplantSpecial`) — вместе с имплантами; подарков по праздникам
//! (`GiveItemOnHolidaySpecial`) — вместе с праздниками.

use astrocore_data::DataNode;
use astrocore_ecs::{ComponentInfo, ComponentRegistry, LifecycleWorldExt};
use astrocore_prototypes::Prototypes;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

/// Командный состав (`CommandStaffComponent`): метка для революции и целей «не из
/// командования».
#[derive(
    bevy_ecs::component::Component,
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    serde::Serialize,
    serde::Deserialize,
)]
pub struct CommandStaff {}

/// Особенность должности (`JobSpecial`).
#[derive(Debug, Clone, PartialEq)]
pub enum JobSpecial {
    /// Добавить компоненты (`AddComponentSpecial`).
    AddComponents {
        components: Vec<DataNode>,
        remove_existing: bool,
    },
    /// Убрать компоненты (`RemoveComponentSpecial`).
    RemoveComponents { components: Vec<String> },
    /// Наложить статус-эффекты без срока (`ApplyStatusEffectSpecial`).
    ApplyStatusEffects { effects: Vec<String> },
    /// Вживить импланты (`AddImplantSpecial`).
    AddImplants { implants: Vec<String> },
    /// Особенность, которой ещё нет.
    Other(String),
}

fn component_name(node: &DataNode) -> Option<String> {
    node.get("type")?.as_str().map(str::to_owned)
}

impl JobSpecial {
    /// Из записи `special` с тегом `!type:`.
    pub fn from_node(node: &DataNode) -> Option<Self> {
        let list = |key: &str| -> Vec<DataNode> {
            node.get(key)
                .and_then(DataNode::as_seq)
                .map(<[DataNode]>::to_vec)
                .unwrap_or_default()
        };
        Some(match node.type_tag()? {
            "AddComponentSpecial" => Self::AddComponents {
                components: list("components"),
                remove_existing: node
                    .get("removeExisting")
                    .and_then(DataNode::as_str)
                    .is_none_or(|v| v != "false"),
            },
            "RemoveComponentSpecial" => Self::RemoveComponents {
                components: list("components")
                    .iter()
                    .filter_map(component_name)
                    .collect(),
            },
            "ApplyStatusEffectSpecial" => Self::ApplyStatusEffects {
                effects: list("statusEffects")
                    .iter()
                    .filter_map(|e| e.as_str().map(str::to_owned))
                    .collect(),
            },
            "AddImplantSpecial" => Self::AddImplants {
                implants: list("implants")
                    .iter()
                    .filter_map(|e| e.as_str().map(str::to_owned))
                    .collect(),
            },
            other => Self::Other(other.to_owned()),
        })
    }
}

/// Особенности должности по прототипу.
pub fn job_specials(world: &World, job: &str) -> Vec<JobSpecial> {
    world
        .get_resource::<Prototypes>()
        .and_then(|p| p.resolved_node("job", job))
        .and_then(|node| node.get("special"))
        .and_then(DataNode::as_seq)
        .map(|list| list.iter().filter_map(JobSpecial::from_node).collect())
        .unwrap_or_default()
}

fn info(world: &World, name: &str) -> Option<ComponentInfo> {
    world.resource::<ComponentRegistry>().get(name).cloned()
}

/// Добавить компонент из данных с событиями жизненного цикла (`AddComponents`).
pub fn add_component_from_node(
    world: &mut World,
    entity: Entity,
    node: &DataNode,
    remove_existing: bool,
) {
    let Some(name) = component_name(node) else {
        return;
    };
    let Some(info) = info(world, &name) else {
        eprintln!("особенность должности: неизвестный компонент {name}");
        return;
    };
    if world.entity(entity).contains_id(info.id) {
        if !remove_existing {
            return;
        }
        world.remove_comp_id(entity, info.id);
    }
    match info.parse(node) {
        Ok(parsed) => {
            parsed.component.insert_clone(world, entity);
            world.notify_comp_added(entity, info.id);
        }
        Err(error) => eprintln!("особенность должности: {name}: {error}"),
    }
}

/// Добавить компоненты прототипа сущности (`AddComponents(proto.Components)`).
pub fn add_prototype_components(
    world: &mut World,
    entity: Entity,
    prototype: &str,
    remove_existing: bool,
) {
    let Some(components) = world
        .get_resource::<astrocore_prototypes::Prototypes>()
        .and_then(|p| p.entity_or_abstract(prototype))
        .map(|p| p.components.clone())
    else {
        return;
    };
    for component in components {
        let (Some(parsed), Some(id)) = (component.parsed.clone(), component.component_id) else {
            continue;
        };
        if world.entity(entity).contains_id(id) {
            if !remove_existing {
                continue;
            }
            world.remove_comp_id(entity, id);
        }
        parsed.insert_clone(world, entity);
        world.notify_comp_added(entity, id);
    }
}

/// Применить особенность (`AfterEquip`).
pub fn after_equip(world: &mut World, special: &JobSpecial, mob: Entity) {
    match special {
        JobSpecial::AddComponents {
            components,
            remove_existing,
        } => {
            for node in components {
                add_component_from_node(world, mob, node, *remove_existing);
            }
        }
        JobSpecial::RemoveComponents { components } => {
            for name in components {
                if let Some(info) = info(world, name) {
                    world.remove_comp_id(mob, info.id);
                }
            }
        }
        JobSpecial::ApplyStatusEffects { effects } => {
            for effect in effects {
                crate::status_effect::try_set_status_effect_duration(
                    world, mob, effect, None, None,
                );
            }
        }
        JobSpecial::AddImplants { implants } => {
            crate::implants::add_implants(world, mob, implants);
        }
        JobSpecial::Other(_) => {}
    }
}

/// Все особенности должности (`DoJobSpecials`).
pub fn do_job_specials(world: &mut World, job: &str, mob: Entity) {
    for special in job_specials(world, job) {
        after_equip(world, &special, mob);
    }
}

pub fn install(world: &mut World) {
    use astrocore_ecs::RegistryWorldExt;
    world.register_data_component::<CommandStaff>();
}

#[cfg(test)]
mod tests;
