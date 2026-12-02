//! Доступ: уровни доступа на ID-картах, считыватели на дверях и машинах, КПК с картой. Образец —
//! `AccessComponent`, `AccessReaderComponent`, `AccessReaderSystem` (`IsAllowed`,
//! `AreAccessTagsAllowed`, `FindPotentialAccessItems`, `FindAccessTags`), `SharedAccessSystem`,
//! `IdCardComponent`, `PdaComponent` и `SharedPdaSystem` SS14 @ 2f4a2aad.
//!
//! Источники доступа действующего: он сам, предметы в руках, предмет в слоте `id`; у КПК —
//! вставленная карта. Считыватель пускает, если хотя бы один набор его уровней целиком есть у
//! действующего, а запрещённых уровней нет. Ключи записей станции — с записями (фаза 6).
//! Взломщик доступа (`EmagType::Access`) стирает уровни считывателя с
//! `breakOnAccessBreaker` — после этого считыватель пускает всех (и журнал стирается).
//! Журнал доступа (`AccessLog`, `LogAccess`): каждый пропуск записывается — время от начала
//! раунда и «имя (должность)» по ID-карте (карта с `bypassLogging` не называет),
//! иначе полный номер (`NameIdentifier`), иначе «неизвестно»; не больше `accessLogLimit`
//! записей, старые уходят; не пишется у остановленной сущности, при выключенном журнале
//! (провод LOG) и для действующего с тегом `PreventAccessLogging`.

use std::collections::{BTreeSet, HashSet};

use astrocore_ecs::{ComponentInit, EventWorldExt, MapInit, Paused, RegistryWorldExt};
use astrocore_map::ContainerWorldExt;
use astrocore_net::NetRegistryWorldExt;
use astrocore_prototypes::Prototypes;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::emag::{EmagType, GotEmagged};
use crate::hands::HandsWorldExt;
use crate::inventory::InventoryWorldExt;
use crate::item_slots::{ItemSlot, add_item_slot, slot_item};

fn yes() -> bool {
    true
}

/// Уровни доступа предмета или существа (`AccessComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Access {
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub tags: BTreeSet<String>,
    /// Группы уровней (`accessGroup`): на старте разворачиваются в уровни.
    #[serde(default)]
    pub groups: BTreeSet<String>,
}

/// Считыватель (`AccessReaderComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccessReader {
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub deny_tags: BTreeSet<String>,
    /// Наборы уровней: хватает любого целиком (`AccessLists`).
    #[serde(default, rename = "access")]
    pub access_lists: Vec<BTreeSet<String>>,
    /// Контейнер, считыватель внутри которого решает за сущность (электроника двери).
    #[serde(default)]
    pub container_access_provider: Option<String>,
    #[serde(default = "yes")]
    pub break_on_access_breaker: bool,
    /// Журнал доступа отключён (`LoggingDisabled`, провод LOG).
    #[serde(default)]
    pub logging_disabled: bool,
    /// Журнал пропусков (`AccessLog`), старые — первыми.
    #[serde(default)]
    pub access_log: std::collections::VecDeque<AccessRecord>,
    /// Сколько записей хранит журнал (`AccessLogLimit`).
    #[serde(default = "access_log_limit")]
    pub access_log_limit: usize,
}

fn access_log_limit() -> usize {
    20
}

/// Запись журнала доступа (`AccessRecord`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AccessRecord {
    /// Время от начала раунда.
    pub access_time: std::time::Duration,
    pub accessor: String,
}

/// Тег действующего, чьи пропуски не пишутся (`PreventAccessLoggingTag`).
const PREVENT_ACCESS_LOGGING_TAG: &str = "PreventAccessLogging";

/// ID-карта (`IdCardComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct IdCard {
    pub full_name: Option<String>,
    pub job_title: Option<String>,
    pub job_icon: Option<String>,
    pub job_prototype: Option<String>,
    pub job_departments: Vec<String>,
    pub bypass_logging: bool,
    /// Меняется ли в микроволновке (`CanMicrowave`).
    pub can_microwave: bool,
}

impl Default for IdCard {
    fn default() -> Self {
        Self {
            full_name: None,
            job_title: None,
            job_icon: None,
            job_prototype: None,
            job_departments: Vec::new(),
            bypass_logging: false,
            can_microwave: true,
        }
    }
}

/// Слот карты в КПК (`PdaComponent.PdaIdSlotId`).
pub const PDA_ID_SLOT: &str = "PDA-id";
/// Слот ручки.
pub const PDA_PEN_SLOT: &str = "PDA-pen";

/// КПК (`PdaComponent`): карта, ручка, стартовая карта.
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Pda {
    pub id_slot: ItemSlot,
    pub pen_slot: ItemSlot,
    /// Стартовая карта.
    #[serde(rename = "id")]
    pub id_card: Option<String>,
    /// Вставленная карта (`ContainedId`).
    #[serde(skip)]
    pub contained_id: Option<Entity>,
    #[serde(skip)]
    pub flashlight_on: bool,
    /// Имя владельца (`OwnerName`).
    #[serde(skip)]
    pub owner_name: Option<String>,
    /// Персонаж-владелец (`PdaOwner`).
    #[serde(skip)]
    pub pda_owner: Option<Entity>,
    #[serde(skip)]
    pub station_name: Option<String>,
    #[serde(skip)]
    pub station_alert_level: Option<String>,
    /// Цвет уровня тревоги, `#RRGGBB`.
    #[serde(skip)]
    pub station_alert_color: Option<String>,
}

/// Уровни группы доступа (`AccessGroupPrototype.Tags`).
fn group_tags(prototypes: &Prototypes, group: &str) -> Vec<String> {
    prototypes
        .resolved_node("accessGroup", group)
        .and_then(|node| node.get("tags").cloned())
        .and_then(|tags| astrocore_data::from_node::<Vec<String>>(&tags).ok())
        .unwrap_or_default()
}

/// Где искать доступ (`FindPotentialAccessItems`): действующий, руки, слот `id` и вставленная
/// в КПК карта.
pub fn potential_access_items(world: &World, user: Entity) -> HashSet<Entity> {
    let mut items = HashSet::new();
    let mut stack = vec![user];
    while let Some(entity) = stack.pop() {
        if !items.insert(entity) {
            continue;
        }
        stack.extend(world.held_items(entity));
        if let Some(id) = world.slot_entity(entity, "id") {
            stack.push(id);
        }
        if world.get::<Pda>(entity).is_some()
            && let Some(card) = slot_item(world, entity, PDA_ID_SLOT)
        {
            stack.push(card);
        }
    }
    items
}

/// Карта из сущности или вставленная в КПК (`TryGetIdCard`).
pub fn get_id_card(world: &World, entity: Entity) -> Option<Entity> {
    if world.get::<IdCard>(entity).is_some() {
        return Some(entity);
    }
    if world.get::<Pda>(entity).is_some() {
        return slot_item(world, entity, PDA_ID_SLOT)
            .filter(|card| world.get::<IdCard>(*card).is_some());
    }
    None
}

/// ID-карта действующего (`TryFindIdCard`): в активной руке, он сам, слот `id`.
pub fn find_id_card(world: &World, user: Entity) -> Option<Entity> {
    world
        .active_item(user)
        .and_then(|item| get_id_card(world, item))
        .or_else(|| get_id_card(world, user))
        .or_else(|| {
            world
                .slot_entity(user, "id")
                .and_then(|id| get_id_card(world, id))
        })
}

/// «Имя (Должность)» по ID-карте (`GetIdentityShortInfo`, `ExtractFullTitle`).
pub fn identity_short_info(world: &World, user: Entity) -> Option<String> {
    identity_short_info_for(world, user, false)
}

/// То же для журнала доступа (`RequestForAccessLogging`): карта с `bypassLogging` молчит.
pub fn identity_short_info_for(
    world: &World,
    user: Entity,
    for_access_logging: bool,
) -> Option<String> {
    let card = world.get::<IdCard>(find_id_card(world, user)?)?;
    if for_access_logging && card.bypass_logging {
        return None;
    }
    let job = card.job_title.clone().unwrap_or_default();
    let job: String = job
        .split(' ')
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => first
                    .to_uppercase()
                    .chain(chars.flat_map(char::to_lowercase))
                    .collect(),
                None => String::new(),
            }
        })
        .collect::<Vec<String>>()
        .join(" ");
    Some(
        format!("{} ({job})", card.full_name.clone().unwrap_or_default())
            .trim()
            .to_owned(),
    )
}

/// Уровни доступа действующего (`FindAccessTags`).
pub fn access_tags(world: &World, user: Entity) -> BTreeSet<String> {
    potential_access_items(world, user)
        .into_iter()
        .filter_map(|item| world.get::<Access>(item))
        .filter(|access| access.enabled)
        .flat_map(|access| access.tags.iter().cloned())
        .collect()
}

/// Пускают ли такие уровни (`AreAccessTagsAllowed`).
pub fn tags_allowed(tags: &BTreeSet<String>, reader: &AccessReader) -> bool {
    if !reader.enabled {
        return true;
    }
    if reader.deny_tags.iter().any(|tag| tags.contains(tag)) {
        return false;
    }
    reader.access_lists.is_empty() || reader.access_lists.iter().any(|set| set.is_subset(tags))
}

fn reader_allows(
    world: &World,
    tags: &BTreeSet<String>,
    target: Entity,
    reader: &AccessReader,
) -> bool {
    if !reader.enabled {
        return true;
    }
    let Some(provider) = &reader.container_access_provider else {
        return tags_allowed(tags, reader);
    };
    if world.get::<Paused>(target).is_some() {
        return true;
    }
    world
        .container(target, provider)
        .map(|container| container.entities().to_vec())
        .unwrap_or_default()
        .into_iter()
        .any(|inner| {
            world
                .get::<AccessReader>(inner)
                .is_some_and(|inner_reader| reader_allows(world, tags, inner, inner_reader))
        })
}

/// Пустил бы считыватель действующего — без записи в журнал (проверка окна на клиенте).
pub fn would_allow(world: &World, user: Entity, target: Entity) -> bool {
    let Some(reader) = world.get::<AccessReader>(target) else {
        return true;
    };
    !reader.enabled || reader_allows(world, &access_tags(world, user), target, reader)
}

/// Пускает ли сущность действующего (`IsAllowed`). Без считывателя — пускает; пропуск
/// пишется в журнал считывателя.
pub fn is_allowed(world: &mut World, user: Entity, target: Entity) -> bool {
    let Some(reader) = world.get::<AccessReader>(target) else {
        return true;
    };
    if !reader.enabled {
        return true;
    }
    let tags = access_tags(world, user);
    if !reader_allows(world, &tags, target, reader) {
        return false;
    }
    use crate::tag::TagWorldExt;
    if !world.has_tag(user, PREVENT_ACCESS_LOGGING_TAG) {
        log_access(world, target, user);
    }
    true
}

/// Записать пропуск действующего (`LogAccess`).
pub fn log_access(world: &mut World, reader: Entity, accessor: Entity) {
    if world.get::<Paused>(reader).is_some()
        || world
            .get::<AccessReader>(reader)
            .is_none_or(|r| r.logging_disabled)
    {
        return;
    }
    let name = world
        .get::<crate::name_identifier::NameIdentifier>(accessor)
        .map(|n| n.full_identifier.clone());
    let name = identity_short_info_for(world, accessor, true)
        .or(name)
        .unwrap_or_else(|| crate::examine::loc(world, "access-reader-unknown-id", &[]));
    log_access_named(world, reader, &name, None, false);
}

/// Записать пропуск под именем (`LogAccess` с именем); `force` — без проверок и предела.
pub fn log_access_named(
    world: &mut World,
    reader: Entity,
    name: &str,
    access_time: Option<std::time::Duration>,
    force: bool,
) {
    let paused = world.get::<Paused>(reader).is_some();
    let station_time = access_time.unwrap_or_else(|| {
        let now = world
            .get_resource::<astrocore_ecs::GameTime>()
            .map(astrocore_ecs::GameTime::cur_time)
            .unwrap_or_default();
        now.saturating_sub(crate::game_ticker::round_start_time(world))
    });
    let Some(mut comp) = world.get_mut::<AccessReader>(reader) else {
        return;
    };
    if !force {
        if paused || comp.logging_disabled {
            return;
        }
        if comp.access_log.len() >= comp.access_log_limit {
            comp.access_log.pop_front();
        }
    }
    comp.access_log.push_back(AccessRecord {
        access_time: station_time,
        accessor: name.to_owned(),
    });
}

/// Считыватель, решающий за сущность (`GetMainAccessReader`): свой или первый считыватель в
/// контейнере `container_access_provider`.
pub fn main_access_reader(world: &World, entity: Entity) -> Option<Entity> {
    let reader = world.get::<AccessReader>(entity)?;
    let Some(provider) = &reader.container_access_provider else {
        return Some(entity);
    };
    let Some(container) = world.container(entity, provider) else {
        return Some(entity);
    };
    Some(
        container
            .entities()
            .iter()
            .copied()
            .find(|inner| world.get::<AccessReader>(*inner).is_some())
            .unwrap_or(entity),
    )
}

/// Взломщик доступа стирает уровни считывателя (`OnEmagged`); повторяемо.
fn on_emagged(world: &mut World, entity: Entity, event: &mut GotEmagged) {
    if !event.kind.contains(EmagType::ACCESS) {
        return;
    }
    if !world
        .get::<AccessReader>(entity)
        .is_some_and(|r| r.break_on_access_breaker)
    {
        return;
    }
    let Some(main) = main_access_reader(world, entity) else {
        return;
    };
    let Some(mut reader) = world.get_mut::<AccessReader>(main) else {
        return;
    };
    if reader.access_lists.is_empty() {
        return;
    }
    event.repeatable = true;
    event.handled = true;
    reader.access_lists.clear();
    reader.access_log.clear();
}

/// Все уровни доступа из прототипов `accessLevel`.
pub fn access_levels(prototypes: &Prototypes) -> Vec<String> {
    let mut ids: Vec<String> = prototypes.ids("accessLevel").map(str::to_owned).collect();
    ids.sort();
    ids
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Access>();
    world.register_data_component::<AccessReader>();
    world.register_data_component::<IdCard>();
    world.register_data_component::<Pda>();
    world.register_net_serde::<IdCard>();
    // Слоты КПК (`OnComponentInit`: `AddItemSlot`).
    world.subscribe::<Pda, ComponentInit>(|world, pda, _| {
        let Some(component) = world.get::<Pda>(pda).cloned() else {
            return;
        };
        let mut id_slot = component.id_slot;
        if id_slot.starting_item.is_none() {
            id_slot.starting_item = component.id_card;
        }
        add_item_slot(world, pda, PDA_ID_SLOT, id_slot);
        add_item_slot(world, pda, PDA_PEN_SLOT, component.pen_slot);
    });
    if !side.is_server() {
        return;
    }
    world.subscribe::<AccessReader, GotEmagged>(on_emagged);
    // Группы разворачиваются в уровни (`OnAccessInit`).
    world.subscribe::<Access, MapInit>(|world, entity, _| {
        let Some(groups) = world.get::<Access>(entity).map(|a| a.groups.clone()) else {
            return;
        };
        let tags: Vec<String> = world
            .get_resource::<Prototypes>()
            .map(|p| groups.iter().flat_map(|g| group_tags(p, g)).collect())
            .unwrap_or_default();
        if let Some(mut access) = world.get_mut::<Access>(entity) {
            access.tags.extend(tags);
        }
    });
}

#[cfg(test)]
pub(crate) mod tests;
