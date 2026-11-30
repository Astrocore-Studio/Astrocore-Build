//! Награды карго: у станции до шести заданий из группы (`cargoBounty`: что и сколько собрать
//! по белому и чёрному спискам, награда, приставка номера); консоль печатает этикетку-манифест
//! и пропускает задание (с доступом, раз в 15 минут — пропуск и выполнение идут в историю);
//! ящик с этикеткой и всем нужным внутри стоит ровно награду; продажа такого ящика выполняет
//! задание, на его место встаёт новое. Ценовой сканер говорит о выполненной награде вместо
//! цены; на поддоне продажи сданное по награде не мешает продаже (даже мобы). Образец —
//! `CargoSystem.Bounty`, `CargoBountyConsoleComponent`, `StationCargoBountyDatabaseComponent`,
//! `CargoBountyLabelComponent`, `CargoBountyPrototype`, `CargoBountyData`,
//! `CargoBountyHistoryData`, `PriceGunSystem.GetPriceOrBounty` SS14 @ 2f4a2aad.
//!
//! Нет пока: работ утилизаторов (группы `SalvageJobTier*`, `SalvageJobBoard`) — вместе с утилем.

use std::collections::BTreeSet;

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_data::DataNode;
use astrocore_ecs::{EventWorldExt, GameTime, GameWorldExt, MapInit, RegistryWorldExt, Update};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::{ContainerManager, ContainerWorldExt, SpawnWorldExt, TransformWorldExt};
use astrocore_prototypes::Prototypes;
use astrocore_ui::{BoundUiMessage, BoundUiOpened, UiWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::cargo_orders::EntitySold;
use crate::examine::loc;
use crate::labels::PAPER_LABEL_SLOT;
use crate::pricing::PriceCalculation;
use crate::stack::StackWorldExt;
use crate::whitelist::EntityWhitelist;

/// Окно наград (`CargoConsoleUiKey.Bounty`).
pub const BOUNTY_UI_KEY: &str = "enum.CargoConsoleUiKey.Bounty";
/// Группа номеров наград (`BountyNameIdentifierGroup`).
const NAME_IDENTIFIER_GROUP: &str = "Bounty";

fn manifest() -> String {
    "PaperCargoBountyManifest".into()
}
fn five() -> f64 {
    5.0
}
fn two() -> f64 {
    2.0
}
fn printer() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Machines/printer.ogg")
}
fn ping() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Effects/Cargo/ping.ogg")
}
fn buzz() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Effects/Cargo/buzz_two.ogg")
}

/// Консоль наград (`CargoBountyConsoleComponent`). Времена — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoBountyConsole {
    #[serde(default = "manifest")]
    pub bounty_label_id: String,
    #[serde(default)]
    pub next_print_time: f64,
    #[serde(default = "five", deserialize_with = "crate::signal_timer::seconds")]
    pub print_delay: f64,
    #[serde(default = "printer")]
    pub print_sound: SoundSpecifier,
    #[serde(default = "ping")]
    pub skip_sound: SoundSpecifier,
    #[serde(default = "buzz")]
    pub deny_sound: SoundSpecifier,
    #[serde(default)]
    pub next_deny_sound_time: f64,
    #[serde(default = "two", deserialize_with = "crate::signal_timer::seconds")]
    pub deny_sound_delay: f64,
}

/// Задание (`CargoBountyData`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CargoBountyData {
    pub id: String,
    pub bounty: String,
}

/// Чем кончилось задание (`BountyResult`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BountyResult {
    Completed,
    Skipped,
}

/// Запись истории (`CargoBountyHistoryData`). Время — секунды игры.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CargoBountyHistoryData {
    pub id: String,
    pub result: BountyResult,
    pub actor_name: Option<String>,
    pub timestamp: f64,
    pub bounty: String,
}

fn six() -> usize {
    6
}
fn station_bounty() -> String {
    "StationBounty".into()
}
fn fifteen_minutes() -> f64 {
    900.0
}

/// Задания станции (`StationCargoBountyDatabaseComponent`). Времена — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StationCargoBountyDatabase {
    #[serde(default = "six")]
    pub max_bounties: usize,
    #[serde(skip)]
    pub bounties: Vec<CargoBountyData>,
    #[serde(skip)]
    pub history: Vec<CargoBountyHistoryData>,
    #[serde(default)]
    pub total_bounties: i32,
    /// Оценённые в этом тике (чтобы награда не считалась дважды).
    #[serde(skip)]
    pub checked_bounties: BTreeSet<String>,
    #[serde(default = "station_bounty")]
    pub group: String,
    #[serde(default)]
    pub next_skip_time: f64,
    #[serde(
        default = "fifteen_minutes",
        deserialize_with = "crate::signal_timer::seconds"
    )]
    pub skip_delay: f64,
}

/// Этикетка-манифест (`CargoBountyLabelComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CargoBountyLabel {
    #[serde(default)]
    pub id: String,
    #[serde(skip)]
    pub calculating: bool,
    #[serde(skip)]
    pub associated_station_id: Option<Entity>,
}

/// Строка задания (`CargoBountyItemEntry`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CargoBountyItemEntry {
    pub whitelist: EntityWhitelist,
    pub blacklist: Option<EntityWhitelist>,
    pub amount: i32,
    pub name: String,
}

/// Награда (`CargoBountyPrototype`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CargoBounty {
    pub id: String,
    pub reward: i32,
    pub description: String,
    pub entries: Vec<CargoBountyItemEntry>,
    pub id_prefix: String,
    pub group: String,
}

/// Состояние окна (`CargoBountyConsoleState`). Время до пропуска — секунды.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CargoBountyConsoleState {
    pub bounties: Vec<CargoBountyData>,
    pub history: Vec<CargoBountyHistoryData>,
    pub until_next_skip: f64,
    /// Когда можно пропускать, секунды игры: окно ведёт отсчёт по своим часам (в SS14 — вычитает
    /// время кадров из `until_next_skip`).
    pub next_skip_time: f64,
}

/// Напечатать этикетку (`BountyPrintLabelMessage`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BountyPrintLabel {
    pub bounty_id: String,
}

/// Пропустить (`BountySkipMessage`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BountySkip {
    pub bounty_id: String,
}

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

fn text(node: &DataNode, key: &str) -> Option<String> {
    node.get(key).and_then(DataNode::as_str).map(str::to_owned)
}

fn whitelist(node: Option<&DataNode>) -> Option<EntityWhitelist> {
    astrocore_data::from_node(node?).ok()
}

/// Награда по прототипу `cargoBounty`.
pub fn cargo_bounty(world: &World, id: &str) -> Option<CargoBounty> {
    let prototypes = world.get_resource::<Prototypes>()?;
    if prototypes.is_abstract("cargoBounty", id) {
        return None;
    }
    let node = prototypes.resolved_node("cargoBounty", id)?;
    let entries = node
        .get("entries")
        .and_then(DataNode::as_seq)
        .unwrap_or_default()
        .iter()
        .map(|entry| CargoBountyItemEntry {
            whitelist: whitelist(entry.get("whitelist")).unwrap_or_default(),
            blacklist: whitelist(entry.get("blacklist")),
            amount: text(entry, "amount")
                .and_then(|a| a.parse().ok())
                .unwrap_or(1),
            name: text(entry, "name").unwrap_or_default(),
        })
        .collect();
    Some(CargoBounty {
        id: id.to_owned(),
        reward: text(node, "reward")
            .and_then(|r| r.parse().ok())
            .unwrap_or(0),
        description: text(node, "description").unwrap_or_default(),
        entries,
        id_prefix: text(node, "idPrefix").unwrap_or_else(|| "NT".into()),
        group: text(node, "group").unwrap_or_else(station_bounty),
    })
}

fn log(world: &mut World, message: &str) {
    add_admin_log(world, LogType::Action, LogImpact::Low, message, &[], &[]);
}

fn console_state(world: &World, station: Entity) -> Option<CargoBountyConsoleState> {
    let db = world.get::<StationCargoBountyDatabase>(station)?;
    Some(CargoBountyConsoleState {
        bounties: db.bounties.clone(),
        history: db.history.clone(),
        until_next_skip: db.next_skip_time - now(world),
        next_skip_time: db.next_skip_time,
    })
}

fn update_console(world: &mut World, console: Entity) {
    let Some(state) = crate::stations::owning_station(world, console)
        .and_then(|station| console_state(world, station))
    else {
        return;
    };
    world.set_ui_state(console, BOUNTY_UI_KEY, &state);
}

/// Все консоли наград (`UpdateBountyConsoles`).
pub fn update_bounty_consoles(world: &mut World) {
    let consoles: Vec<Entity> = world
        .query_filtered::<Entity, bevy_ecs::query::With<CargoBountyConsole>>()
        .iter(world)
        .collect();
    for console in consoles {
        update_console(world, console);
    }
}

/// Задание по номеру (`TryGetBountyFromId`).
pub fn bounty_from_id(world: &World, station: Entity, id: &str) -> Option<CargoBountyData> {
    world
        .get::<StationCargoBountyDatabase>(station)?
        .bounties
        .iter()
        .find(|b| b.id == id)
        .cloned()
}

/// Добавить задание (`TryAddBounty`).
pub fn try_add_bounty_proto(world: &mut World, station: Entity, bounty: &CargoBounty) -> bool {
    let Some(db) = world.get::<StationCargoBountyDatabase>(station) else {
        return false;
    };
    if db.bounties.len() >= db.max_bounties {
        return false;
    }
    let (_, value) =
        crate::name_identifier::generate_unique_name_modifier(world, NAME_IDENTIFIER_GROUP);
    let data = CargoBountyData {
        id: format!("{}{value:03}", bounty.id_prefix),
        bounty: bounty.id.clone(),
    };
    // Номера кончились — такой уже есть.
    if world
        .get::<StationCargoBountyDatabase>(station)
        .is_some_and(|db| db.bounties.iter().any(|b| b.id == data.id))
    {
        eprintln!(
            "награда {} не добавлена: номер {} уже занят",
            bounty.id, data.id
        );
        return false;
    }
    let total = {
        let mut db = world
            .get_mut::<StationCargoBountyDatabase>(station)
            .expect("проверено");
        db.bounties.push(data);
        db.total_bounties += 1;
        db.total_bounties - 1
    };
    let text = format!(
        "Added bounty \"{}\" (id:{total}) to station {}",
        bounty.id,
        world.entity_name(station)
    );
    log(world, &text);
    true
}

/// Случайное задание группы станции, по возможности не повторяющееся (`TryAddBounty`).
pub fn try_add_bounty(world: &mut World, station: Entity) -> bool {
    let Some(db) = world.get::<StationCargoBountyDatabase>(station).cloned() else {
        return false;
    };
    let ids: Vec<String> = world
        .get_resource::<Prototypes>()
        .map(|p| p.ids("cargoBounty").map(str::to_owned).collect())
        .unwrap_or_default();
    let all: Vec<CargoBounty> = ids
        .iter()
        .filter_map(|id| cargo_bounty(world, id))
        .filter(|b| b.group == db.group)
        .collect();
    let filtered: Vec<CargoBounty> = all
        .iter()
        .filter(|p| !db.bounties.iter().any(|b| b.bounty == p.id))
        .cloned()
        .collect();
    let pool = if filtered.is_empty() { all } else { filtered };
    if pool.is_empty() {
        return false;
    }
    let index = crate::random::random(world).range(0, pool.len() as i32) as usize;
    try_add_bounty_proto(world, station, &pool[index])
}

/// Дополнить задания до предела (`FillBountyDatabase`).
pub fn fill_bounty_database(world: &mut World, station: Entity) {
    loop {
        let Some(db) = world.get::<StationCargoBountyDatabase>(station) else {
            return;
        };
        if db.bounties.len() >= db.max_bounties || !try_add_bounty(world, station) {
            break;
        }
    }
    update_bounty_consoles(world);
}

/// Убрать задание в историю (`TryRemoveBounty`).
pub fn try_remove_bounty(
    world: &mut World,
    station: Entity,
    id: &str,
    skipped: bool,
    actor: Option<Entity>,
) -> bool {
    let actor_name = actor.and_then(|a| crate::access::identity_short_info(world, a));
    let time = now(world);
    let Some(mut db) = world.get_mut::<StationCargoBountyDatabase>(station) else {
        return false;
    };
    let Some(index) = db.bounties.iter().position(|b| b.id == id) else {
        return false;
    };
    let data = db.bounties.remove(index);
    db.history.push(CargoBountyHistoryData {
        id: data.id,
        result: if skipped {
            BountyResult::Skipped
        } else {
            BountyResult::Completed
        },
        actor_name,
        timestamp: time,
        bounty: data.bounty,
    });
    true
}

/// Подходит ли сущность под строку (`IsValidBountyEntry`).
pub fn is_valid_bounty_entry(world: &World, entity: Entity, entry: &CargoBountyItemEntry) -> bool {
    entry.whitelist.is_valid(world, entity)
        && !entry
            .blacklist
            .as_ref()
            .is_some_and(|b| b.is_valid(world, entity))
}

/// Ящик и всё в его контейнерах, кроме этикеток-манифестов (`GetBountyEntities`).
fn bounty_entities(world: &World, entity: Entity, out: &mut Vec<Entity>) {
    if !out.contains(&entity) {
        out.push(entity);
    }
    let contained: Vec<Entity> = world
        .get::<ContainerManager>(entity)
        .map(|m| {
            m.containers
                .values()
                .flat_map(|c| c.entities().iter().copied())
                .collect()
        })
        .unwrap_or_default();
    for item in contained {
        if world.get::<CargoBountyLabel>(item).is_some() {
            continue;
        }
        bounty_entities(world, item, out);
    }
}

/// Хватает ли всего по строкам (`IsBountyComplete`); что пошло в зачёт — второе значение.
/// Сущность, закрывшая одну строку, другим не засчитывается.
pub fn entries_complete(
    world: &World,
    mut entities: Vec<Entity>,
    entries: &[CargoBountyItemEntry],
) -> (bool, Vec<Entity>) {
    let mut used = Vec::new();
    for entry in entries {
        let mut count = 0;
        let mut temp = Vec::new();
        for entity in &entities {
            if !is_valid_bounty_entry(world, *entity, entry) {
                continue;
            }
            count += world.stack_count(*entity);
            temp.push(*entity);
            if count >= entry.amount {
                break;
            }
        }
        if count < entry.amount {
            return (false, Vec::new());
        }
        entities.retain(|e| !temp.contains(e));
        used.extend(temp);
    }
    (true, used)
}

/// Этикетка в слоте ящика (`TryGetBountyLabel`).
fn bounty_label(world: &World, entity: Entity) -> Option<(Entity, CargoBountyLabel)> {
    let label = world
        .container(entity, PAPER_LABEL_SLOT)?
        .entities()
        .first()
        .copied()?;
    Some((label, world.get::<CargoBountyLabel>(label)?.clone()))
}

/// Выполнено ли задание ящиком `entity` по его этикетке (`IsBountyComplete`).
pub fn is_bounty_complete(world: &World, entity: Entity) -> (bool, Vec<Entity>) {
    let Some((_, label)) = bounty_label(world, entity) else {
        return (false, Vec::new());
    };
    let Some(bounty) = label
        .associated_station_id
        .and_then(|station| bounty_from_id(world, station, &label.id))
    else {
        return (false, Vec::new());
    };
    is_data_complete(world, entity, &bounty)
}

fn is_data_complete(world: &World, entity: Entity, data: &CargoBountyData) -> (bool, Vec<Entity>) {
    is_proto_complete(world, entity, &data.bounty)
}

/// Выполнено ли задание прототипа `bounty` сущностью и её содержимым
/// (`IsBountyComplete(container, prototypeId)`).
pub fn is_proto_complete(world: &World, entity: Entity, bounty: &str) -> (bool, Vec<Entity>) {
    let Some(proto) = cargo_bounty(world, bounty) else {
        return (false, Vec::new());
    };
    let mut entities = Vec::new();
    bounty_entities(world, entity, &mut entities);
    entries_complete(world, entities, &proto.entries)
}

/// Манифест (`SetupBountyLabel`).
pub fn setup_bounty_label(
    world: &mut World,
    label: Entity,
    station: Entity,
    bounty: &CargoBountyData,
) {
    if world.get::<crate::paper::Paper>(label).is_none()
        || world.get::<CargoBountyLabel>(label).is_none()
    {
        return;
    }
    let Some(proto) = cargo_bounty(world, &bounty.bounty) else {
        return;
    };
    if let Some(mut component) = world.get_mut::<CargoBountyLabel>(label) {
        component.id = bounty.id.clone();
        component.associated_station_id = Some(station);
    }
    let mut lines = vec![
        loc(
            world,
            "bounty-manifest-header",
            &[("id", LocArg::from(bounty.id.clone()))],
        ),
        loc(world, "bounty-manifest-list-start", &[]),
    ];
    for entry in &proto.entries {
        let item = loc(world, &entry.name, &[]);
        let line = loc(
            world,
            "bounty-console-manifest-entry",
            &[
                ("amount", LocArg::from(i64::from(entry.amount))),
                ("item", LocArg::from(item)),
            ],
        );
        lines.push(format!("- {line}"));
    }
    lines.push(loc(
        world,
        "bounty-console-manifest-reward",
        &[("reward", LocArg::from(i64::from(proto.reward)))],
    ));
    crate::paper::set_content(world, label, &lines.join("\n"));
}

fn on_print_label(world: &mut World, console: Entity, bounty_id: &str) {
    let time = now(world);
    let Some(component) = world.get::<CargoBountyConsole>(console).cloned() else {
        return;
    };
    if time < component.next_print_time {
        return;
    }
    let Some(station) = crate::stations::owning_station(world, console) else {
        return;
    };
    let Some(bounty) = bounty_from_id(world, station, bounty_id) else {
        return;
    };
    let Some(at) = world.coordinates(console) else {
        return;
    };
    let Ok(label) = world.spawn_attached(&component.bounty_label_id, at) else {
        return;
    };
    if let Some(mut stored) = world.get_mut::<CargoBountyConsole>(console) {
        stored.next_print_time = time + stored.print_delay;
    }
    setup_bounty_label(world, label, station, &bounty);
    world.play_entity(&component.print_sound, console, None);
}

fn on_skip(world: &mut World, console: Entity, actor: Entity, bounty_id: &str) {
    let time = now(world);
    let Some(station) = crate::stations::owning_station(world, console) else {
        return;
    };
    let Some(next_skip) = world
        .get::<StationCargoBountyDatabase>(station)
        .map(|d| d.next_skip_time)
    else {
        return;
    };
    if time < next_skip || bounty_from_id(world, station, bounty_id).is_none() {
        return;
    }
    let Some(component) = world.get::<CargoBountyConsole>(console).cloned() else {
        return;
    };
    if world.get::<crate::access::AccessReader>(console).is_some()
        && !crate::access::is_allowed(world, actor, console)
    {
        if time >= component.next_deny_sound_time {
            if let Some(mut stored) = world.get_mut::<CargoBountyConsole>(console) {
                stored.next_deny_sound_time = time + stored.deny_sound_delay;
            }
            world.play_entity(&component.deny_sound, console, None);
        }
        return;
    }
    if !try_remove_bounty(world, station, bounty_id, true, Some(actor)) {
        return;
    }
    fill_bounty_database(world, station);
    if let Some(mut db) = world.get_mut::<StationCargoBountyDatabase>(station) {
        db.next_skip_time = time + db.skip_delay;
    }
    update_console(world, console);
    world.play_entity(&component.skip_sound, console, None);
}

/// Цена этикетки (`OnGetBountyPrice`): выполненный ящик стоит ровно награду.
fn on_label_price(world: &mut World, label: Entity, event: &mut PriceCalculation) {
    let Some(component) = world.get::<CargoBountyLabel>(label).cloned() else {
        return;
    };
    if event.handled || component.calculating {
        return;
    }
    // Этикетка должна быть наклеена на ящик.
    let Some(owner) = world
        .containing_container(label)
        .filter(|c| *c.id == *PAPER_LABEL_SLOT)
        .map(|c| c.owner)
    else {
        return;
    };
    let Some(station) = component.associated_station_id else {
        return;
    };
    let Some(db) = world.get::<StationCargoBountyDatabase>(station) else {
        return;
    };
    if db.checked_bounties.contains(&component.id) {
        return;
    }
    let Some(bounty) = bounty_from_id(world, station, &component.id) else {
        return;
    };
    let Some(proto) = cargo_bounty(world, &bounty.bounty) else {
        return;
    };
    if !is_data_complete(world, owner, &bounty).0 {
        return;
    }
    if let Some(mut db) = world.get_mut::<StationCargoBountyDatabase>(station) {
        db.checked_bounties.insert(component.id.clone());
    }
    event.handled = true;
    if let Some(mut stored) = world.get_mut::<CargoBountyLabel>(label) {
        stored.calculating = true;
    }
    let crate_price = crate::pricing::get_price(world, owner, true);
    event.price = f64::from(proto.reward) - crate_price;
    if let Some(mut stored) = world.get_mut::<CargoBountyLabel>(label) {
        stored.calculating = false;
    }
}

/// Проданные ящики выполняют задания (`OnSold`).
fn on_sold(world: &mut World, event: &mut EntitySold) {
    for sold in event.sold.clone() {
        let Some((_, label)) = bounty_label(world, sold) else {
            continue;
        };
        let Some(station) = label.associated_station_id else {
            continue;
        };
        let Some(bounty) = bounty_from_id(world, station, &label.id) else {
            continue;
        };
        if !is_data_complete(world, sold, &bounty).0 {
            continue;
        }
        try_remove_bounty(world, station, &bounty.id, false, None);
        fill_bounty_database(world, station);
        let text = format!(
            "Bounty \"{}\" (id:{}) was fulfilled",
            bounty.bounty, bounty.id
        );
        log(world, &text);
    }
}

/// Оценки тика забываются (`UpdateBounty`).
fn update(world: &mut World) {
    for mut db in world
        .query::<&mut StationCargoBountyDatabase>()
        .iter_mut(world)
    {
        if !db.checked_bounties.is_empty() {
            db.checked_bounties.clear();
        }
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<CargoBountyConsole>();
    world.register_data_component::<StationCargoBountyDatabase>();
    world.register_data_component::<CargoBountyLabel>();
    world.register_ui_message::<BountyPrintLabel>();
    world.register_ui_message::<BountySkip>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<CargoBountyConsole, BoundUiOpened>(|world, console, _| {
        update_console(world, console);
    });
    world.subscribe::<CargoBountyConsole, BoundUiMessage<BountyPrintLabel>>(
        |world, console, event| {
            let id = event.message.bounty_id.clone();
            on_print_label(world, console, &id);
        },
    );
    world.subscribe::<CargoBountyConsole, BoundUiMessage<BountySkip>>(|world, console, event| {
        let id = event.message.bounty_id.clone();
        on_skip(world, console, event.actor, &id);
    });
    world.subscribe::<CargoBountyLabel, PriceCalculation>(on_label_price);
    world.subscribe_broadcast::<EntitySold>(on_sold);
    world.subscribe::<StationCargoBountyDatabase, MapInit>(|world, station, _| {
        fill_bounty_database(world, station);
    });
    world.add_game_systems(Update, update);
}

#[cfg(test)]
mod tests;
