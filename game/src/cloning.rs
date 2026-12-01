//! Клонирование тела гуманоида: по настройкам (`cloningSettings`) создаётся тело того же вида,
//! ему переносятся внешность органов (данные слоёв и метки), компоненты из настроек,
//! снаряжение по флагам слотов (копии вещей по прототипу с их содержимым), содержимое
//! собственного хранилища, имя и описание. Важные данные вещей переносятся событием
//! (`CloningItemEvent`): размер стопки, этикетка, текст и печати бумаги, следы. Образец —
//! `CloningSystem` (сервер), `CloningSystem.Subscriptions`, `SharedCloningSystem`,
//! `CloningAttemptEvent`, `CloningItemEvent`, `SharedVisualBodySystem.CopyAppearanceFrom`
//! SS14 @ 2f4a2aad.
//!
//! Как в SS14: без принудительного клонирования оригинал может отказаться
//! (`CloningAttemptEvent`); вещь, которую клон не смог надеть, удаляется; хранилища копий
//! сначала очищаются и заполняются копиями на тех же местах. Нет пока: имплантатов
//! (`CopyImplants`), постоянных статус-эффектов (`CopyStatusEffects`), переноса компонентов
//! по событию — инвентарь, кровь, урон и др. (`eventComponents`, нужны для генокрада),
//! валюты аплинка, переименования документов клона (`EntityRenamedEvent`). Копия
//! одежды-хамелеона принимает тот же облик.

use astrocore_data::DataNode;
use astrocore_ecs::{EventWorldExt, LifecycleWorldExt, MetaData};
use astrocore_loc::EntityNameWorldExt;
use astrocore_map::{
    ContainerWorldExt, EntityCoordinates, MapCoordinates, SpawnWorldExt, TransformWorldExt,
};
use astrocore_prototypes::{PrototypeWorldExt, Prototypes};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use crate::Side;
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::body::{BodyWorldExt, HumanoidProfile, VisualOrgan};
use crate::cloning_settings;
use crate::inventory::{EquipOptions, EquipResult, Inventory, InventoryWorldExt, SlotFlags};
use crate::markings::VisualOrganMarkings;
use crate::stack::{Stack, StackWorldExt};
use crate::storage::{STORAGE_CONTAINER, Storage};
use crate::whitelist::EntityWhitelist;

/// Можно ли клонировать (`CloningAttemptEvent`). На оригинале.
#[derive(Debug, Clone)]
pub struct CloningAttempt {
    pub settings: String,
    pub cancelled: bool,
}

/// Вещь скопирована (`CloningItemEvent`): системы переносят данные. На оригинале.
#[derive(Debug, Clone, Copy)]
pub struct CloningItem {
    pub clone: Entity,
}

/// Поля настроек, кроме списков компонентов (`CloningSettingsPrototype`).
#[derive(Debug, Clone, PartialEq)]
pub struct CloningOptions {
    pub force_cloning: bool,
    /// Флаги слотов для снаряжения; `None` — не копировать.
    pub copy_equipment: Option<SlotFlags>,
    pub copy_internal_storage: bool,
    pub copy_implants: bool,
    pub copy_status_effects: bool,
    pub raise_entity_renamed_event: bool,
    pub equipment_whitelist: Option<EntityWhitelist>,
    pub equipment_blacklist: Option<EntityWhitelist>,
}

fn flag(node: &DataNode, key: &str, default: bool) -> bool {
    node.get(key)
        .and_then(DataNode::as_str)
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

fn whitelist(node: &DataNode, key: &str) -> Option<EntityWhitelist> {
    node.get(key)
        .and_then(|n| astrocore_data::from_node(n).ok())
}

/// Поля настроек с учётом родителей.
pub fn options(world: &World, id: &str) -> Option<CloningOptions> {
    let node = world
        .get_resource::<Prototypes>()?
        .resolved_node(cloning_settings::KIND, id)?;
    let copy_equipment = match node.get("copyEquipment") {
        None => Some(SlotFlags(u32::MAX)),
        Some(value) if value.as_str().is_some_and(|v| v == "null" || v.is_empty()) => None,
        Some(value) if value.is_null() => None,
        Some(value) => astrocore_data::from_node(value).ok(),
    };
    Some(CloningOptions {
        force_cloning: flag(node, "forceCloning", true),
        copy_equipment,
        copy_internal_storage: flag(node, "copyInternalStorage", true),
        copy_implants: flag(node, "copyImplants", true),
        copy_status_effects: flag(node, "copyStatusEffects", true),
        raise_entity_renamed_event: flag(node, "raiseEntityRenamedEvent", true),
        equipment_whitelist: whitelist(node, "equipmentWhitelist"),
        equipment_blacklist: whitelist(node, "equipmentBlacklist"),
    })
}

/// Проходит ли сущность оба списка (`CheckBoth`): не в чёрном и в белом (если есть).
fn check_both(
    world: &World,
    entity: Entity,
    blacklist: Option<&EntityWhitelist>,
    whitelist: Option<&EntityWhitelist>,
) -> bool {
    if blacklist.is_some_and(|b| b.is_valid(world, entity)) {
        return false;
    }
    whitelist.is_none_or(|w| w.is_valid(world, entity))
}

/// Перенести внешность органов (`CopyAppearanceFrom`): слои и метки органов с теми же
/// слоями.
pub fn copy_appearance_from(world: &mut World, source: Entity, target: Entity) {
    let target_organs = world.organs(target);
    for source_organ in world.organs(source) {
        let visual = world.get::<VisualOrgan>(source_organ).cloned();
        let markings = world.get::<VisualOrganMarkings>(source_organ).cloned();
        for organ in &target_organs {
            if let Some(other) = &visual
                && let Some(mut own) = world.get_mut::<VisualOrgan>(*organ)
                && own.layer == other.layer
            {
                own.data = other.data.clone();
                own.displacement = other.displacement.clone();
            }
            if let Some(other) = &markings
                && let Some(mut own) = world.get_mut::<VisualOrganMarkings>(*organ)
                && own.marking_data.layers == other.marking_data.layers
            {
                own.markings = other.markings.clone();
                own.hideable_layers = other.hideable_layers.clone();
            }
        }
    }
}

/// Тело вида (`SpeciesPrototype.Prototype`).
fn species_prototype(world: &World, species: &str) -> Option<String> {
    world
        .get_resource::<Prototypes>()?
        .resolved_node("species", species)?
        .get("prototype")?
        .as_str()
        .map(str::to_owned)
}

/// Клонировать гуманоида (`TryCloning`): новое тело в точке или в пустоте.
pub fn try_cloning(
    world: &mut World,
    original: Entity,
    at: Option<MapCoordinates>,
    settings_id: &str,
) -> Option<Entity> {
    let settings = cloning_settings::settings(world, settings_id)?;
    let options = options(world, settings_id)?;
    let species = world.get::<HumanoidProfile>(original)?.species.clone();
    let prototype = species_prototype(world, &species)?;
    if !options.force_cloning {
        let mut attempt = CloningAttempt {
            settings: settings_id.to_owned(),
            cancelled: false,
        };
        world.raise(original, &mut attempt);
        if attempt.cancelled {
            return None;
        }
    }
    let clone = match at {
        Some(at) => world.spawn_on_map(&prototype, at).ok()?,
        None => world.spawn_prototype(&prototype).ok()?,
    };
    copy_appearance_from(world, original, clone);
    cloning_settings::clone_components(world, original, clone, &settings);
    if let Some(flags) = options.copy_equipment {
        copy_equipment(
            world,
            original,
            clone,
            flags,
            options.equipment_whitelist.as_ref(),
            options.equipment_blacklist.as_ref(),
        );
    }
    if options.copy_internal_storage {
        copy_storage(
            world,
            original,
            clone,
            options.equipment_whitelist.as_ref(),
            options.equipment_blacklist.as_ref(),
        );
    }
    let name = crate::name_modifier::base_name(world, original);
    let description = world.entity_description(original);
    if let Some(mut meta) = world.get_mut::<MetaData>(clone) {
        meta.name = Some(name);
        meta.description = description;
    }
    let text = format!(
        "The body of {} was cloned as {}",
        world.entity_name(original),
        world.entity_name(clone)
    );
    add_admin_log(world, LogType::Chat, LogImpact::Medium, &text, &[], &[]);
    Some(clone)
}

/// Снаряжение по флагам слотов (`CopyEquipment`): копию, которую нельзя надеть, удалить.
pub fn copy_equipment(
    world: &mut World,
    original: Entity,
    clone: Entity,
    flags: SlotFlags,
    whitelist: Option<&EntityWhitelist>,
    blacklist: Option<&EntityWhitelist>,
) {
    let Some(slots) = world.get::<Inventory>(original).map(|i| i.slots.clone()) else {
        return;
    };
    if world.get::<Inventory>(clone).is_none() {
        return;
    }
    let Some(at) = world.coordinates(clone) else {
        return;
    };
    for slot in slots {
        if !slot.slot_flags.intersects(flags) {
            continue;
        }
        let Some(item) = world.slot_entity(original, &slot.name) else {
            continue;
        };
        let Some(copy) = copy_item(world, item, at, whitelist, blacklist) else {
            continue;
        };
        let options = EquipOptions {
            silent: true,
            force: false,
            delay: false,
        };
        if world.try_equip(clone, clone, copy, &slot.name, options) != EquipResult::Done {
            world.delete_entity(copy);
        }
    }
}

/// Копия вещи по прототипу с содержимым хранилища на тех же местах (`CopyItem`).
pub fn copy_item(
    world: &mut World,
    original: Entity,
    at: EntityCoordinates,
    whitelist: Option<&EntityWhitelist>,
    blacklist: Option<&EntityWhitelist>,
) -> Option<Entity> {
    if !check_both(world, original, blacklist, whitelist) {
        return None;
    }
    let prototype = world.get::<MetaData>(original)?.prototype.clone()?;
    let spawned = world.spawn_attached(&prototype, at).ok()?;
    world.raise(original, &mut CloningItem { clone: spawned });
    if world.get::<Storage>(original).is_some() && world.get::<Storage>(spawned).is_some() {
        clean_storage(world, spawned);
        let stored: Vec<_> = world
            .get::<Storage>(original)
            .map(|s| s.stored_items.iter().map(|(e, l)| (*e, *l)).collect())
            .unwrap_or_default();
        for (item, location) in stored {
            if let Some(copy) = copy_item(world, item, at, whitelist, blacklist) {
                crate::storage::insert_at(world, spawned, copy, location, None, false);
            }
        }
    }
    Some(spawned)
}

/// Удалить содержимое хранилища (`CleanContainer`).
fn clean_storage(world: &mut World, storage: Entity) {
    let contents: Vec<Entity> = world
        .container(storage, STORAGE_CONTAINER)
        .map(|c| c.entities().to_vec())
        .unwrap_or_default();
    for item in contents {
        world.delete_entity(item);
    }
    if let Some(mut s) = world.get_mut::<Storage>(storage) {
        s.stored_items.clear();
    }
}

/// Содержимое хранилища в другое хранилище (`CopyStorage`).
pub fn copy_storage(
    world: &mut World,
    original: Entity,
    target: Entity,
    whitelist: Option<&EntityWhitelist>,
    blacklist: Option<&EntityWhitelist>,
) {
    if world.get::<Storage>(original).is_none() || world.get::<Storage>(target).is_none() {
        return;
    }
    let Some(at) = world.coordinates(target) else {
        return;
    };
    clean_storage(world, target);
    let stored: Vec<_> = world
        .get::<Storage>(original)
        .map(|s| s.stored_items.iter().map(|(e, l)| (*e, *l)).collect())
        .unwrap_or_default();
    for (item, location) in stored {
        if let Some(copy) = copy_item(world, item, at, whitelist, blacklist) {
            crate::storage::insert_at(world, target, copy, location, None, false);
        }
    }
}

pub fn install(world: &mut World, side: Side) {
    if !side.is_server() {
        return;
    }
    // Данные вещей (`CloningSystem.Subscriptions`).
    world.subscribe::<Stack, CloningItem>(|world, original, event| {
        let clone = event.clone;
        if world.get::<Stack>(clone).is_some() {
            let count = world.stack_count(original);
            world.set_stack_count(clone, count);
        }
    });
    world.subscribe::<crate::chameleon_clothing::ChameleonClothing, CloningItem>(
        |world, original, event| {
            let mimic = world
                .get::<crate::chameleon_clothing::ChameleonClothing>(original)
                .and_then(|c| c.default.clone());
            crate::chameleon_clothing::set_selected_prototype(
                world,
                event.clone,
                mimic.as_deref(),
                false,
                true,
            );
        },
    );
    world.subscribe::<crate::labels::Label, CloningItem>(|world, original, event| {
        let clone = event.clone;
        let text = world
            .get::<crate::labels::Label>(original)
            .and_then(|l| l.current_label.clone());
        crate::labels::label(world, clone, text.as_deref());
    });
    world.subscribe::<crate::paper::Paper, CloningItem>(|world, original, event| {
        let clone = event.clone;
        if world.get::<crate::paper::Paper>(clone).is_none() {
            return;
        }
        let content = world
            .get::<crate::paper::Paper>(original)
            .map(|p| p.content.clone())
            .unwrap_or_default();
        crate::paper::set_content(world, clone, &content);
        crate::paper::copy_stamps(world, original, clone);
    });
    world.subscribe::<crate::forensics::Forensics, CloningItem>(|world, original, event| {
        let clone = event.clone;
        crate::forensics::copy_forensics_from(world, original, clone);
    });
}

#[cfg(test)]
mod tests;
