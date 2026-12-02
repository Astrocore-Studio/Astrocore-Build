//! Заказы карго: товары (`cargoProduct`) рынков консоли и станции; заказы на счёт отдела
//! (консоль-принтер печатает накладную, накладную можно вставить в консоль заказов);
//! одобрение — доступ, не больше 20 невыданных, хватает денег; выдача — на свободные
//! поддоны закупки торговой станции или телепадом, связанным с консолью; ящик (если задан) с
//! товаром и накладной под этикеткой; деньги — на счёт; снятие и перевод средств с лимитом;
//! продажа всего с поддонов продажи — деньги по долям, запертое — на счёт отдела. Образец —
//! `CargoSystem.Orders`, `.TradeStation`, `.Telepad`, `.Funds` (снятие), `CargoOrderData`,
//! `CargoProductPrototype`, `CargoOrderConsoleComponent`, `StationCargoOrderDatabaseComponent`,
//! `CargoSlipComponent`, `CargoPalletComponent`, `CargoPalletConsoleComponent`,
//! `TradeStationComponent`, `CargoTelepadComponent`, `CashComponent`,
//! `CargoSellBlacklistComponent`, `OverrideSellComponent`, `FulfillCargoOrderEvent`,
//! `EntitySoldEvent`, сообщения окон SS14 @ 2f4a2aad.
//!
//! Поддон — клетка, на которой он стоит (в SS14 — его собственные границы).
//!
//! Взломанная электромагнитом консоль одобряет заказы без имени одобрившего и снимает
//! деньги со счёта без объявления по радио.
//!
//! Осколки разбитой торговой станции — тоже торговые станции (`OnTradeSplit`).

use std::collections::BTreeMap;

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_data::DataNode;
use astrocore_ecs::{
    EventWorldExt, GameTime, GameWorldExt, LifecycleWorldExt, MetaData, RegistryWorldExt, Update,
};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::{
    ContainerWorldExt, EntityCoordinates, SpawnWorldExt, TileCoord, Transform, TransformWorldExt,
};
use astrocore_math::{Box2, Vec2};
use astrocore_physics::{BodyType, Physics, PhysicsWorldExt};
use astrocore_prototypes::Prototypes;
use astrocore_ui::{BoundUiMessage, BoundUiOpened, UiWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::cargo::{StationBankAccount, balance, update_bank_account, update_bank_account_single};
use crate::emag::{EmagType, GotEmagged, check_flag, interaction_applies};
use crate::examine::loc;
use crate::interaction::InteractUsing;
use crate::popups::{PopupType, PopupWorldExt};
use crate::sprite_specifier::SpriteSpecifier;

/// Окно заказов (`CargoConsoleUiKey.Orders`).
pub const ORDERS_UI_KEY: &str = "enum.CargoConsoleUiKey.Orders";
/// Окно продажи (`CargoPalletConsoleUiKey.Sale`).
pub const SALE_UI_KEY: &str = "enum.CargoPalletConsoleUiKey.Sale";
/// Вид телепада (`CargoTelepadVisuals.State`): `Unpowered`, `Idle`, `Teleporting`.
pub const TELEPAD_VISUALS: &str = "enum.CargoTelepadVisuals.State";
/// Канал объявлений карго (`BaseAnnouncementChannel`).
const BASE_ANNOUNCEMENT_CHANNEL: &str = "Supply";
const APPROVE_SOUND: &str = "/Audio/Effects/Cargo/ping.ogg";

/// Режим консоли (`CargoOrderConsoleMode`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CargoOrderConsoleMode {
    #[default]
    DirectOrder,
    PrintSlip,
    SendToPrimary,
}

fn cargo() -> String {
    "Cargo".into()
}
fn error_sound() -> SoundSpecifier {
    SoundSpecifier::collection("CargoError")
}
fn toggle_sound() -> SoundSpecifier {
    SoundSpecifier::collection("CargoToggleLimit")
}
fn fifth() -> f32 {
    0.2
}
fn minute() -> f64 {
    60.0
}
fn ten() -> f64 {
    10.0
}
fn credit() -> String {
    "Credit".into()
}
fn markets() -> Vec<String> {
    [
        "market",
        "SalvageJobReward2",
        "SalvageJobReward3",
        "SalvageJobRewardMAX",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}
fn supply() -> String {
    "Supply".into()
}
fn five() -> f64 {
    5.0
}
fn printer() -> SoundSpecifier {
    SoundSpecifier::collection("PrinterPrint")
}
fn beep() -> SoundSpecifier {
    SoundSpecifier::collection("CargoBeep")
}
fn two() -> f64 {
    2.0
}

/// Консоль заказов (`CargoOrderConsoleComponent`). Времена — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoOrderConsole {
    #[serde(default = "cargo")]
    pub account: String,
    #[serde(default = "error_sound")]
    pub error_sound: SoundSpecifier,
    #[serde(default = "toggle_sound")]
    pub toggle_limit_sound: SoundSpecifier,
    #[serde(default)]
    pub transfer_unbounded: bool,
    #[serde(default = "fifth")]
    pub base_transfer_limit: f32,
    #[serde(default)]
    pub next_account_action_time: f64,
    #[serde(default = "minute", deserialize_with = "crate::signal_timer::seconds")]
    pub base_account_action_delay: f64,
    #[serde(default = "ten", deserialize_with = "crate::signal_timer::seconds")]
    pub unbounded_account_action_delay: f64,
    #[serde(default = "credit")]
    pub cash_type: String,
    #[serde(default = "markets")]
    pub allowed_groups: Vec<String>,
    #[serde(default)]
    pub remove_limit_access: Vec<String>,
    #[serde(default = "supply")]
    pub announcement_channel: String,
    #[serde(default)]
    pub mode: CargoOrderConsoleMode,
    #[serde(default)]
    pub next_print_time: f64,
    #[serde(default = "five", deserialize_with = "crate::signal_timer::seconds")]
    pub print_delay: f64,
    #[serde(default = "printer")]
    pub print_sound: SoundSpecifier,
    #[serde(default = "beep")]
    pub scan_sound: SoundSpecifier,
    #[serde(default)]
    pub next_deny_sound_time: f64,
    #[serde(default = "two", deserialize_with = "crate::signal_timer::seconds")]
    pub deny_sound_delay: f64,
}

impl CargoOrderConsole {
    pub fn transfer_limit(&self) -> f32 {
        if self.transfer_unbounded {
            1.0
        } else {
            self.base_transfer_limit
        }
    }

    pub fn account_action_delay(&self) -> f64 {
        if self.transfer_unbounded {
            self.unbounded_account_action_delay
        } else {
            self.base_account_action_delay
        }
    }
}

/// Заказ (`CargoOrderData`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoOrderData {
    pub order_id: i32,
    pub product: String,
    pub order_quantity: i32,
    #[serde(default)]
    pub num_dispatched: i32,
    #[serde(default)]
    pub requester: String,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub approved: bool,
    /// Консоль, которая одобрила (в SS14 — сетевой номер).
    #[serde(skip)]
    pub approving_console: Option<Entity>,
    #[serde(default)]
    pub approver: Option<String>,
    pub account: String,
}

fn capacity() -> i32 {
    20
}
fn market() -> Vec<String> {
    vec!["market".into()]
}
fn invoice() -> String {
    "PaperCargoInvoice".into()
}

/// Заказы станции (`StationCargoOrderDatabaseComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StationCargoOrderDatabase {
    #[serde(default = "capacity")]
    pub capacity: i32,
    #[serde(default)]
    pub orders: BTreeMap<String, Vec<CargoOrderData>>,
    #[serde(skip)]
    pub num_orders_created: i32,
    #[serde(default = "market")]
    pub markets: Vec<String>,
    #[serde(default = "invoice")]
    pub printer_output: String,
}

/// Накладная (`CargoSlipComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoSlip {
    #[serde(default)]
    pub product: String,
    #[serde(default)]
    pub requester: String,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub order_quantity: i32,
    #[serde(default)]
    pub account: String,
}

/// Вид поддона (`BuySellType`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BuySellType {
    Buy,
    Sell,
    #[default]
    All,
}

impl BuySellType {
    fn matches(self, request: BuySellType) -> bool {
        self == BuySellType::All || request == BuySellType::All || self == request
    }
}

/// Поддон (`CargoPalletComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoPallet {
    #[serde(default)]
    pub pallet_type: BuySellType,
}

/// Консоль продажи (`CargoPalletConsoleComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct CargoPalletConsole {}

/// Торговая станция (`TradeStationComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct TradeStation {
    #[serde(default)]
    pub hacked: bool,
}

/// Деньги (`CashComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Cash {}

/// Не продаётся (`CargoSellBlacklistComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct CargoSellBlacklist {}

/// Выручка — на счёт отдела (`OverrideSellComponent`: запертые ящики).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverrideSell {
    pub override_account: String,
}

/// Состояние телепада (`CargoTelepadState`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CargoTelepadState {
    #[default]
    Unpowered,
    Idle,
    Teleporting,
}

fn phasein() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Machines/phasein.ogg")
}
fn order_receiver() -> String {
    "OrderReceiver".into()
}

/// Телепад (`CargoTelepadComponent`). Времена — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoTelepad {
    #[serde(default)]
    pub current_orders: Vec<CargoOrderData>,
    #[serde(default = "five", deserialize_with = "crate::signal_timer::seconds")]
    pub delay: f64,
    #[serde(default)]
    pub next_teleport: f64,
    #[serde(default)]
    pub current_state: CargoTelepadState,
    #[serde(default = "phasein")]
    pub teleport_sound: SoundSpecifier,
    #[serde(default = "invoice")]
    pub printer_output: String,
    #[serde(default = "order_receiver")]
    pub receiver_port: String,
}

/// Товар (`CargoProductPrototype`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CargoProduct {
    pub id: String,
    pub name: String,
    pub description: String,
    pub product: String,
    /// Ящик и его контейнер (`CargoProductContainer`).
    pub container: Option<(String, String)>,
    pub cost: i32,
    pub category: String,
    pub group: String,
    /// Значок в окне консоли (`Icon`); без него картинки нет.
    pub icon: Option<SpriteSpecifier>,
}

/// Заказать (`CargoConsoleAddOrderMessage`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CargoConsoleAddOrder {
    pub requester: String,
    pub reason: String,
    pub cargo_product_id: String,
    pub amount: i32,
}

/// Отменить заказ (`CargoConsoleRemoveOrderMessage`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CargoConsoleRemoveOrder {
    pub order_id: i32,
}

/// Одобрить заказ (`CargoConsoleApproveOrderMessage`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CargoConsoleApproveOrder {
    pub order_id: i32,
}

/// Снять или перевести деньги (`CargoConsoleWithdrawFundsMessage`): без счёта — наличными.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CargoConsoleWithdrawFunds {
    pub account: Option<String>,
    pub amount: i32,
}

/// Снять лимит перевода (`CargoConsoleToggleLimitMessage`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CargoConsoleToggleLimit;

/// Продать (`CargoPalletSellMessage`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CargoPalletSell;

/// Оценить (`CargoPalletAppraiseMessage`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CargoPalletAppraise;

/// Состояние окна заказов (`CargoConsoleInterfaceState`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CargoConsoleInterfaceState {
    pub name: String,
    pub count: i32,
    pub capacity: i32,
    pub orders: Vec<CargoOrderData>,
    pub products: Vec<String>,
    /// Баланс счёта консоли (в SS14 окно читает счета станции).
    pub balance: i32,
    pub account: String,
    /// Остальные счета станции — куда переводить (в SS14 окно читает счета станции).
    pub other_accounts: Vec<String>,
    /// Поля консоли (в SS14 окно читает компонент консоли).
    pub transfer_limit: f32,
    pub transfer_unbounded: bool,
    pub mode: CargoOrderConsoleMode,
    /// Когда снова можно снять или перевести, секунды игры.
    pub next_account_action_time: f64,
}

/// Состояние окна продажи (`CargoPalletConsoleInterfaceState`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct CargoPalletConsoleInterfaceState {
    pub appraisal: i32,
    pub count: i32,
    pub enabled: bool,
}

/// Выдать заказ иначе (`FulfillCargoOrderEvent`). Широковещательно.
#[derive(Debug, Clone)]
pub struct FulfillCargoOrder {
    pub station: Entity,
    pub order: CargoOrderData,
    pub fulfillment_entity: Option<Entity>,
    pub handled: bool,
}

/// Продано (`EntitySoldEvent`). Широковещательно, до удаления.
#[derive(Debug, Clone)]
pub struct EntitySold {
    pub sold: Vec<Entity>,
    pub station: Entity,
}

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

fn log(world: &mut World, text: &str) {
    add_admin_log(world, LogType::Action, LogImpact::Low, text, &[], &[]);
}

/// Товар по прототипу; имя и описание — свои или прототипа сущности.
pub fn cargo_product(world: &World, id: &str) -> Option<CargoProduct> {
    let prototypes = world.get_resource::<Prototypes>()?;
    if prototypes.is_abstract("cargoProduct", id) {
        return None;
    }
    let node = prototypes.resolved_node("cargoProduct", id)?;
    let text = |key: &str| node.get(key).and_then(DataNode::as_str).map(str::to_owned);
    let product = text("product").unwrap_or_default();
    let entity_text = world
        .get_resource::<astrocore_loc::EntityNames>()
        .and_then(|n| n.get(&product));
    let name = match text("name") {
        Some(key) => loc(world, &key, &[]),
        None => entity_text
            .and_then(|t| t.name.clone())
            .unwrap_or_else(|| product.clone()),
    };
    let description = match text("description") {
        Some(key) => loc(world, &key, &[]),
        None => entity_text
            .and_then(|t| t.description.clone())
            .unwrap_or_default(),
    };
    let container = node.get("container").and_then(|c| {
        Some((
            c.get("entity")?.as_str()?.to_owned(),
            c.get("containerId")?.as_str()?.to_owned(),
        ))
    });
    Some(CargoProduct {
        id: id.to_owned(),
        name,
        description,
        product,
        container,
        cost: text("cost").and_then(|c| c.parse().ok()).unwrap_or(0),
        category: text("category").unwrap_or_default(),
        group: text("group").unwrap_or_else(|| "market".into()),
        icon: node.get("icon").and_then(SpriteSpecifier::parse),
    })
}

/// Все товары по порядку прототипов.
pub fn all_products(world: &World) -> Vec<CargoProduct> {
    let ids: Vec<String> = world
        .get_resource::<Prototypes>()
        .map(|p| p.ids("cargoProduct").map(str::to_owned).collect())
        .unwrap_or_default();
    ids.iter()
        .filter_map(|id| cargo_product(world, id))
        .collect()
}

/// Товары консоли (`GetAvailableProducts`): рынок и консоли, и станции.
pub fn available_products(world: &World, console: Entity) -> Vec<String> {
    let Some(station) = crate::stations::owning_station(world, console) else {
        return Vec::new();
    };
    let (Some(component), Some(db)) = (
        world.get::<CargoOrderConsole>(console),
        world.get::<StationCargoOrderDatabase>(station),
    ) else {
        return Vec::new();
    };
    let markets: Vec<&String> = component
        .allowed_groups
        .iter()
        .filter(|g| db.markets.contains(g))
        .collect();
    all_products(world)
        .into_iter()
        .filter(|p| markets.contains(&&p.group))
        .map(|p| p.id)
        .collect()
}

/// Невыданное одобренное на счёт (`GetOutstandingOrderCount`): своё и через основной счёт.
pub fn outstanding_order_count(world: &World, station: Entity, account: &str) -> i32 {
    let (Some(db), Some(bank)) = (
        world.get::<StationCargoOrderDatabase>(station),
        world.get::<StationBankAccount>(station),
    ) else {
        return 0;
    };
    let count = |orders: Option<&Vec<CargoOrderData>>, filter: bool| -> i32 {
        orders
            .map(|list| {
                list.iter()
                    .filter(|o| o.approved && (!filter || o.account == account))
                    .map(|o| o.order_quantity - o.num_dispatched)
                    .sum()
            })
            .unwrap_or(0)
    };
    let mut amount = count(db.orders.get(account), false);
    if account == bank.primary_account {
        return amount;
    }
    amount += count(db.orders.get(&bank.primary_account), true);
    amount
}

/// Тот же ли это мир, что у станции (`OnSameMap`).
fn on_same_map(world: &mut World, entity: Entity, station: Option<Entity>) -> bool {
    let Some(station) = station else {
        return false;
    };
    let Some(grid) = crate::emergency_shuttle::largest_grid(world, station) else {
        return false;
    };
    let map = |e: Entity| world.get::<Transform>(e).and_then(Transform::map);
    map(grid).is_some() && map(grid) == map(entity)
}

/// Заказы, видные консоли (`RelevantOrders`).
fn relevant_orders(world: &World, station: Entity, account: &str) -> Vec<CargoOrderData> {
    let (Some(db), Some(bank)) = (
        world.get::<StationCargoOrderDatabase>(station),
        world.get::<StationBankAccount>(station),
    ) else {
        return Vec::new();
    };
    let mut orders = db.orders.get(account).cloned().unwrap_or_default();
    if account != bank.primary_account {
        orders.extend(
            db.orders
                .get(&bank.primary_account)
                .into_iter()
                .flatten()
                .filter(|o| o.account == account)
                .cloned(),
        );
    }
    orders
}

/// Окно консоли (`UpdateOrderState`).
pub fn update_order_state(world: &mut World, console: Entity) {
    let Some(component) = world.get::<CargoOrderConsole>(console).cloned() else {
        return;
    };
    let Some(station) = crate::stations::owning_station(world, console) else {
        return;
    };
    let Some(capacity) = world
        .get::<StationCargoOrderDatabase>(station)
        .map(|d| d.capacity)
    else {
        return;
    };
    let state = CargoConsoleInterfaceState {
        name: world.entity_name(station),
        count: outstanding_order_count(world, station, &component.account),
        capacity,
        orders: relevant_orders(world, station, &component.account),
        products: available_products(world, console),
        balance: balance(world, station, &component.account),
        account: component.account.clone(),
        other_accounts: world
            .get::<StationBankAccount>(station)
            .map(|b| {
                b.accounts
                    .keys()
                    .filter(|a| **a != component.account)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default(),
        transfer_limit: component.transfer_limit(),
        transfer_unbounded: component.transfer_unbounded,
        mode: component.mode,
        next_account_action_time: component.next_account_action_time,
    };
    world.set_ui_state(console, ORDERS_UI_KEY, &state);
}

/// Все консоли станции (`UpdateOrders`).
pub fn update_orders(world: &mut World, station: Entity) {
    let consoles: Vec<Entity> = world
        .query_filtered::<Entity, bevy_ecs::query::With<CargoOrderConsole>>()
        .iter(world)
        .collect();
    for console in consoles {
        if crate::stations::owning_station(world, console) == Some(station) {
            update_order_state(world, console);
        }
    }
}

fn play_deny(world: &mut World, console: Entity) {
    let time = now(world);
    let Some(component) = world.get::<CargoOrderConsole>(console).cloned() else {
        return;
    };
    if time < component.next_deny_sound_time {
        return;
    }
    if let Some(mut stored) = world.get_mut::<CargoOrderConsole>(console) {
        stored.next_deny_sound_time = time + stored.deny_sound_delay;
    }
    world.play_entity(&component.error_sound, console, None);
}

fn popup_cursor(world: &mut World, user: Entity, key: &str, args: &[(&str, LocArg)]) {
    let text = loc(world, key, args);
    world.popup_cursor(&text, user, PopupType::Small);
}

fn add_order(world: &mut World, station: Entity, account: &str, data: CargoOrderData) {
    if let Some(mut db) = world.get_mut::<StationCargoOrderDatabase>(station) {
        db.orders.entry(account.to_owned()).or_default().push(data);
    }
    update_orders(world, station);
}

fn next_order_id(world: &mut World, station: Entity) -> i32 {
    world
        .get_mut::<StationCargoOrderDatabase>(station)
        .map(|mut db| {
            db.num_orders_created += 1;
            db.num_orders_created
        })
        .unwrap_or(0)
}

/// Заказ с консоли (`OnAddOrderMessage`).
pub fn on_add_order(
    world: &mut World,
    console: Entity,
    actor: Entity,
    message: &CargoConsoleAddOrder,
) {
    if message.amount <= 0 {
        return;
    }
    let station = crate::stations::owning_station(world, console);
    if !on_same_map(world, console, station) {
        return;
    }
    let Some(station) = station else {
        return;
    };
    if world.get::<StationCargoOrderDatabase>(station).is_none() {
        return;
    }
    let Some(primary) = world
        .get::<StationBankAccount>(station)
        .map(|b| b.primary_account.clone())
    else {
        return;
    };
    let Some(product) = cargo_product(world, &message.cargo_product_id) else {
        eprintln!("заказ несуществующего товара {}", message.cargo_product_id);
        return;
    };
    if !available_products(world, console).contains(&product.id) {
        return;
    }
    let Some(component) = world.get::<CargoOrderConsole>(console).cloned() else {
        return;
    };
    if component.mode == CargoOrderConsoleMode::PrintSlip {
        print_slip(world, console, message, &product);
        return;
    }
    let target = if component.mode == CargoOrderConsoleMode::SendToPrimary {
        primary
    } else {
        component.account.clone()
    };
    let id = next_order_id(world, station);
    let data = CargoOrderData {
        order_id: id,
        product: product.id.clone(),
        order_quantity: message.amount,
        num_dispatched: 0,
        requester: message.requester.clone(),
        reason: message.reason.clone(),
        approved: false,
        approving_console: None,
        approver: None,
        account: component.account.clone(),
    };
    let text = format!(
        "{} added order [orderId:{id}, quantity:{}, product:{}, requester:{}, reason:{}]",
        world.entity_name(actor),
        data.order_quantity,
        data.product,
        data.requester,
        data.reason
    );
    add_order(world, station, &target, data);
    log(world, &text);
}

/// Накладная вместо заказа (`OnAddOrderMessageSlipPrinter`).
fn print_slip(
    world: &mut World,
    console: Entity,
    message: &CargoConsoleAddOrder,
    product: &CargoProduct,
) {
    let Some(component) = world.get::<CargoOrderConsole>(console).cloned() else {
        return;
    };
    let Some(account) = crate::cargo::cargo_account(world, &component.account) else {
        return;
    };
    let time = now(world);
    if time < component.next_print_time {
        return;
    }
    let Some(at) = world.coordinates(console) else {
        return;
    };
    let Ok(slip) = world.spawn_attached(&account.acquisition_slip, at) else {
        return;
    };
    if let Some(mut stored) = world.get_mut::<CargoOrderConsole>(console) {
        stored.next_print_time = time + stored.print_delay;
    }
    world.play_entity(&component.print_sound, console, None);
    let content = loc(
        world,
        "cargo-acquisition-slip-body",
        &[
            ("product", LocArg::from(product.name.clone())),
            ("description", LocArg::from(product.description.clone())),
            ("unit", LocArg::from(f64::from(product.cost))),
            ("amount", LocArg::from(f64::from(message.amount))),
            (
                "cost",
                LocArg::from(f64::from(product.cost * message.amount)),
            ),
            ("orderer", LocArg::from(message.requester.clone())),
            ("reason", LocArg::from(message.reason.clone())),
        ],
    );
    crate::paper::set_content(world, slip, &content);
    world.entity_mut(slip).insert(CargoSlip {
        product: product.id.clone(),
        requester: message.requester.clone(),
        reason: message.reason.clone(),
        order_quantity: message.amount,
        account: component.account.clone(),
    });
}

/// Отменить заказ (`OnRemoveOrderMessage`).
pub fn on_remove_order(world: &mut World, console: Entity, order_id: i32) {
    let Some(component) = world.get::<CargoOrderConsole>(console).cloned() else {
        return;
    };
    if component.mode == CargoOrderConsoleMode::PrintSlip {
        return;
    }
    let station = crate::stations::owning_station(world, console);
    if !on_same_map(world, console, station) {
        return;
    }
    let Some(station) = station else {
        return;
    };
    let Some(primary) = world
        .get::<StationBankAccount>(station)
        .map(|b| b.primary_account.clone())
    else {
        return;
    };
    let target = if component.mode == CargoOrderConsoleMode::SendToPrimary {
        primary
    } else {
        component.account
    };
    if let Some(mut db) = world.get_mut::<StationCargoOrderDatabase>(station)
        && let Some(list) = db.orders.get_mut(&target)
        && let Some(index) = list.iter().position(|o| o.order_id == order_id)
    {
        list.remove(index);
    }
    update_orders(world, station);
}

/// Одобрить заказ (`OnApproveOrderMessage`).
pub fn on_approve_order(world: &mut World, console: Entity, actor: Entity, order_id: i32) {
    let Some(component) = world.get::<CargoOrderConsole>(console).cloned() else {
        return;
    };
    if component.mode != CargoOrderConsoleMode::DirectOrder {
        return;
    }
    if !crate::access::is_allowed(world, actor, console) {
        popup_cursor(world, actor, "cargo-console-order-not-allowed", &[]);
        play_deny(world, console);
        return;
    }
    let station = crate::stations::owning_station(world, console);
    let station = match station {
        Some(station)
            if on_same_map(world, console, Some(station))
                && world.get::<StationBankAccount>(station).is_some()
                && world.get::<StationCargoOrderDatabase>(station).is_some() =>
        {
            station
        }
        _ => {
            popup_cursor(world, actor, "cargo-console-station-not-found", &[]);
            play_deny(world, console);
            return;
        }
    };
    // Заказ мог уже уйти или быть одобрен.
    let Some(mut order) = world
        .get::<StationCargoOrderDatabase>(station)
        .and_then(|db| db.orders.get(&component.account))
        .and_then(|list| {
            list.iter()
                .find(|o| o.order_id == order_id && !o.approved)
                .cloned()
        })
    else {
        return;
    };
    let Some(account) = crate::cargo::cargo_account(world, &order.account) else {
        return;
    };
    let Some(product) = cargo_product(world, &order.product) else {
        popup_cursor(world, actor, "cargo-console-invalid-product", &[]);
        play_deny(world, console);
        return;
    };
    let amount = outstanding_order_count(world, station, &order.account);
    let capacity = world
        .get::<StationCargoOrderDatabase>(station)
        .map_or(0, |d| d.capacity);
    if amount >= capacity {
        popup_cursor(world, actor, "cargo-console-too-many", &[]);
        play_deny(world, console);
        return;
    }
    let capped = (capacity - amount).min(order.order_quantity);
    if capped != order.order_quantity {
        // Как в SS14: урезанное количество остаётся в заказе, даже если дальше отказ.
        order.order_quantity = capped;
        if let Some(mut db) = world.get_mut::<StationCargoOrderDatabase>(station)
            && let Some(stored) = db
                .orders
                .get_mut(&component.account)
                .and_then(|list| list.iter_mut().find(|o| o.order_id == order_id))
        {
            stored.order_quantity = capped;
        }
        popup_cursor(world, actor, "cargo-console-snip-snip", &[]);
        play_deny(world, console);
    }
    let cost = product.cost * order.order_quantity;
    let account_balance = balance(world, station, &order.account);
    if cost > account_balance {
        popup_cursor(
            world,
            actor,
            "cargo-console-insufficient-funds",
            &[("cost", LocArg::from(f64::from(cost)))],
        );
        play_deny(world, console);
        return;
    }
    if !check_flag(world, console, EmagType::INTERACTION) {
        order.approver = crate::access::identity_short_info(world, actor);
    }
    order.approving_console = Some(console);
    order.approved = true;
    let mut event = FulfillCargoOrder {
        station,
        order: order.clone(),
        fulfillment_entity: None,
        handled: false,
    };
    world.raise_broadcast(&mut event);
    if event.handled {
        order = event.order.clone();
    } else {
        match try_fulfill_order(world, station, &mut order) {
            Some(destination) => event.fulfillment_entity = Some(destination),
            None => {
                popup_cursor(world, actor, "cargo-console-unfulfilled", &[]);
                play_deny(world, console);
                return;
            }
        }
    }
    let destination = event.fulfillment_entity.unwrap_or(station);
    world.play_entity(&SoundSpecifier::path(APPROVE_SOUND), console, None);
    let message = loc(
        world,
        "cargo-console-unlock-approved-order-broadcast",
        &[
            ("productName", LocArg::from(product.name.clone())),
            ("orderAmount", LocArg::from(f64::from(order.order_quantity))),
            (
                "approver",
                LocArg::from(order.approver.clone().unwrap_or_default()),
            ),
            ("cost", LocArg::from(f64::from(cost))),
        ],
    );
    crate::radio::send_radio_message(
        world,
        console,
        &message,
        &account.radio_channel,
        console,
        false,
    );
    if account.radio_channel != BASE_ANNOUNCEMENT_CHANNEL {
        crate::radio::send_radio_message(
            world,
            console,
            &message,
            BASE_ANNOUNCEMENT_CHANNEL,
            console,
            false,
        );
    }
    let destination_name = LocArg::from(world.entity_name(destination));
    popup_cursor(
        world,
        actor,
        "cargo-console-trade-station",
        &[("destination", destination_name)],
    );
    let text = format!(
        "{} approved order [orderId:{}, quantity:{}, product:{}, requester:{}, reason:{}] on account {} with balance at {account_balance}",
        world.entity_name(actor),
        order.order_id,
        order.order_quantity,
        order.product,
        order.requester,
        order.reason,
        order.account
    );
    log(world, &text);
    if let Some(mut db) = world.get_mut::<StationCargoOrderDatabase>(station)
        && let Some(list) = db.orders.get_mut(&component.account)
    {
        list.retain(|o| o.order_id != order.order_id);
    }
    update_bank_account_single(world, station, -cost, &order.account);
    update_orders(world, station);
}

fn anchored(world: &World, entity: Entity) -> bool {
    world
        .get::<Transform>(entity)
        .is_some_and(Transform::anchored)
}

/// Поддоны грида (`GetCargoPallets`).
pub fn cargo_pallets(world: &mut World, grid: Entity, request: BuySellType) -> Vec<Entity> {
    world
        .query::<(Entity, &CargoPallet, &Transform)>()
        .iter(world)
        .filter(|(_, pallet, transform)| {
            pallet.pallet_type.matches(request)
                && transform.anchored()
                && transform.grid() == Some(grid)
        })
        .map(|(e, _, _)| e)
        .collect()
}

/// Подвижное на клетке поддона.
fn entities_on_pallet(world: &World, pallet: Entity) -> Vec<Entity> {
    let Some(transform) = world.get::<Transform>(pallet) else {
        return Vec::new();
    };
    let Some(grid) = transform.grid() else {
        return Vec::new();
    };
    let cell = TileCoord::containing(transform.local_position(), transform.level());
    let probe = Box2::centered(cell.center(), Vec2::splat(0.98));
    world
        .entities_intersecting(grid, transform.level(), probe)
        .into_iter()
        .filter(|e| *e != pallet)
        .filter(|e| {
            world
                .get::<Physics>(*e)
                .is_none_or(|p| p.body_type != BodyType::Static)
                && !anchored(world, *e)
        })
        .collect()
}

/// Свободные поддоны закупки (`GetFreeCargoPallets`).
pub fn free_cargo_pallets(world: &mut World, grid: Entity) -> Vec<Entity> {
    cargo_pallets(world, grid, BuySellType::Buy)
        .into_iter()
        .filter(|p| {
            entities_on_pallet(world, *p).iter().all(|e| {
                world
                    .get::<Physics>(*e)
                    .is_none_or(|b| b.body_type != BodyType::Dynamic)
            })
        })
        .collect()
}

/// Торговые станции среди гридов станции (`GetTradeStations`).
fn trade_stations(world: &World, station: Entity) -> Vec<Entity> {
    world
        .get::<crate::stations::StationData>(station)
        .map(|d| {
            d.grids
                .iter()
                .copied()
                .filter(|g| world.get::<TradeStation>(*g).is_some())
                .collect()
        })
        .unwrap_or_default()
}

/// Выдать на поддоны торговой станции (`TryFulfillOrder`); куда — если удалось.
fn try_fulfill_order(
    world: &mut World,
    station: Entity,
    order: &mut CargoOrderData,
) -> Option<Entity> {
    let printer = world
        .get::<StationCargoOrderDatabase>(station)
        .map_or_else(invoice, |d| d.printer_output.clone());
    let mut destination = None;
    for trade in trade_stations(world, station) {
        let mut pads = free_cargo_pallets(world, trade);
        if (pads.len() as i32) < order.order_quantity {
            continue;
        }
        crate::random::random(world).shuffle(&mut pads);
        for pad in pads {
            let Some(at) = world.coordinates(pad) else {
                continue;
            };
            if !fulfill_order(world, order, at, &printer) {
                continue;
            }
            destination = Some(trade);
            order.num_dispatched += 1;
            if order.order_quantity <= order.num_dispatched {
                break;
            }
        }
        if destination.is_some() {
            break;
        }
    }
    destination
}

/// Выдать товар с накладной (`FulfillOrder`).
pub fn fulfill_order(
    world: &mut World,
    order: &CargoOrderData,
    at: EntityCoordinates,
    paper: &str,
) -> bool {
    let Some(product) = cargo_product(world, &order.product) else {
        return false;
    };
    let Ok(mut item) = world.spawn_attached(&product.product, at) else {
        return false;
    };
    if anchored(world, item) {
        world.unanchor(item);
    }
    if let Some((crate_proto, container_id)) = &product.container
        && let Some(item_at) = world.coordinates(item)
        && let Ok(crate_entity) = world.spawn_attached(crate_proto, item_at)
    {
        if world
            .insert_into_container(item, crate_entity, container_id)
            .is_ok()
        {
            item = crate_entity;
        } else {
            world.queue_delete(crate_entity);
        }
    }
    let Ok(printed) = world.spawn_attached(paper, at) else {
        return true;
    };
    if world.get::<crate::paper::Paper>(printed).is_none() {
        return true;
    }
    let name = loc(
        world,
        "cargo-console-paper-print-name",
        &[("orderNumber", LocArg::from(f64::from(order.order_id)))],
    );
    if let Some(mut meta) = world.get_mut::<MetaData>(printed) {
        meta.name = Some(name);
    }
    let account = crate::cargo::cargo_account(world, &order.account).unwrap_or_default();
    let reason = if order.reason.trim().is_empty() {
        loc(world, "cargo-console-paper-reason-default", &[])
    } else {
        order.reason.clone()
    };
    let approver = match order.approver.as_deref() {
        Some(a) if !a.trim().is_empty() => a.to_owned(),
        _ => loc(world, "cargo-console-paper-approver-default", &[]),
    };
    let account_name = loc(world, &account.name, &[]);
    let account_code = loc(world, &account.code, &[]);
    let content = loc(
        world,
        "cargo-console-paper-print-text",
        &[
            ("orderNumber", LocArg::from(f64::from(order.order_id))),
            ("itemName", LocArg::from(product.name.clone())),
            (
                "orderQuantity",
                LocArg::from(f64::from(order.order_quantity)),
            ),
            ("requester", LocArg::from(order.requester.clone())),
            ("reason", LocArg::from(reason)),
            ("account", LocArg::from(account_name)),
            ("accountcode", LocArg::from(account_code)),
            ("approver", LocArg::from(approver)),
        ],
    );
    crate::paper::set_content(world, printed, &content);
    // Накладная — под этикетку ящика.
    let slot = crate::labels::PAPER_LABEL_SLOT;
    if world.get::<crate::labels::PaperLabel>(item).is_some()
        && crate::item_slots::can_insert(world, item, slot, printed, false, None)
    {
        crate::item_slots::insert(world, item, slot, printed);
    }
    true
}

/// Деньги или накладная в консоль (`OnInteractUsing`).
fn on_interact_using(world: &mut World, console: Entity, event: &mut InteractUsing) {
    let used = event.used;
    if world.get::<Cash>(used).is_some() {
        let price = crate::pricing::get_price(world, used, true);
        if price == 0.0 {
            return;
        }
        let Some(station) = crate::stations::owning_station(world, used) else {
            return;
        };
        if world.get::<StationBankAccount>(station).is_none() {
            return;
        }
        let Some(account) = world
            .get::<CargoOrderConsole>(console)
            .map(|c| c.account.clone())
        else {
            return;
        };
        world.play_entity(&SoundSpecifier::path(APPROVE_SOUND), console, None);
        update_bank_account_single(world, station, price as i32, &account);
        world.queue_delete(used);
        event.handled = true;
        return;
    }
    let Some(slip) = world.get::<CargoSlip>(used).cloned() else {
        return;
    };
    let Some(component) = world.get::<CargoOrderConsole>(console).cloned() else {
        return;
    };
    if component.mode != CargoOrderConsoleMode::DirectOrder || slip.order_quantity <= 0 {
        return;
    }
    let station = crate::stations::owning_station(world, console);
    if !on_same_map(world, console, station) {
        return;
    }
    let Some(station) = station else {
        return;
    };
    if world.get::<StationCargoOrderDatabase>(station).is_none() {
        return;
    }
    let Some(product) = cargo_product(world, &slip.product) else {
        eprintln!("накладная на несуществующий товар {}", slip.product);
        return;
    };
    if !component.allowed_groups.contains(&product.group) {
        return;
    }
    let id = next_order_id(world, station);
    let data = CargoOrderData {
        order_id: id,
        product: product.id,
        order_quantity: slip.order_quantity,
        num_dispatched: 0,
        requester: slip.requester,
        reason: slip.reason,
        approved: false,
        approving_console: None,
        approver: None,
        account: slip.account,
    };
    let text = format!(
        "{} inserted order slip [orderId:{id}, quantity:{}, product:{}, requester:{}, reason:{}]",
        world.entity_name(event.user),
        data.order_quantity,
        data.product,
        data.requester,
        data.reason
    );
    add_order(world, station, &component.account, data);
    world.play_entity(&component.scan_sound, console, None);
    log(world, &text);
    world.queue_delete(used);
    event.handled = true;
}

/// Снять или перевести деньги (`OnWithdrawFunds`).
pub fn on_withdraw_funds(
    world: &mut World,
    console: Entity,
    actor: Entity,
    message: &CargoConsoleWithdrawFunds,
) {
    let Some(component) = world.get::<CargoOrderConsole>(console).cloned() else {
        return;
    };
    let Some(station) = crate::stations::owning_station(world, console) else {
        return;
    };
    if world.get::<StationBankAccount>(station).is_none() {
        return;
    }
    let limit = f64::from(balance(world, station, &component.account))
        * f64::from(component.transfer_limit());
    if message.account.as_deref() == Some(component.account.as_str())
        || message.amount <= 0
        || f64::from(message.amount) > limit
    {
        return;
    }
    let time = now(world);
    if time < component.next_account_action_time {
        return;
    }
    if !crate::access::is_allowed(world, actor, console) {
        popup_cursor(world, actor, "cargo-console-order-not-allowed", &[]);
        play_deny(world, console);
        return;
    }
    if let Some(mut stored) = world.get_mut::<CargoOrderConsole>(console) {
        stored.next_account_action_time = time + component.account_action_delay();
    }
    update_bank_account_single(world, station, -message.amount, &component.account);
    world.play_entity(&SoundSpecifier::path(APPROVE_SOUND), console, None);
    let ours = crate::cargo::cargo_account(world, &component.account).unwrap_or_default();
    let name = crate::access::identity_short_info(world, actor)
        .unwrap_or_else(|| loc(world, "cargo-console-fund-transfer-user-unknown", &[]));
    let (name1, code1) = (loc(world, &ours.name, &[]), loc(world, &ours.code, &[]));
    // Взломанная консоль переводит молча.
    let silent = check_flag(world, console, EmagType::INTERACTION);
    match &message.account {
        None => {
            if let Some(at) = world.coordinates(console) {
                spawn_cash(world, &component.cash_type, message.amount, at);
            }
            let text = loc(
                world,
                "cargo-console-fund-withdraw-broadcast",
                &[
                    ("name", LocArg::from(name)),
                    ("amount", LocArg::from(f64::from(message.amount))),
                    ("name1", LocArg::from(name1)),
                    ("code1", LocArg::from(code1)),
                ],
            );
            if !silent {
                crate::radio::send_radio_message(
                    world,
                    console,
                    &text,
                    &ours.radio_channel,
                    console,
                    false,
                );
            }
        }
        Some(other) => {
            let theirs = crate::cargo::cargo_account(world, other).unwrap_or_default();
            update_bank_account_single(world, station, message.amount, other);
            let text = loc(
                world,
                "cargo-console-fund-transfer-broadcast",
                &[
                    ("name", LocArg::from(name)),
                    ("amount", LocArg::from(f64::from(message.amount))),
                    ("name1", LocArg::from(name1)),
                    ("code1", LocArg::from(code1)),
                    ("name2", LocArg::from(loc(world, &theirs.name, &[]))),
                    ("code2", LocArg::from(loc(world, &theirs.code, &[]))),
                ],
            );
            if !silent {
                crate::radio::send_radio_message(
                    world,
                    console,
                    &text,
                    &ours.radio_channel,
                    console,
                    false,
                );
                crate::radio::send_radio_message(
                    world,
                    console,
                    &text,
                    &theirs.radio_channel,
                    console,
                    false,
                );
            }
        }
    }
    update_orders(world, station);
}

/// Деньги стопками (`StackSystem.SpawnAtPosition`): по наибольшему размеру стопки.
pub fn spawn_cash(world: &mut World, stack_type: &str, amount: i32, at: EntityCoordinates) {
    let Some(node) = world
        .get_resource::<Prototypes>()
        .and_then(|p| p.resolved_node("stack", stack_type))
        .cloned()
    else {
        return;
    };
    let Some(spawn) = node
        .get("spawn")
        .and_then(DataNode::as_str)
        .map(str::to_owned)
    else {
        return;
    };
    let max = node
        .get("maxCount")
        .and_then(DataNode::as_str)
        .and_then(|v| v.parse::<i32>().ok())
        .unwrap_or(i32::MAX)
        .max(1);
    let mut left = amount;
    while left > 0 {
        let count = left.min(max);
        left -= count;
        if let Ok(stack) = world.spawn_attached(&spawn, at) {
            crate::stack::StackWorldExt::set_stack_count(world, stack, count);
        }
    }
}

/// Снять лимит (`OnToggleLimit`): нужен доступ из списка.
pub fn on_toggle_limit(world: &mut World, console: Entity, actor: Entity) {
    let Some(component) = world.get::<CargoOrderConsole>(console).cloned() else {
        return;
    };
    let tags = crate::access::access_tags(world, actor);
    if !tags
        .iter()
        .any(|t| component.remove_limit_access.contains(t))
    {
        popup_cursor(world, actor, "cargo-console-order-not-allowed", &[]);
        play_deny(world, console);
        return;
    }
    world.play_entity(&component.toggle_limit_sound, console, None);
    if let Some(mut stored) = world.get_mut::<CargoOrderConsole>(console) {
        stored.transfer_unbounded = !stored.transfer_unbounded;
    }
    update_order_state(world, console);
}

/// Можно ли продать (`CanSell`): ни мобов, ни запрещённого внутри; сданное по выполненной
/// награде не проверяется.
pub fn can_sell(world: &World, entity: Entity) -> bool {
    if world
        .get::<crate::mobs::MobStateComponent>(entity)
        .is_some()
        || world.get::<CargoSellBlacklist>(entity).is_some()
    {
        return false;
    }
    let children: Vec<Entity> = world
        .get::<bevy_ecs::hierarchy::Children>(entity)
        .map(|c| c.iter().copied().collect())
        .unwrap_or_default();
    let (complete, bounty_entities) = crate::cargo_bounty::is_bounty_complete(world, entity);
    children
        .into_iter()
        .filter(|child| !(complete && bounty_entities.contains(child)))
        .all(|child| can_sell(world, child))
}

/// Товары на поддонах продажи (`GetPalletGoods`): цена больше нуля.
pub fn pallet_goods(world: &mut World, grid: Entity) -> Vec<(Entity, Option<String>, f64)> {
    let mut entities: Vec<Entity> = Vec::new();
    for pallet in cargo_pallets(world, grid, BuySellType::Sell) {
        for entity in entities_on_pallet(world, pallet) {
            if !entities.contains(&entity) {
                entities.push(entity);
            }
        }
    }
    let mut goods = Vec::new();
    for entity in entities {
        if anchored(world, entity) || !can_sell(world, entity) {
            continue;
        }
        let price = crate::pricing::get_price(world, entity, true);
        if price == 0.0 {
            continue;
        }
        let override_account = world
            .get::<OverrideSell>(entity)
            .map(|o| o.override_account.clone());
        goods.push((entity, override_account, price));
    }
    goods
}

/// Продать (`SellGoods`): по долям станции, запертое — отделу и основному счёту.
pub fn sell_goods(
    world: &mut World,
    station: Entity,
    goods: &[(Entity, Option<String>, f64)],
) -> bool {
    if goods.is_empty() {
        return false;
    }
    let Some(bank) = world.get::<StationBankAccount>(station).cloned() else {
        return false;
    };
    let mut event = EntitySold {
        sold: goods.iter().map(|(e, _, _)| *e).collect(),
        station,
    };
    world.raise_broadcast(&mut event);
    let lockbox = world.cvar(&crate::cargo::LOCKBOX_CUT_ENABLED);
    let base = crate::cargo::create_account_distribution(&bank);
    for (entity, override_account, price) in goods {
        let distribution = match override_account {
            Some(account) => {
                let cut = if lockbox {
                    bank.lockbox_cut
                } else {
                    bank.primary_cut
                };
                BTreeMap::from([
                    (account.clone(), cut),
                    (bank.primary_account.clone(), 1.0 - cut),
                ])
            }
            None => base.clone(),
        };
        update_bank_account(
            world,
            station,
            price.round_ties_even() as i32,
            &distribution,
        );
        world.delete_entity(*entity);
    }
    true
}

use astrocore_console::ConfigWorldExt;

/// Окно продажи (`UpdatePalletConsoleInterface`).
fn update_pallet_console(world: &mut World, console: Entity) {
    let Some(grid) = world.get::<Transform>(console).and_then(Transform::grid) else {
        world.set_ui_state(
            console,
            SALE_UI_KEY,
            &CargoPalletConsoleInterfaceState::default(),
        );
        return;
    };
    let goods = pallet_goods(world, grid);
    let total: f64 = goods.iter().map(|(_, _, p)| p).sum();
    let state = CargoPalletConsoleInterfaceState {
        appraisal: total as i32,
        count: goods.len() as i32,
        enabled: true,
    };
    world.set_ui_state(console, SALE_UI_KEY, &state);
}

fn on_pallet_sale(world: &mut World, console: Entity) {
    let Some(station) = crate::stations::owning_station(world, console) else {
        return;
    };
    if world.get::<StationBankAccount>(station).is_none() {
        return;
    }
    let Some(grid) = world.get::<Transform>(console).and_then(Transform::grid) else {
        world.set_ui_state(
            console,
            SALE_UI_KEY,
            &CargoPalletConsoleInterfaceState::default(),
        );
        return;
    };
    let goods = pallet_goods(world, grid);
    if !sell_goods(world, station, &goods) {
        return;
    }
    world.play_entity(&SoundSpecifier::path(APPROVE_SOUND), console, None);
    update_pallet_console(world, console);
}

/// Телепад вкл/выкл (`SetEnabled`).
fn set_telepad_enabled(world: &mut World, pad: Entity) {
    if world.get::<crate::power::ApcPowerReceiver>(pad).is_none() {
        return;
    }
    let disabled = !crate::power::is_powered(world, pad) || !anchored(world, pad);
    let time = now(world);
    let state = {
        let Some(mut telepad) = world.get_mut::<CargoTelepad>(pad) else {
            return;
        };
        if disabled {
            telepad.current_state = CargoTelepadState::Unpowered;
        } else if telepad.current_state == CargoTelepadState::Unpowered {
            telepad.next_teleport = time + telepad.delay;
            telepad.current_state = CargoTelepadState::Idle;
        }
        telepad.current_state
    };
    world.set_appearance(pad, TELEPAD_VISUALS, telepad_state_name(state));
}

fn telepad_state_name(state: CargoTelepadState) -> &'static str {
    match state {
        CargoTelepadState::Unpowered => "Unpowered",
        CargoTelepadState::Idle => "Idle",
        CargoTelepadState::Teleporting => "Teleporting",
    }
}

use astrocore_net::AppearanceWorldExt;

/// Заказ — на телепад, связанный с консолью (`OnTelepadFulfillCargoOrder`).
fn on_telepad_fulfill(world: &mut World, event: &mut FulfillCargoOrder) {
    let pads: Vec<Entity> = world
        .query_filtered::<Entity, bevy_ecs::query::With<CargoTelepad>>()
        .iter(world)
        .collect();
    let time = now(world);
    for pad in pads {
        let Some(telepad) = world.get::<CargoTelepad>(pad).cloned() else {
            continue;
        };
        let linked = event.order.approving_console.is_some_and(|console| {
            world
                .get::<crate::device_linking::DeviceLinkSink>(pad)
                .is_some_and(|s| s.linked_sources.contains(&console))
        });
        if telepad.current_state != CargoTelepadState::Idle
            || !crate::power::is_powered(world, pad)
            || crate::stations::owning_station(world, pad) != Some(event.station)
            || !linked
        {
            continue;
        }
        if let Some(mut stored) = world.get_mut::<CargoTelepad>(pad) {
            stored.next_teleport = time + stored.delay;
            stored.current_orders.push(event.order.clone());
        }
        event.handled = true;
        event.fulfillment_entity = Some(pad);
        return;
    }
}

/// Телепад удалён с заказами (`OnShutdown`): заказы — на торговую станцию.
fn on_telepad_shutdown(world: &mut World, pad: Entity) {
    let Some(orders) = world
        .get::<CargoTelepad>(pad)
        .map(|t| t.current_orders.clone())
    else {
        return;
    };
    let stations = crate::stations::stations(world);
    if orders.is_empty() || stations.is_empty() {
        return;
    }
    let station = match crate::stations::owning_station(world, pad) {
        Some(station) => station,
        None => {
            let with_orders: Vec<Entity> = stations
                .into_iter()
                .filter(|s| world.get::<StationCargoOrderDatabase>(*s).is_some())
                .collect();
            if with_orders.is_empty() {
                return;
            }
            let index = crate::random::random(world).range(0, with_orders.len() as i32) as usize;
            with_orders[index]
        }
    };
    if world.get::<StationCargoOrderDatabase>(station).is_none()
        || world.get::<crate::stations::StationData>(station).is_none()
    {
        return;
    }
    for mut order in orders {
        try_fulfill_order(world, station, &mut order);
    }
}

/// Телепады (`UpdateTelepad`): раз в задержку — один товар заказа.
fn update_telepads(world: &mut World) {
    let time = now(world);
    let pads: Vec<Entity> = world
        .query_filtered::<Entity, bevy_ecs::query::With<CargoTelepad>>()
        .iter(world)
        .collect();
    for pad in pads {
        let Some(telepad) = world.get::<CargoTelepad>(pad).cloned() else {
            continue;
        };
        if telepad.current_state == CargoTelepadState::Unpowered {
            continue;
        }
        if time < telepad.next_teleport {
            if let Some(mut stored) = world.get_mut::<CargoTelepad>(pad) {
                stored.current_state = CargoTelepadState::Idle;
            }
            world.set_appearance(pad, TELEPAD_VISUALS, "Idle");
            continue;
        }
        if let Some(mut stored) = world.get_mut::<CargoTelepad>(pad) {
            stored.next_teleport = time + stored.delay;
        }
        let Some(mut current) = telepad.current_orders.first().cloned() else {
            continue;
        };
        if current.num_dispatched >= current.order_quantity {
            if let Some(mut stored) = world.get_mut::<CargoTelepad>(pad) {
                stored.current_orders.remove(0);
            }
            continue;
        }
        let Some(at) = world.coordinates(pad) else {
            continue;
        };
        if !fulfill_order(world, &current, at, &telepad.printer_output) {
            continue;
        }
        current.num_dispatched += 1;
        if let Some(mut stored) = world.get_mut::<CargoTelepad>(pad) {
            if current.num_dispatched >= current.order_quantity {
                stored.current_orders.remove(0);
            } else {
                stored.current_orders[0] = current;
            }
            stored.current_state = CargoTelepadState::Teleporting;
        }
        let mut params = telepad.teleport_sound.params();
        params.volume += -8.0;
        world.play_entity(
            &telepad.teleport_sound.clone().with_params(params),
            pad,
            None,
        );
        if let Some(station) = crate::stations::owning_station(world, pad) {
            update_orders(world, station);
        }
        world.set_appearance(pad, TELEPAD_VISUALS, "Teleporting");
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<CargoOrderConsole>();
    world.register_data_component::<StationCargoOrderDatabase>();
    world.register_data_component::<CargoSlip>();
    world.register_data_component::<CargoPallet>();
    world.register_data_component::<CargoPalletConsole>();
    world.register_data_component::<TradeStation>();
    world.register_data_component::<Cash>();
    world.register_data_component::<CargoSellBlacklist>();
    world.register_data_component::<OverrideSell>();
    world.register_data_component::<CargoTelepad>();
    world.register_ui_message::<CargoConsoleAddOrder>();
    world.register_ui_message::<CargoConsoleRemoveOrder>();
    world.register_ui_message::<CargoConsoleApproveOrder>();
    world.register_ui_message::<CargoConsoleWithdrawFunds>();
    world.register_ui_message::<CargoConsoleToggleLimit>();
    world.register_ui_message::<CargoPalletSell>();
    world.register_ui_message::<CargoPalletAppraise>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<CargoOrderConsole, BoundUiOpened>(|world, console, _| {
        update_order_state(world, console);
    });
    // Разбитая торговая станция — всё ещё торговая станция (`OnTradeSplit`).
    world.subscribe::<TradeStation, astrocore_physics::GridSplit>(|world, _, event| {
        for grid in event.new_grids.clone() {
            if world.get::<TradeStation>(grid).is_none() {
                world.entity_mut(grid).insert(TradeStation::default());
            }
        }
    });
    world.subscribe::<CargoOrderConsole, GotEmagged>(|world, console, event| {
        if interaction_applies(world, console, event) {
            event.handled = true;
        }
    });
    world.subscribe::<CargoOrderConsole, InteractUsing>(on_interact_using);
    world.subscribe::<CargoOrderConsole, BoundUiMessage<CargoConsoleAddOrder>>(
        |world, console, event| {
            let message = event.message.clone();
            on_add_order(world, console, event.actor, &message);
        },
    );
    world.subscribe::<CargoOrderConsole, BoundUiMessage<CargoConsoleRemoveOrder>>(
        |world, console, event| {
            on_remove_order(world, console, event.message.order_id);
        },
    );
    world.subscribe::<CargoOrderConsole, BoundUiMessage<CargoConsoleApproveOrder>>(
        |world, console, event| {
            on_approve_order(world, console, event.actor, event.message.order_id);
        },
    );
    world.subscribe::<CargoOrderConsole, BoundUiMessage<CargoConsoleWithdrawFunds>>(
        |world, console, event| {
            let message = event.message.clone();
            on_withdraw_funds(world, console, event.actor, &message);
        },
    );
    world.subscribe::<CargoOrderConsole, BoundUiMessage<CargoConsoleToggleLimit>>(
        |world, console, event| {
            on_toggle_limit(world, console, event.actor);
        },
    );
    world.subscribe::<crate::cargo::StationBankAccount, crate::cargo::BankBalanceUpdated>(
        |world, station, _| {
            update_orders(world, station);
        },
    );
    world.subscribe::<CargoPalletConsole, BoundUiOpened>(|world, console, _| {
        update_pallet_console(world, console);
    });
    world.subscribe::<CargoPalletConsole, BoundUiMessage<CargoPalletAppraise>>(
        |world, console, _| {
            update_pallet_console(world, console);
        },
    );
    world.subscribe::<CargoPalletConsole, BoundUiMessage<CargoPalletSell>>(|world, console, _| {
        on_pallet_sale(world, console);
    });
    world.subscribe::<CargoTelepad, astrocore_ecs::ComponentInit>(|world, pad, _| {
        let port = world
            .get::<CargoTelepad>(pad)
            .map(|t| t.receiver_port.clone())
            .unwrap_or_default();
        crate::device_linking::ensure_sink_ports(world, pad, &[port.as_str()]);
    });
    world.subscribe::<CargoTelepad, crate::power::PowerChanged>(|world, pad, _| {
        set_telepad_enabled(world, pad)
    });
    world.subscribe::<CargoTelepad, astrocore_map::AnchorStateChanged>(|world, pad, _| {
        set_telepad_enabled(world, pad)
    });
    world.subscribe::<CargoTelepad, astrocore_ecs::ComponentShutdown>(|world, pad, _| {
        on_telepad_shutdown(world, pad)
    });
    world.subscribe_broadcast::<FulfillCargoOrder>(on_telepad_fulfill);
    world.add_game_systems(Update, update_telepads);
}

#[cfg(test)]
mod tests;
