//! Копирование компонентов по настройкам клонирования: прототип `cloningSettings` перечисляет
//! компоненты, которые переносятся копией (`components`), и те, что переносят сами системы по
//! событию (`eventComponents`). Чего нет у оригинала, у копии снимается. Образец —
//! `CloningSettingsPrototype`, `CloningSystem.CloneComponents`, `CloningEvent` SS14 @ 2f4a2aad.
//!
//! Нет пока: остального клонирования (снаряжение, имплантаты, хранилища) — вместе с
//! клонированием тел; исключения временных компонентов статус-эффектов.

use std::collections::BTreeSet;

use astrocore_data::DataNode;
use astrocore_ecs::{ComponentRegistry, EventWorldExt};
use astrocore_prototypes::Prototypes;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

/// Тип прототипа настроек.
pub const KIND: &str = "cloningSettings";

/// Настройки клонирования (`CloningSettingsPrototype`): списки с учётом родителей.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CloningSettings {
    pub id: String,
    pub components: BTreeSet<String>,
    pub event_components: BTreeSet<String>,
}

/// Копию сделали (`CloningEvent`): системы переносят поля, которые нельзя скопировать
/// целиком. На оригинале.
#[derive(Debug, Clone)]
pub struct CloningEvent {
    pub settings: CloningSettings,
    pub clone: Entity,
}

fn names(node: &DataNode, key: &str, into: &mut BTreeSet<String>) {
    if let Some(list) = node.get(key).and_then(DataNode::as_seq) {
        into.extend(list.iter().filter_map(|n| n.as_str().map(str::to_owned)));
    }
}

/// Настройки по имени: списки родителей складываются (`AlwaysPushInheritance`).
pub fn settings(world: &World, id: &str) -> Option<CloningSettings> {
    let prototypes = world.get_resource::<Prototypes>()?;
    prototypes.resolved_node(KIND, id)?;
    let mut result = CloningSettings {
        id: id.to_owned(),
        ..CloningSettings::default()
    };
    let mut queue = vec![id.to_owned()];
    let mut seen = BTreeSet::new();
    while let Some(next) = queue.pop() {
        if !seen.insert(next.clone()) {
            continue;
        }
        if let Some(node) = prototypes.resolved_node(KIND, &next) {
            names(node, "components", &mut result.components);
            names(node, "eventComponents", &mut result.event_components);
        }
        queue.extend(prototypes.parents(KIND, &next).iter().cloned());
    }
    Some(result)
}

/// Перенести компонент копией через данные: снять у цели, и если у оригинала он есть —
/// записать и разобрать заново (`CopyComp`). Поля вне данных не переносятся.
pub fn copy_component(world: &mut World, name: &str, from: Entity, to: Entity) {
    let Some(info) = world
        .get_resource::<ComponentRegistry>()
        .and_then(|r| r.get(name))
        .cloned()
    else {
        eprintln!("клонирование: неизвестный компонент {name}");
        return;
    };
    if let Ok(mut target) = world.get_entity_mut(to) {
        target.remove_by_id(info.id);
    }
    let Some(Ok(node)) = info.write(world, from) else {
        return;
    };
    if let Ok(parsed) = info.parse(&node) {
        parsed.component.insert_clone(world, to);
    }
}

/// Есть ли у сущности компонент по имени.
pub fn has_component(world: &World, entity: Entity, name: &str) -> bool {
    let Some(info) = world
        .get_resource::<ComponentRegistry>()
        .and_then(|r| r.get(name))
    else {
        return false;
    };
    world
        .get_entity(entity)
        .is_ok_and(|e| e.contains_id(info.id))
}

/// Снять компонент по имени.
pub fn remove_component(world: &mut World, entity: Entity, name: &str) {
    let Some(id) = world
        .get_resource::<ComponentRegistry>()
        .and_then(|r| r.get(name))
        .map(|i| i.id)
    else {
        return;
    };
    if let Ok(mut target) = world.get_entity_mut(entity) {
        target.remove_by_id(id);
    }
}

/// Перенести компоненты по настройкам (`CloneComponents`).
pub fn clone_components(
    world: &mut World,
    original: Entity,
    clone: Entity,
    settings: &CloningSettings,
) {
    for name in &settings.components {
        copy_component(world, name, original, clone);
    }
    for name in &settings.event_components {
        if !has_component(world, original, name) {
            remove_component(world, clone, name);
        }
    }
    let mut event = CloningEvent {
        settings: settings.clone(),
        clone,
    };
    world.raise(original, &mut event);
}

/// То же по имени настроек; `false` — настроек нет.
pub fn clone_components_by_id(
    world: &mut World,
    original: Entity,
    clone: Entity,
    id: &str,
) -> bool {
    let Some(settings) = settings(world, id) else {
        return false;
    };
    clone_components(world, original, clone, &settings);
    true
}

#[cfg(test)]
mod tests {
    use astrocore_ecs::RegistryWorldExt;
    use bevy_ecs::component::Component;
    use serde::{Deserialize, Serialize};

    use super::*;

    #[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct Leaf {
        size: i32,
    }

    #[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
    struct Bark;

    #[test]
    fn components_are_copied_and_missing_ones_removed() {
        let mut world = crate::testing::world_with(
            "
- type: cloningSettings
  id: Base
  components: [ Leaf ]
- type: cloningSettings
  id: Child
  parent: Base
  components: [ Bark ]
  eventComponents: [ Bark ]
",
        );
        world.register_data_component::<Leaf>();
        world.register_data_component::<Bark>();
        let set = settings(&world, "Child").unwrap();
        assert_eq!(
            set.components,
            ["Bark".to_owned(), "Leaf".to_owned()].into()
        );
        let original = world.spawn(Leaf { size: 7 }).id();
        let clone = world.spawn((Leaf { size: 1 }, Bark)).id();
        assert!(clone_components_by_id(&mut world, original, clone, "Child"));
        assert_eq!(world.get::<Leaf>(clone), Some(&Leaf { size: 7 }));
        assert!(world.get::<Bark>(clone).is_none());
    }
}
