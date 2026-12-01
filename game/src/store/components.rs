//! Компоненты, события и сообщения окна магазина. Образец — `StoreComponent`,
//! `CurrencyComponent`, `RemoteStoreComponent`, `StoreRefundComponent`,
//! `StoreCurrencyGeneratorComponent`, `StoreDiscountComponent`, `StoreUi`,
//! `GetStoreEvent`, `CurrencyInsertAttemptEvent`, `StoreBuyFinishedEvent`,
//! `StoreInitializedEvent` SS14 @ 2f4a2aad.
//!
//! Как в SS14: баланс и потраченное — по валютам; каталог товаров с поправками цены
//! хранится на магазине. Отличие: события покупки и создания магазина несут
//! идентификаторы товаров, а скидки меняют товары в каталоге магазина по ним (в SS14 —
//! ссылки на те же объекты).

use astrocore_audio::SoundSpecifier;
use astrocore_map::MapId;
use astrocore_net::NetEntity;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use serde::{Deserialize, Serialize};

use super::data::{Currencies, Listing};
use crate::fixed_point::FixedPoint2;
use crate::whitelist::EntityWhitelist;

/// Ключ окна магазина (`StoreUiKey.Key`).
pub const STORE_UI_KEY: &str = "enum.StoreUiKey.Key";
/// Вид окна на клиенте.
pub const STORE_UI_KIND: &str = "StoreBoundUserInterface";

fn default_name() -> String {
    "store-ui-default-title".into()
}
fn yes() -> bool {
    true
}
fn kaching() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Effects/kaching.ogg")
}

/// Магазин (`StoreComponent`).
#[derive(Component, Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Store {
    #[serde(default = "default_name")]
    pub name: String,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub balance: Currencies,
    #[serde(default)]
    pub currency_whitelist: Vec<String>,
    /// Ожидаемые фракции покупателя: иначе запись в журнале строже.
    #[serde(default)]
    pub expected_faction: Option<Vec<String>>,
    #[serde(skip)]
    pub account_owner: Option<Entity>,
    #[serde(skip)]
    pub full_listings_catalog: Vec<Listing>,
    #[serde(skip)]
    pub last_available_listings: Vec<Listing>,
    #[serde(skip)]
    pub bought_entities: Vec<Entity>,
    #[serde(default)]
    pub balance_spent: Currencies,
    #[serde(default)]
    pub refund_allowed: bool,
    #[serde(default)]
    pub owner_only: bool,
    #[serde(skip)]
    pub starting_map: Option<MapId>,
    #[serde(default = "yes")]
    pub input_validation: bool,
    #[serde(default = "kaching")]
    pub buy_success_sound: SoundSpecifier,
}

impl Default for Store {
    fn default() -> Self {
        Self {
            name: default_name(),
            categories: Vec::new(),
            balance: Currencies::new(),
            currency_whitelist: Vec::new(),
            expected_faction: None,
            account_owner: None,
            full_listings_catalog: Vec::new(),
            last_available_listings: Vec::new(),
            bought_entities: Vec::new(),
            balance_spent: Currencies::new(),
            refund_allowed: false,
            owner_only: false,
            starting_map: None,
            input_validation: true,
            buy_success_sound: kaching(),
        }
    }
}

/// Валюта: цена за штуку стопки (`CurrencyComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Currency {
    pub price: Currencies,
}

/// Доступ к магазину на другой сущности (`RemoteStoreComponent`): КПК с аплинком.
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RemoteStore {
    #[serde(skip)]
    pub store: Option<Entity>,
}

fn refund_time() -> f64 {
    300.0
}

/// Купленное в магазине (`StoreRefundComponent`): время покупки для возврата.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreRefund {
    #[serde(skip)]
    pub store_entity: Option<Entity>,
    /// Время покупки, секунды.
    #[serde(skip)]
    pub bought_time: Option<f64>,
    /// Сколько секунд после покупки возврат ещё возможен.
    #[serde(default = "refund_time")]
    pub disable_time: f64,
}

impl Default for StoreRefund {
    fn default() -> Self {
        Self {
            store_entity: None,
            bought_time: None,
            disable_time: refund_time(),
        }
    }
}

fn telecrystal() -> String {
    "Telecrystal".into()
}
fn five() -> FixedPoint2 {
    FixedPoint2::new(5)
}
fn one() -> FixedPoint2 {
    FixedPoint2::new(1)
}
fn two_minutes() -> f64 {
    120.0
}
fn empty_popup() -> String {
    "store-generator-collect-empty-popup".into()
}
fn collect_popup() -> String {
    "store-generator-collect-popup".into()
}

/// Копилка валюты, которую забирают в магазин (`StoreCurrencyGeneratorComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreCurrencyGenerator {
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default = "telecrystal")]
    pub currency: String,
    #[serde(default)]
    pub amount: FixedPoint2,
    #[serde(default = "five")]
    pub max_amount: FixedPoint2,
    #[serde(default = "one")]
    pub generated_amount: FixedPoint2,
    #[serde(default)]
    pub whitelist: Option<EntityWhitelist>,
    #[serde(default)]
    pub blacklist: Option<EntityWhitelist>,
    /// Секунды между прибавками.
    #[serde(default = "two_minutes")]
    pub generation_delay: f64,
    /// Время следующей прибавки, секунды.
    #[serde(skip)]
    pub next_generation_time: f64,
    #[serde(default)]
    pub store_examinable: bool,
    #[serde(default)]
    pub collect_sound: Option<SoundSpecifier>,
    #[serde(default = "empty_popup")]
    pub empty_popup: String,
    #[serde(default = "collect_popup")]
    pub collect_popup: String,
}

/// Скидка на товар (`StoreDiscountData`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoreDiscountData {
    pub listing_id: String,
    pub count: i32,
    pub discount_category: String,
    pub discount_amount_by_currency: Currencies,
}

/// Скидки магазина (`StoreDiscountComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StoreDiscount {
    pub discounts: Vec<StoreDiscountData>,
}

/// Найти магазин сущности (`GetStoreEvent`). На сущности.
#[derive(Debug, Clone, Copy, Default)]
pub struct GetStore {
    pub store: Option<Entity>,
}

/// Можно ли вложить валюту (`CurrencyInsertAttemptEvent`). На цели.
#[derive(Debug, Clone, Copy)]
pub struct CurrencyInsertAttempt {
    pub user: Entity,
    pub target: Entity,
    pub used: Entity,
    pub store: Entity,
    /// Кого назвать во всплывающем сообщении вместо цели.
    pub target_override: Option<Entity>,
    pub cancelled: bool,
}

/// Магазин появился (`StoreAddedEvent`). На магазине и широковещательно.
#[derive(Debug, Clone, Copy)]
pub struct StoreAdded;

/// Магазин убран (`StoreRemovedEvent`). На магазине и широковещательно.
#[derive(Debug, Clone, Copy)]
pub struct StoreRemoved;

/// Купленная сущность удаляется (`RefundEntityDeletedEvent`). На магазине.
#[derive(Debug, Clone, Copy)]
pub struct RefundEntityDeleted {
    pub uid: Entity,
}

/// Покупка завершена (`StoreBuyFinishedEvent`). Широковещательно.
#[derive(Debug, Clone)]
pub struct StoreBuyFinished {
    pub store: Entity,
    pub listing: String,
}

/// Магазин выдан (`StoreInitializedEvent`): товары — доступные покупателю, по порядку
/// каталога. Широковещательно.
#[derive(Debug, Clone)]
pub struct StoreInitialized {
    pub target_user: Entity,
    pub store: Entity,
    pub use_discounts: bool,
    pub listings: Vec<String>,
}

/// Состояние окна (`StoreUpdateState`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StoreUpdateState {
    pub listings: Vec<Listing>,
    pub balance: Currencies,
    pub show_footer: bool,
    pub allow_refund: bool,
}

/// Обновить окно (`StoreRequestUpdateInterfaceMessage`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct StoreRequestUpdateInterfaceMessage;

/// Купить (`StoreBuyListingMessage`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoreBuyListingMessage {
    pub listing: String,
    pub sound_source: Option<NetEntity>,
}

/// Снять валюту наличными (`StoreRequestWithdrawMessage`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoreRequestWithdrawMessage {
    pub currency: String,
    pub amount: i32,
}

/// Вернуть покупки (`StoreRequestRefundMessage`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct StoreRequestRefundMessage;
