//! Приписки к имени: системы добавляют к базовому имени сущности строки локализации с
//! приоритетом («стакан пива», «… (этикетка)»), итог пишется в имя; без приписок имя
//! возвращается к базовому. Образец — `NameModifierSystem`, `NameModifierComponent`,
//! `RefreshNameModifiersEvent` SS14 @ 2f4a2aad.
//!
//! Нет пока: смены базового имени при переименовании (`EntityRenamedEvent`), пересылки
//! события надетым вещам (`IInventoryRelayEvent`).

use astrocore_ecs::{EventWorldExt, MetaData, RegistryWorldExt};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::examine::loc;

/// Базовое имя, пока есть приписки (`NameModifierComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NameModifier {
    #[serde(default)]
    pub base_name: String,
}

/// Приписка: строка локализации, приоритет, доп. аргументы.
type Modifier = (String, i32, Vec<(String, LocArg)>);

/// Собрать приписки (`RefreshNameModifiersEvent`). На сущности.
#[derive(Debug, Clone)]
pub struct RefreshNameModifiers {
    pub base_name: String,
    modifiers: Vec<Modifier>,
}

impl RefreshNameModifiers {
    /// Приписка: строка локализации, приоритет, доп. аргументы (`AddModifier`).
    pub fn add_modifier(&mut self, loc_id: &str, priority: i32, args: Vec<(String, LocArg)>) {
        self.modifiers.push((loc_id.to_owned(), priority, args));
    }

    pub fn modifier_count(&self) -> usize {
        self.modifiers.len()
    }

    /// Имя с приписками (`GetModifiedName`): по возрастанию приоритета, каждая получает
    /// текущее имя как `baseName`.
    pub fn modified_name(&self, world: &World) -> String {
        let mut name = self.base_name.clone();
        let mut ordered: Vec<_> = self.modifiers.iter().collect();
        ordered.sort_by_key(|m| m.1);
        for (loc_id, _, extra) in ordered {
            let mut args: Vec<(&str, LocArg)> =
                extra.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
            args.push(("baseName", LocArg::from(name.clone())));
            name = loc(world, loc_id, &args);
        }
        name
    }
}

/// Базовое имя (`GetBaseName`).
pub fn base_name(world: &World, entity: Entity) -> String {
    match world.get::<NameModifier>(entity) {
        Some(modifier) => modifier.base_name.clone(),
        None => world.entity_name(entity),
    }
}

/// Пересобрать имя (`RefreshNameModifiers`).
pub fn refresh_name_modifiers(world: &mut World, entity: Entity) {
    let base = base_name(world, entity);
    let mut event = RefreshNameModifiers {
        base_name: base,
        modifiers: Vec::new(),
    };
    world.raise(entity, &mut event);
    if event.modifier_count() == 0 {
        // Приписок нет: базовое имя назад, компонент не нужен.
        let Some(component) = world.get::<NameModifier>(entity).cloned() else {
            return;
        };
        if let Some(mut meta) = world.get_mut::<MetaData>(entity) {
            meta.name = Some(component.base_name);
        }
        world.entity_mut(entity).remove::<NameModifier>();
        return;
    }
    let modified = event.modified_name(world);
    if world.get::<NameModifier>(entity).is_none() {
        let current = world.entity_name(entity);
        world
            .entity_mut(entity)
            .insert(NameModifier { base_name: current });
    }
    if let Some(mut meta) = world.get_mut::<MetaData>(entity) {
        meta.name = Some(modified);
    }
}

pub fn install(world: &mut World, _side: Side) {
    world.register_data_component::<NameModifier>();
}
