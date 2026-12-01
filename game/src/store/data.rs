//! Данные магазина: валюты, категории, категории скидок и товары с поправками цены.
//! Образец — `CurrencyPrototype`, `StoreCategoryPrototype`, `ListingPrototype`
//! (`ListingData`, `ListingDataWithCostModifiers`, `DiscountCategoryPrototype`),
//! `ListingLocalisationHelpers` SS14 @ 2f4a2aad.
//!
//! Как в SS14: цена товара — исходная цена плюс поправки по источникам (скидки), не ниже
//! нуля; поправка с уже известным источником не заменяется; условия и событие товара
//! живут только на сервере. Отличие: товары читаются из узлов прототипов при каждом
//! обновлении каталога, а не из готовых объектов.

use std::collections::BTreeMap;

use astrocore_data::DataNode;
use astrocore_prototypes::Prototypes;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use super::conditions::ListingCondition;
use crate::entity_effects::{field, flag, number, text};
use crate::examine::loc;
use crate::fixed_point::FixedPoint2;

/// Суммы по валютам: валюта → количество.
pub type Currencies = BTreeMap<String, FixedPoint2>;

/// Валюта (`CurrencyPrototype`).
#[derive(Debug, Clone, PartialEq)]
pub struct CurrencyPrototype {
    pub id: String,
    pub display_name: String,
    /// Наличные: номинал → прототип сущности.
    pub cash: Option<Vec<(FixedPoint2, String)>>,
    pub can_withdraw: bool,
}

/// Валюта из прототипов.
pub fn currency_prototype(world: &World, id: &str) -> Option<CurrencyPrototype> {
    let node = world
        .get_resource::<Prototypes>()?
        .resolved_node("currency", id)?;
    let cash = node.get("cash").and_then(DataNode::as_map).map(|map| {
        map.iter()
            .filter_map(|(value, proto)| {
                let value = value.trim().parse::<f32>().ok()?;
                Some((FixedPoint2::from_f32(value), proto.as_str()?.to_owned()))
            })
            .collect()
    });
    Some(CurrencyPrototype {
        id: id.to_owned(),
        display_name: text(node, "displayName").unwrap_or_default(),
        cash,
        can_withdraw: flag(node, "canWithdraw").unwrap_or(true),
    })
}

/// Есть ли валюта в прототипах.
pub fn has_currency(world: &World, id: &str) -> bool {
    world
        .get_resource::<Prototypes>()
        .is_some_and(|p| p.resolved_node("currency", id).is_some())
}

/// Категория магазина (`StoreCategoryPrototype`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreCategory {
    pub id: String,
    pub name: String,
    pub priority: i32,
}

pub fn store_category(world: &World, id: &str) -> Option<StoreCategory> {
    let node = world
        .get_resource::<Prototypes>()?
        .resolved_node("storeCategory", id)?;
    Some(StoreCategory {
        id: id.to_owned(),
        name: text(node, "name").unwrap_or_default(),
        priority: number(node, "priority").map_or(0, |p| p as i32),
    })
}

/// Категория скидок (`DiscountCategoryPrototype`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscountCategory {
    pub id: String,
    pub weight: i32,
    pub max_items: Option<i32>,
}

/// Все категории скидок по порядку идентификаторов.
pub fn discount_categories(world: &World) -> Vec<DiscountCategory> {
    let Some(prototypes) = world.get_resource::<Prototypes>() else {
        return Vec::new();
    };
    let mut ids: Vec<&str> = prototypes.ids("discountCategory").collect();
    ids.sort_unstable();
    ids.into_iter()
        .filter_map(|id| {
            let node = prototypes.resolved_node("discountCategory", id)?;
            Some(DiscountCategory {
                id: id.to_owned(),
                weight: number(node, "weight").map_or(0, |w| w as i32),
                max_items: number(node, "maxItems").map(|m| m as i32),
            })
        })
        .collect()
}

/// Значок товара (`SpriteSpecifier`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ListingIcon {
    Texture(String),
    Rsi { sprite: String, state: String },
    Entity(String),
}

fn parse_icon(node: &DataNode) -> Option<ListingIcon> {
    if let Some(path) = node.as_str() {
        return Some(ListingIcon::Texture(path.to_owned()));
    }
    if let Some(entity) = text(node, "entity") {
        return Some(ListingIcon::Entity(entity));
    }
    Some(ListingIcon::Rsi {
        sprite: text(node, "sprite")?,
        state: text(node, "state")?,
    })
}

/// Товар магазина с поправками цены (`ListingDataWithCostModifiers`). Без условий и
/// события уходит в состояние окна.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Listing {
    pub id: String,
    pub name: Option<String>,
    pub discount_category: Option<String>,
    pub description: Option<String>,
    pub categories: Vec<String>,
    pub original_cost: Currencies,
    #[serde(skip)]
    pub conditions: Option<Vec<ListingCondition>>,
    pub icon: Option<ListingIcon>,
    pub priority: i32,
    pub product_components: Option<String>,
    pub product_entity: Option<String>,
    pub product_action: Option<String>,
    pub product_upgrade_id: Option<String>,
    #[serde(skip)]
    pub product_action_entity: Option<Entity>,
    /// Событие покупки (`ProductEvent`): узел `!type:Имя`.
    #[serde(skip)]
    pub product_event: Option<DataNode>,
    pub raise_product_event_on_user: bool,
    pub purchase_amount: i32,
    /// Задержка до покупки, секунды (`RestockTime`).
    pub restock_time: f64,
    pub discount_down_to: Currencies,
    pub disable_refund: bool,
    pub apply_to_mob: bool,
    /// Поправки цены по источникам в порядке добавления (`CostModifiersBySourceId`).
    pub cost_modifiers: Vec<(String, Currencies)>,
    pub locked: bool,
}

impl Listing {
    /// Товар из прототипа `listing`.
    pub fn from_node(id: &str, node: &DataNode) -> Self {
        let mut categories: Vec<String> = field(node, "categories").unwrap_or_default();
        categories.dedup();
        let conditions = node
            .get("conditions")
            .and_then(DataNode::as_seq)
            .map(|list| {
                list.iter()
                    .filter_map(ListingCondition::parse)
                    .collect::<Vec<_>>()
            });
        Self {
            id: id.to_owned(),
            name: text(node, "name"),
            discount_category: text(node, "discountCategory"),
            description: text(node, "description"),
            categories,
            original_cost: field(node, "cost").unwrap_or_default(),
            conditions,
            icon: node.get("icon").and_then(parse_icon),
            priority: number(node, "priority").map_or(0, |p| p as i32),
            product_components: text(node, "productComponents"),
            product_entity: text(node, "productEntity"),
            product_action: text(node, "productAction"),
            product_upgrade_id: text(node, "productUpgradeId"),
            product_action_entity: None,
            product_event: node.get("productEvent").cloned(),
            raise_product_event_on_user: flag(node, "raiseProductEventOnUser").unwrap_or(false),
            purchase_amount: number(node, "purchaseAmount").map_or(0, |p| p as i32),
            restock_time: number(node, "restockTime").map_or(0.0, f64::from),
            discount_down_to: field(node, "discountDownTo").unwrap_or_default(),
            disable_refund: flag(node, "disableRefund").unwrap_or(false),
            apply_to_mob: flag(node, "applyToMob").unwrap_or(false),
            cost_modifiers: Vec::new(),
            locked: false,
        }
    }

    /// Есть ли поправки цены (`IsCostModified`).
    pub fn is_cost_modified(&self) -> bool {
        !self.cost_modifiers.is_empty()
    }

    /// Цена с поправками (`Cost`): не ниже нуля после каждой поправки.
    pub fn cost(&self) -> Currencies {
        let mut cost = self.original_cost.clone();
        for (_, modifier) in &self.cost_modifiers {
            for (currency, by) in modifier {
                if let Some(amount) = cost.get_mut(currency) {
                    *amount = (*amount + *by).max(FixedPoint2::ZERO);
                }
            }
        }
        cost
    }

    /// Добавить поправку (`AddCostModifier`): источник уже есть — не заменяется.
    pub fn add_cost_modifier(&mut self, source: &str, modifier: Currencies) {
        if self.cost_modifiers.iter().all(|(s, _)| s != source) {
            self.cost_modifiers.push((source.to_owned(), modifier));
        }
    }

    /// Убрать поправку (`RemoveCostModifier`).
    pub fn remove_cost_modifier(&mut self, source: &str) {
        self.cost_modifiers.retain(|(s, _)| s != source);
    }

    /// Хватает ли баланса (`CanBuyWith`).
    pub fn can_buy_with(&self, balance: &Currencies) -> bool {
        self.cost()
            .iter()
            .all(|(currency, amount)| balance.get(currency).is_some_and(|b| b >= amount))
    }

    /// Доля поправок от исходной цены по валютам (`GetModifiersSummaryRelative`).
    pub fn modifiers_summary_relative(&self) -> BTreeMap<String, f32> {
        let mut absolute = Currencies::new();
        for (_, modifier) in &self.cost_modifiers {
            for (currency, amount) in modifier {
                let entry = absolute.entry(currency.clone()).or_default();
                *entry += *amount;
            }
        }
        absolute
            .into_iter()
            .filter_map(|(currency, amount)| {
                let original = self.original_cost.get(&currency)?;
                Some((currency, amount.0 as f32 / original.0 as f32))
            })
            .collect()
    }
}

/// Все товары из прототипов по порядку идентификаторов (`GetAllListings`).
pub fn all_listings(world: &World) -> Vec<Listing> {
    let Some(prototypes) = world.get_resource::<Prototypes>() else {
        return Vec::new();
    };
    let mut ids: Vec<&str> = prototypes
        .ids("listing")
        .filter(|id| !prototypes.is_abstract("listing", id))
        .collect();
    ids.sort_unstable();
    ids.into_iter()
        .filter_map(|id| {
            let node = prototypes.resolved_node("listing", id)?;
            Some(Listing::from_node(id, node))
        })
        .collect()
}

/// Товар из прототипа по идентификатору.
pub fn listing_prototype(world: &World, id: &str) -> Option<Listing> {
    let prototypes = world.get_resource::<Prototypes>()?;
    let node = prototypes.resolved_node("listing", id)?;
    Some(Listing::from_node(id, node))
}

fn entity_text(world: &World, prototype: &str) -> Option<astrocore_loc::EntityText> {
    world
        .get_resource::<astrocore_loc::EntityNames>()?
        .get(prototype)
        .cloned()
}

/// Название товара или его сущности (`GetLocalisedNameOrEntityName`).
pub fn listing_name(world: &World, listing: &Listing) -> String {
    if let Some(name) = &listing.name {
        return loc(world, name, &[]);
    }
    listing
        .product_entity
        .as_deref()
        .map(|p| {
            entity_text(world, p)
                .and_then(|t| t.name)
                .unwrap_or_else(|| p.to_owned())
        })
        .unwrap_or_default()
}

/// Описание товара или его сущности (`GetLocalisedDescriptionOrEntityDescription`).
pub fn listing_description(world: &World, listing: &Listing) -> String {
    if let Some(description) = &listing.description {
        return loc(world, description, &[]);
    }
    listing
        .product_entity
        .as_deref()
        .and_then(|p| entity_text(world, p)?.description)
        .unwrap_or_default()
}
