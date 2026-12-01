//! Условия товаров магазина: кто и где может купить. Образец — `ListingCondition` и
//! `Content.Server/Store/Conditions/*` SS14 @ 2f4a2aad.
//!
//! Как в SS14: покупатель — разум (или сама сущность без разума, например ящик
//! излишков); у сущности без разума условия о должности, виде и ролях выполнены;
//! `BuyBefore` с белым списком смотрит только последний найденный товар списка.
//! Нет пока: генокрада (`BuyerChangelingIdentityCountCondition` всегда не выполнено —
//! «не генокрад»).

use astrocore_data::DataNode;
use astrocore_prototypes::Prototypes;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::Store;
use super::data::Listing;
use crate::body::HumanoidProfile;
use crate::entity_effects::{field, flag, number, tag};
use crate::mind::Mind;
use crate::whitelist::EntityWhitelist;

/// Вид условия.
#[derive(Debug, Clone, PartialEq)]
pub enum ConditionKind {
    BuyBefore {
        whitelist: Option<Vec<String>>,
        blacklist: Option<Vec<String>>,
    },
    BuyerAntag {
        whitelist: Option<Vec<String>>,
        blacklist: Option<Vec<String>>,
    },
    BuyerChangelingIdentityCount {
        count: i32,
        require_devour: bool,
    },
    BuyerDepartment {
        whitelist: Option<Vec<String>>,
        blacklist: Option<Vec<String>>,
    },
    BuyerJob {
        whitelist: Option<Vec<String>>,
        blacklist: Option<Vec<String>>,
    },
    BuyerObjectiveWhitelist {
        whitelist: Option<EntityWhitelist>,
        blacklist: Option<EntityWhitelist>,
    },
    BuyerSpecies {
        whitelist: Option<Vec<String>>,
        blacklist: Option<Vec<String>>,
    },
    BuyerWhitelist {
        whitelist: Option<EntityWhitelist>,
        blacklist: Option<EntityWhitelist>,
    },
    ListingLimitedStock {
        stock: i32,
    },
    StoreWhitelist {
        whitelist: Option<EntityWhitelist>,
        blacklist: Option<EntityWhitelist>,
    },
}

/// Условие товара (`ListingCondition`): `lock` — не скрыть товар, а запереть.
#[derive(Debug, Clone, PartialEq)]
pub struct ListingCondition {
    pub kind: ConditionKind,
    pub lock: bool,
}

/// Что проверяет условие (`ListingConditionArgs`).
pub struct ConditionArgs<'a> {
    pub buyer: Entity,
    pub store: Option<Entity>,
    pub listing: &'a Listing,
}

impl ListingCondition {
    /// Условие из узла `!type:Имя`; неизвестное — `None` с сообщением.
    pub fn parse(node: &DataNode) -> Option<Self> {
        let kind = match tag(node) {
            "BuyBeforeCondition" => {
                let (whitelist, blacklist) = lists(node);
                ConditionKind::BuyBefore {
                    whitelist,
                    blacklist,
                }
            }
            "BuyerAntagCondition" => {
                let (whitelist, blacklist) = lists(node);
                ConditionKind::BuyerAntag {
                    whitelist,
                    blacklist,
                }
            }
            "BuyerChangelingIdentityCountCondition" => {
                ConditionKind::BuyerChangelingIdentityCount {
                    count: number(node, "count").map_or(0, |c| c as i32),
                    require_devour: flag(node, "requireDevour").unwrap_or(false),
                }
            }
            "BuyerDepartmentCondition" => {
                let (whitelist, blacklist) = lists(node);
                ConditionKind::BuyerDepartment {
                    whitelist,
                    blacklist,
                }
            }
            "BuyerJobCondition" => {
                let (whitelist, blacklist) = lists(node);
                ConditionKind::BuyerJob {
                    whitelist,
                    blacklist,
                }
            }
            "BuyerObjectiveWhitelistCondition" => {
                let (whitelist, blacklist) = lists(node);
                ConditionKind::BuyerObjectiveWhitelist {
                    whitelist,
                    blacklist,
                }
            }
            "BuyerSpeciesCondition" => {
                let (whitelist, blacklist) = lists(node);
                ConditionKind::BuyerSpecies {
                    whitelist,
                    blacklist,
                }
            }
            "BuyerWhitelistCondition" => {
                let (whitelist, blacklist) = lists(node);
                ConditionKind::BuyerWhitelist {
                    whitelist,
                    blacklist,
                }
            }
            "ListingLimitedStockCondition" => ConditionKind::ListingLimitedStock {
                stock: number(node, "stock").map_or(0, |s| s as i32),
            },
            "StoreWhitelistCondition" => {
                let (whitelist, blacklist) = lists(node);
                ConditionKind::StoreWhitelist {
                    whitelist,
                    blacklist,
                }
            }
            other => {
                eprintln!("магазин: неизвестное условие товара {other}");
                return None;
            }
        };
        Some(Self {
            kind,
            lock: flag(node, "lock").unwrap_or(false),
        })
    }

    /// Выполнено ли условие (`Condition`).
    pub fn check(&self, world: &World, args: &ConditionArgs) -> bool {
        let buyer = args.buyer;
        let mind = world.get::<Mind>(buyer);
        match &self.kind {
            ConditionKind::BuyBefore {
                whitelist,
                blacklist,
            } => buy_before(
                world,
                args.store,
                whitelist.as_deref(),
                blacklist.as_deref(),
            ),
            ConditionKind::BuyerAntag {
                whitelist,
                blacklist,
            } => {
                if mind.is_none() {
                    return true;
                }
                let roles: Vec<String> = crate::roles::mind_get_all_role_info(world, buyer)
                    .into_iter()
                    .filter(|r| r.antagonist && !r.prototype.is_empty())
                    .map(|r| r.prototype)
                    .collect();
                if let Some(blacklist) = blacklist
                    && roles.iter().any(|r| blacklist.contains(r))
                {
                    return false;
                }
                whitelist
                    .as_ref()
                    .is_none_or(|list| roles.iter().any(|r| list.contains(r)))
            }
            // Генокрада пока нет: «не генокрад».
            ConditionKind::BuyerChangelingIdentityCount { .. } => false,
            ConditionKind::BuyerDepartment {
                whitelist,
                blacklist,
            } => {
                if mind.is_none() {
                    return true;
                }
                let job = crate::roles::mind_try_get_job_id(world, Some(buyer));
                let departments = job
                    .as_deref()
                    .map(|j| job_departments(world, j))
                    .unwrap_or_default();
                if let Some(blacklist) = blacklist
                    && departments.iter().any(|d| blacklist.contains(d))
                {
                    return false;
                }
                whitelist
                    .as_ref()
                    .is_none_or(|list| departments.iter().any(|d| list.contains(d)))
            }
            ConditionKind::BuyerJob {
                whitelist,
                blacklist,
            } => {
                if mind.is_none() {
                    return true;
                }
                let job = crate::roles::mind_try_get_job_id(world, Some(buyer));
                if let (Some(blacklist), Some(job)) = (blacklist, &job)
                    && blacklist.contains(job)
                {
                    return false;
                }
                whitelist
                    .as_ref()
                    .is_none_or(|list| job.as_ref().is_some_and(|j| list.contains(j)))
            }
            ConditionKind::BuyerObjectiveWhitelist {
                whitelist,
                blacklist,
            } => {
                let Some(mind) = mind else {
                    return true;
                };
                let mut whitelisted = false;
                for objective in &mind.objectives {
                    if is_pass(world, blacklist.as_ref(), *objective) {
                        return false;
                    }
                    if is_pass(world, whitelist.as_ref(), *objective) {
                        whitelisted = true;
                    }
                }
                whitelist.is_none() || whitelisted
            }
            ConditionKind::BuyerSpecies {
                whitelist,
                blacklist,
            } => {
                let Some(mind) = mind else {
                    return true;
                };
                let Some(species) = mind
                    .owned_entity
                    .and_then(|body| world.get::<HumanoidProfile>(body))
                    .map(|p| p.species.clone())
                else {
                    return true;
                };
                if blacklist.as_ref().is_some_and(|l| l.contains(&species)) {
                    return false;
                }
                whitelist.as_ref().is_none_or(|l| l.contains(&species))
            }
            ConditionKind::BuyerWhitelist {
                whitelist,
                blacklist,
            } => {
                !is_fail(world, whitelist.as_ref(), buyer)
                    && !is_pass(world, blacklist.as_ref(), buyer)
            }
            ConditionKind::ListingLimitedStock { stock } => args.listing.purchase_amount < *stock,
            ConditionKind::StoreWhitelist {
                whitelist,
                blacklist,
            } => {
                let Some(store) = args.store else {
                    return false;
                };
                !is_fail(world, whitelist.as_ref(), store)
                    && !is_pass(world, blacklist.as_ref(), store)
            }
        }
    }
}

/// Белый и чёрный списки условия.
fn lists<T: serde::de::DeserializeOwned>(node: &DataNode) -> (Option<T>, Option<T>) {
    (field(node, "whitelist"), field(node, "blacklist"))
}

/// Список задан и сущность в нём (`IsWhitelistPass`).
fn is_pass(world: &World, list: Option<&EntityWhitelist>, entity: Entity) -> bool {
    list.is_some_and(|l| l.is_valid(world, entity))
}

/// Список задан и сущности в нём нет (`IsWhitelistFail`).
fn is_fail(world: &World, list: Option<&EntityWhitelist>, entity: Entity) -> bool {
    list.is_some_and(|l| !l.is_valid(world, entity))
}

/// Отделы, в которых есть должность.
fn job_departments(world: &World, job: &str) -> Vec<String> {
    let Some(prototypes) = world.get_resource::<Prototypes>() else {
        return Vec::new();
    };
    let mut ids: Vec<&str> = prototypes.ids("department").collect();
    ids.sort_unstable();
    ids.into_iter()
        .filter(|id| {
            prototypes
                .resolved_node("department", id)
                .and_then(|n| n.get("roles"))
                .and_then(DataNode::as_seq)
                .is_some_and(|roles| roles.iter().any(|r| r.as_str() == Some(job)))
        })
        .map(str::to_owned)
        .collect()
}

/// Куплено ли раньше (`BuyBeforeCondition`).
fn buy_before(
    world: &World,
    store: Option<Entity>,
    whitelist: Option<&[String]>,
    blacklist: Option<&[String]>,
) -> bool {
    let Some(store) = store.and_then(|s| world.get::<Store>(s)) else {
        return false;
    };
    let catalog = &store.full_listings_catalog;
    if let Some(blacklist) = blacklist {
        for id in blacklist {
            if catalog.iter().any(|l| &l.id == id && l.purchase_amount > 0) {
                return false;
            }
        }
    }
    let Some(whitelist) = whitelist else {
        return true;
    };
    let mut purchases_found = false;
    for id in whitelist {
        if let Some(listing) = catalog.iter().find(|l| &l.id == id) {
            purchases_found = listing.purchase_amount > 0;
        }
    }
    purchases_found
}
