//! Хранилище материалов: листы, слитки и руда по составу (`PhysicalComposition`) превращаются в
//! объёмы материалов машины (стопка — умножается); белые списки предметов и материалов, предел
//! объёма; машина без питания не принимает; при приёме — звук, сообщение, вид «принимает»
//! на 0,79 с, предмет исчезает; изъятие листами (не больше стопки за раз), остаток, не
//! набравший листа, остаётся в машине. Образец — `SharedMaterialStorageSystem`,
//! `MaterialStorageSystem` (сервера), `MaterialStorageComponent`,
//! `InsertingMaterialStorageComponent`, `MaterialPrototype`, `EjectMaterialMessage`,
//! `GetStoredMaterialsEvent`, `ConsumeStoredMaterialsEvent`, `MaterialAmountChangedEvent`,
//! `MaterialEntityInsertedEvent`, `GetMaterialWhitelistEvent` SS14 @ 2f4a2aad.
//!
//! Состав читается по порядку имён: цвет «принимаемого» — от первого по алфавиту материала (в
//! SS14 — первого в записи).
//!
//! Нет пока: выпадения материалов при разборке машины (`MachineDeconstructedEvent`) — вместе с
//! машинами и платами. Белый список обновляется и при изменении базы технологий.

use std::collections::BTreeMap;

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_data::DataNode;
use astrocore_ecs::{
    EventWorldExt, GameTime, GameWorldExt, LifecycleWorldExt, MapInit, RegistryWorldExt, Update,
};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::{EntityCoordinates, TransformWorldExt};
use astrocore_net::{AppearanceWorldExt, NetEntity, NetEvent, NetEventWorldExt};
use astrocore_prototypes::Prototypes;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::examine::loc;
use crate::interaction::InteractUsing;
use crate::popups::{PopupType, PopupWorldExt};
use crate::pricing::{Material, PhysicalComposition};
use crate::stack::StackWorldExt;
use crate::whitelist::EntityWhitelist;

/// Вид «принимает» (`MaterialStorageVisuals.Inserting`).
pub const INSERTING_VISUALS: &str = "enum.MaterialStorageVisuals.Inserting";
/// Объём листа, если у стопки нет состава (`DefaultSheetVolume`).
const DEFAULT_SHEET_VOLUME: i32 = 100;

fn yes() -> bool {
    true
}
fn insertion_time() -> f64 {
    0.79
}

/// Хранилище материалов (`MaterialStorageComponent`). Времена — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MaterialStorage {
    #[serde(default)]
    pub storage: BTreeMap<String, i32>,
    #[serde(default = "yes")]
    pub insert_on_interact: bool,
    #[serde(default)]
    pub storage_limit: Option<i32>,
    #[serde(default)]
    pub whitelist: Option<EntityWhitelist>,
    #[serde(default = "yes")]
    pub drop_on_deconstruct: bool,
    #[serde(default, rename = "materialWhiteList")]
    pub material_white_list: Option<Vec<String>>,
    #[serde(default)]
    pub ignore_color: bool,
    #[serde(default)]
    pub inserting_sound: Option<SoundSpecifier>,
    #[serde(
        default = "insertion_time",
        deserialize_with = "crate::signal_timer::seconds"
    )]
    pub insertion_time: f64,
    #[serde(default = "yes")]
    pub can_eject_stored_materials: bool,
}

/// Машина принимает материал (`InsertingMaterialStorageComponent`).
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InsertingMaterialStorage {
    #[serde(default)]
    pub end_time: f64,
    #[serde(default)]
    pub material_color: Option<String>,
}

/// Материалы с учётом подключённых хранилищ (`GetStoredMaterialsEvent`). На машине.
#[derive(Debug, Clone)]
pub struct GetStoredMaterials {
    pub materials: BTreeMap<String, i32>,
    pub local_only: bool,
}

/// Сколько тратить из подключённых хранилищ (`ConsumeStoredMaterialsEvent`). На машине:
/// подписчик уменьшает остаток, который ляжет на машину.
#[derive(Debug, Clone)]
pub struct ConsumeStoredMaterials {
    pub materials: BTreeMap<String, i32>,
    pub local_only: bool,
}

/// Количество материалов изменилось (`MaterialAmountChangedEvent`). На машине.
#[derive(Debug, Clone, Copy)]
pub struct MaterialAmountChanged;

/// Принят предмет-материал (`MaterialEntityInsertedEvent`). На машине.
#[derive(Debug, Clone, Copy)]
pub struct MaterialEntityInserted {
    pub inserted: Entity,
}

/// Собрать разрешённые материалы (`GetMaterialWhitelistEvent`). На машине.
#[derive(Debug, Clone, Default)]
pub struct GetMaterialWhitelist {
    pub whitelist: Vec<String>,
}

/// Изъять листами (`EjectMaterialMessage`). От клиента.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EjectMaterial {
    pub entity: NetEntity,
    pub material: String,
    pub sheets_to_extract: i32,
}

/// Материал по прототипу (`MaterialPrototype`): стопка, имя, единица, цвет, цена.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MaterialProto {
    pub id: String,
    pub stack_entity: Option<String>,
    pub name: String,
    pub unit: String,
    pub color: Option<String>,
    pub price: f64,
}

/// Материал по прототипу `material`.
pub fn material(world: &World, id: &str) -> Option<MaterialProto> {
    let prototypes = world.get_resource::<Prototypes>()?;
    if prototypes.is_abstract("material", id) {
        return None;
    }
    let node = prototypes.resolved_node("material", id)?;
    let text = |key: &str| node.get(key).and_then(DataNode::as_str).map(str::to_owned);
    Some(MaterialProto {
        id: id.to_owned(),
        stack_entity: text("stackEntity"),
        name: text("name").unwrap_or_default(),
        unit: text("unit").unwrap_or_else(|| "materials-unit-sheet".into()),
        color: text("color"),
        price: text("price").and_then(|p| p.parse().ok()).unwrap_or(0.0),
    })
}

/// Состав прототипа сущности (`PhysicalCompositionComponent` прототипа).
fn prototype_composition(world: &World, prototype: &str) -> Option<BTreeMap<String, i32>> {
    let component = world
        .get_resource::<Prototypes>()?
        .entity(prototype)?
        .component("PhysicalComposition")?;
    let map = component
        .node
        .get("materialComposition")
        .and_then(DataNode::as_map)?;
    Some(
        map.iter()
            .filter_map(|(k, v)| Some((k.to_owned(), v.as_str()?.parse().ok()?)))
            .collect(),
    )
}

/// Объём листа материала (`GetSheetVolume`).
pub fn sheet_volume(world: &World, material: &MaterialProto) -> i32 {
    material
        .stack_entity
        .as_deref()
        .and_then(|s| prototype_composition(world, s))
        .map_or(DEFAULT_SHEET_VOLUME, |c| {
            c.get(&material.id).copied().unwrap_or(0)
        })
}

/// Все материалы (`GetStoredMaterials`): свои и подключённые, если не только свои.
pub fn stored_materials(
    world: &mut World,
    entity: Entity,
    local_only: bool,
) -> BTreeMap<String, i32> {
    let Some(storage) = world.get::<MaterialStorage>(entity) else {
        return BTreeMap::new();
    };
    let mut event = GetStoredMaterials {
        materials: storage.storage.clone(),
        local_only,
    };
    world.raise(entity, &mut event);
    event.materials
}

/// Объём материала (`GetMaterialAmount`).
pub fn material_amount(world: &mut World, entity: Entity, material: &str, local_only: bool) -> i32 {
    stored_materials(world, entity, local_only)
        .get(material)
        .copied()
        .unwrap_or(0)
}

/// Весь объём (`GetTotalMaterialAmount`).
pub fn total_material_amount(world: &mut World, entity: Entity, local_only: bool) -> i32 {
    stored_materials(world, entity, local_only).values().sum()
}

/// Влезет ли объём (`CanTakeVolume`): предел — по своим.
pub fn can_take_volume(world: &mut World, entity: Entity, volume: i32) -> bool {
    let Some(limit) = world
        .get::<MaterialStorage>(entity)
        .map(|s| s.storage_limit)
    else {
        return false;
    };
    limit.is_none_or(|limit| total_material_amount(world, entity, true) + volume <= limit)
}

/// Разрешён ли материал (`IsMaterialWhitelisted`).
pub fn is_material_whitelisted(world: &World, entity: Entity, material: &str) -> bool {
    world.get::<MaterialStorage>(entity).is_some_and(|s| {
        s.material_white_list
            .as_ref()
            .is_none_or(|list| list.iter().any(|m| m == material))
    })
}

/// Можно ли изменить на объём (`CanChangeMaterialAmount`).
pub fn can_change_material_amount(
    world: &mut World,
    entity: Entity,
    material: &str,
    volume: i32,
    local_only: bool,
) -> bool {
    if world.get::<MaterialStorage>(entity).is_none()
        || !can_take_volume(world, entity, volume)
        || !is_material_whitelisted(world, entity, material)
    {
        return false;
    }
    material_amount(world, entity, material, local_only) + volume >= 0
}

/// Изменить объёмы (`TryChangeMaterialAmount`): всё или ничего.
pub fn try_change_material_amounts(
    world: &mut World,
    entity: Entity,
    materials: &BTreeMap<String, i32>,
    local_only: bool,
) -> bool {
    if world.get::<MaterialStorage>(entity).is_none() {
        return false;
    }
    for (material, amount) in materials {
        if !can_change_material_amount(world, entity, material, *amount, false) {
            return false;
        }
    }
    let mut event = ConsumeStoredMaterials {
        materials: materials.clone(),
        local_only,
    };
    world.raise(entity, &mut event);
    if let Some(mut storage) = world.get_mut::<MaterialStorage>(entity) {
        for (material, remaining) in &event.materials {
            let existing = storage.storage.get(material).copied().unwrap_or(0);
            let upper = storage.storage_limit.map_or(i32::MAX, |l| l - existing);
            let change = (*remaining).clamp(-existing, upper);
            let total = existing + change;
            if total == 0 {
                storage.storage.remove(material);
            } else {
                storage.storage.insert(material.clone(), total);
            }
        }
    }
    world.raise(entity, &mut MaterialAmountChanged);
    true
}

/// Изменить один материал (`TryChangeMaterialAmount`).
pub fn try_change_material_amount(
    world: &mut World,
    entity: Entity,
    material: &str,
    volume: i32,
    local_only: bool,
) -> bool {
    if !can_change_material_amount(world, entity, material, volume, local_only) {
        return false;
    }
    let materials = BTreeMap::from([(material.to_owned(), volume)]);
    let mut event = ConsumeStoredMaterials {
        materials,
        local_only,
    };
    world.raise(entity, &mut event);
    let remaining = event.materials.values().next().copied().unwrap_or(0);
    if let Some(mut storage) = world.get_mut::<MaterialStorage>(entity) {
        let existing = storage.storage.get(material).copied().unwrap_or(0);
        let upper = storage.storage_limit.map_or(i32::MAX, |l| l - existing);
        let total = existing + remaining.clamp(-existing, upper);
        if total == 0 {
            storage.storage.remove(material);
        } else {
            storage.storage.insert(material.to_owned(), total);
        }
    }
    world.raise(entity, &mut MaterialAmountChanged);
    true
}

/// Задать объём (`TrySetMaterialAmount`).
pub fn try_set_material_amount(
    world: &mut World,
    entity: Entity,
    material: &str,
    volume: i32,
) -> bool {
    let current = material_amount(world, entity, material, false);
    try_change_material_amount(world, entity, material, volume - current, false)
}

/// Принять предмет-материал (`TryInsertMaterialEntity`, с проверками сервера).
pub fn try_insert_material_entity(
    world: &mut World,
    user: Entity,
    to_insert: Entity,
    receiver: Entity,
) -> bool {
    let Some(storage) = world.get::<MaterialStorage>(receiver).cloned() else {
        return false;
    };
    if world.get::<Material>(to_insert).is_none() {
        return false;
    }
    let Some(composition) = world.get::<PhysicalComposition>(to_insert).cloned() else {
        return false;
    };
    // Без питания не принимает.
    if world
        .get::<crate::power::ApcPowerReceiver>(receiver)
        .is_some()
        && !crate::power::is_powered(world, receiver)
    {
        return false;
    }
    if storage
        .whitelist
        .as_ref()
        .is_some_and(|w| !w.is_valid(world, to_insert))
    {
        return false;
    }
    if crate::whitelist::has_component_named(world, to_insert, "Unremoveable") {
        return false;
    }
    let multiplier = world.stack_count(to_insert);
    let mut total = 0;
    for (material, volume) in &composition.material_composition {
        if !can_change_material_amount(world, receiver, material, volume * multiplier, false) {
            return false;
        }
        total += volume * multiplier;
    }
    if !can_take_volume(world, receiver, total) {
        return false;
    }
    for (material, volume) in &composition.material_composition {
        try_change_material_amount(world, receiver, material, volume * multiplier, false);
    }
    let now = world.resource::<GameTime>().cur_time().as_secs_f64();
    let color = if storage.ignore_color {
        None
    } else {
        composition
            .material_composition
            .keys()
            .next()
            .and_then(|m| material(world, m))
            .and_then(|m| m.color)
    };
    world.entity_mut(receiver).insert(InsertingMaterialStorage {
        end_time: now + storage.insertion_time,
        material_color: color,
    });
    world.set_appearance(receiver, INSERTING_VISUALS, true);
    world.raise(
        receiver,
        &mut MaterialEntityInserted {
            inserted: to_insert,
        },
    );
    if let Some(sound) = &storage.inserting_sound {
        world.play_entity(sound, receiver, None);
    }
    let text = loc(
        world,
        "machine-insert-item",
        &[
            ("user", LocArg::from(world.entity_arg(user))),
            ("machine", LocArg::from(world.entity_arg(receiver))),
            ("item", LocArg::from(world.entity_arg(to_insert))),
        ],
    );
    world.popup_entity(&text, receiver, PopupType::Small);
    let log = format!(
        "{} inserted {multiplier} {} into {}",
        world.entity_name(user),
        world.entity_name(to_insert),
        world.entity_name(receiver)
    );
    crate::admin_logs::add_admin_log(
        world,
        crate::admin_logs::LogType::Action,
        crate::admin_logs::LogImpact::Low,
        &log,
        &[],
        &[],
    );
    world.queue_delete(to_insert);
    true
}

/// Листы из объёма (`SpawnMultipleFromMaterial`): сколько не набрало листа — остаток.
pub fn spawn_multiple_from_material(
    world: &mut World,
    amount: i32,
    material_id: &str,
    at: EntityCoordinates,
) -> (Vec<Entity>, i32) {
    let Some(proto) = material(world, material_id) else {
        eprintln!("нет материала {material_id}");
        return (Vec::new(), 0);
    };
    let Some(stack_entity) = proto.stack_entity.clone() else {
        return (Vec::new(), 0);
    };
    if amount <= 0 {
        return (Vec::new(), 0);
    }
    let Some(per_stack) = prototype_composition(world, &stack_entity)
        .and_then(|c| c.get(material_id).copied())
        .filter(|v| *v > 0)
    else {
        return (Vec::new(), 0);
    };
    let to_spawn = amount / per_stack;
    let overflow = amount - to_spawn * per_stack;
    if to_spawn == 0 {
        return (Vec::new(), overflow);
    }
    (
        crate::stack::spawn_multiple_at_position(world, &stack_entity, to_spawn, at),
        overflow,
    )
}

/// Изъять материал (`EjectMaterial`): не больше `max_amount`, остаток листа — в машине.
pub fn eject_material(
    world: &mut World,
    entity: Entity,
    material_id: &str,
    max_amount: Option<i32>,
    at: Option<EntityCoordinates>,
) -> Vec<Entity> {
    let Some(at) = at.or_else(|| world.coordinates(entity)) else {
        return Vec::new();
    };
    let mut amount = material_amount(world, entity, material_id, false);
    if let Some(max) = max_amount {
        amount = amount.min(max);
    }
    let (spawned, overflow) = spawn_multiple_from_material(world, amount, material_id, at);
    try_change_material_amount(world, entity, material_id, -(amount - overflow), false);
    spawned
}

/// Изъять всё (`EjectAllMaterial`).
pub fn eject_all_material(world: &mut World, entity: Entity) -> Vec<Entity> {
    let materials: Vec<String> = world
        .get::<MaterialStorage>(entity)
        .map(|s| s.storage.keys().cloned().collect())
        .unwrap_or_default();
    let mut spawned = Vec::new();
    for material in materials {
        spawned.extend(eject_material(world, entity, &material, None, None));
    }
    spawned
}

/// Обновить список разрешённых материалов (`UpdateMaterialWhitelist`).
pub fn update_material_whitelist(world: &mut World, entity: Entity) {
    if world.get::<MaterialStorage>(entity).is_none() {
        return;
    }
    let mut event = GetMaterialWhitelist::default();
    world.raise(entity, &mut event);
    if let Some(mut storage) = world.get_mut::<MaterialStorage>(entity) {
        storage.material_white_list = Some(event.whitelist);
    }
}

/// Изъятие листами по просьбе игрока (`OnEjectMessage`).
fn on_eject(world: &mut World, event: &mut NetEvent<EjectMaterial>) {
    let Some(player) = crate::hands::player(world, event.session) else {
        return;
    };
    let Some(entity) = world
        .get_resource::<astrocore_net::NetEntities>()
        .and_then(|n| n.entity(event.event.entity))
    else {
        return;
    };
    let Some(storage) = world.get::<MaterialStorage>(entity).cloned() else {
        return;
    };
    if !crate::action_blocker::ActionBlockerWorldExt::can_interact(world, player, Some(entity)) {
        return;
    }
    let material_id = event.event.material.clone();
    let Some(proto) = material(world, &material_id).filter(|_| storage.can_eject_stored_materials)
    else {
        return;
    };
    let mut volume = 0;
    if let Some(stack_entity) = &proto.stack_entity {
        let Some(per_sheet) = prototype_composition(world, stack_entity) else {
            return;
        };
        let per_sheet = per_sheet.get(&material_id).copied().unwrap_or(0);
        let sheets = event
            .event
            .sheets_to_extract
            .min(crate::stack::prototype_max_count(world, stack_entity));
        volume = sheets * per_sheet;
    }
    if volume <= 0 || !try_change_material_amount(world, entity, &material_id, -volume, false) {
        return;
    }
    let Some(at) = world.coordinates(entity) else {
        return;
    };
    let (spawned, _) = spawn_multiple_from_material(world, volume, &material_id, at);
    for stack in spawned {
        if world.is_alive(stack) {
            crate::stack::try_merge_to_contacts(world, stack);
        }
    }
}

/// Вид «принимает» гаснет (`Update`).
fn update(world: &mut World) {
    let now = world.resource::<GameTime>().cur_time().as_secs_f64();
    let done: Vec<Entity> = world
        .query::<(Entity, &InsertingMaterialStorage)>()
        .iter(world)
        .filter(|(_, i)| now >= i.end_time)
        .map(|(e, _)| e)
        .collect();
    for entity in done {
        world.set_appearance(entity, INSERTING_VISUALS, false);
        world
            .entity_mut(entity)
            .remove::<InsertingMaterialStorage>();
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<MaterialStorage>();
    world.register_data_component::<InsertingMaterialStorage>();
    world.register_net_event::<EjectMaterial>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<MaterialStorage, MapInit>(|world, entity, _| {
        world.set_appearance(entity, INSERTING_VISUALS, false);
    });
    world.subscribe::<MaterialStorage, InteractUsing>(|world, entity, event| {
        if event.handled
            || !world
                .get::<MaterialStorage>(entity)
                .is_some_and(|s| s.insert_on_interact)
        {
            return;
        }
        event.handled = try_insert_material_entity(world, event.user, event.used, entity);
    });
    world.subscribe_net_event::<EjectMaterial>(on_eject);
    world.subscribe::<MaterialStorage, crate::research::TechnologyDatabaseModified>(
        |world, entity, _| update_material_whitelist(world, entity),
    );
    world.add_game_systems(Update, update);
}

#[cfg(test)]
mod tests;
