//! Исследования: база технологий (`TechnologyDatabase`) — дисциплины, изученные технологии
//! и открытые рецепты; сервер исследований копит очки раз в секунду от подключённых
//! источников (только с питанием); клиенты (консоль, фабрикаторы, источники) при
//! появлении подключаются к первому серверу на своём гриде, при откреплении — отключаются, и
//! их база синхронизируется с базой сервера; консоль изучает технологию с текущей карточки
//! своей дисциплины, если хватает очков, есть доступ и технология доступна (уровень
//! дисциплины, предпосылки), объявляет об этом по радио; окна консоли и выбора сервера.
//! Уровень дисциплины открывается долей изученных технологий предыдущего уровня, а с
//! уровня блокировки — только у главной дисциплины (первой, где изучили технологию этого
//! уровня). Образец — `SharedResearchSystem`, `ResearchSystem` (`Client`, `Console`,
//! `PointSource`, `Server`, `Technology`), `TechnologyDatabaseComponent`,
//! `ResearchServerComponent`, `ResearchClientComponent`, `ResearchConsoleComponent`,
//! `ResearchPointSourceComponent`, `TechnologyPrototype`, `TechDisciplinePrototype`,
//! `SharedResearchConsoleComponent` SS14 @ 2f4a2aad.
//!
//! Как в SS14: после синхронизации списки базы клиента — те же объекты, что у сервера,
//! поэтому изменения списков у любого из них сразу видны всем (здесь — копируются всем
//! участникам), а главная дисциплина — копия и обновляется только синхронизацией; при
//! отключении клиента его база очищается. Отличие: окно консоли получает базу консоли в
//! своём состоянии (в SS14 клиент читает сетевой компонент), кнопка изучения не гаснет без
//! доступа (проверка — на сервере); сервер для подключения при появлении — с меньшим
//! номером (в SS14 — первый из множества). Нет пока: событий покупки (`GenericUnlock`,
//! ни один прототип их не задаёт), значков. Взломанная электромагнитом консоль не объявляет
//! изученное по радио.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use astrocore_data::DataNode;
use astrocore_ecs::{
    ComponentShutdown, ComponentStartup, EventWorldExt, GameTime, GameWorldExt, MapInit,
    RegistryWorldExt, Update,
};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::{AnchorStateChanged, ContainerWorldExt, Transform};
use astrocore_prototypes::Prototypes;
use astrocore_ui::{BoundUiMessage, BoundUiOpened, UiWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::activatable_ui::BeforeActivatableUiOpen;
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::emag::{EmagType, GotEmagged, check_flag, interaction_applies};
use crate::examine::loc;
use crate::popups::{PopupType, PopupWorldExt};
use crate::sprite_specifier::SpriteSpecifier;

/// Ключ окна консоли (`ResearchConsoleUiKey.Key`).
pub const CONSOLE_UI_KEY: &str = "enum.ResearchConsoleUiKey.Key";
/// Ключ окна выбора сервера (`ResearchClientUiKey.Key`).
pub const CLIENT_UI_KEY: &str = "enum.ResearchClientUiKey.Key";

const TECHNOLOGY_KIND: &str = "technology";
const DISCIPLINE_KIND: &str = "techDiscipline";

fn rd_server() -> String {
    "RDSERVER".into()
}
fn one_second() -> f64 {
    1.0
}
fn science() -> String {
    "Science".into()
}
fn ten_thousand() -> i32 {
    10_000
}
fn three() -> i32 {
    3
}

/// База технологий (`TechnologyDatabaseComponent`).
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TechnologyDatabase {
    #[serde(default)]
    pub main_discipline: Option<String>,
    #[serde(default)]
    pub current_technology_cards: Vec<String>,
    #[serde(default)]
    pub supported_disciplines: Vec<String>,
    #[serde(default)]
    pub unlocked_technologies: Vec<String>,
    #[serde(default)]
    pub unlocked_recipes: Vec<String>,
}

/// Сервер исследований (`ResearchServerComponent`). Времена — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResearchServer {
    #[serde(default = "rd_server")]
    pub server_name: String,
    #[serde(default)]
    pub points: i32,
    /// Номер (не данные).
    #[serde(skip)]
    pub id: i32,
    /// Подключённые клиенты (не данные).
    #[serde(skip)]
    pub clients: Vec<Entity>,
    #[serde(default)]
    pub next_update_time: f64,
    #[serde(
        default = "one_second",
        deserialize_with = "crate::signal_timer::seconds"
    )]
    pub research_console_update_time: f64,
}

/// Клиент сервера исследований (`ResearchClientComponent`).
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ResearchClient {
    #[serde(skip)]
    pub server: Option<Entity>,
}

/// Консоль исследований (`ResearchConsoleComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResearchConsole {
    #[serde(default = "science")]
    pub announcement_channel: String,
}

/// Источник очков (`ResearchPointSourceComponent`).
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ResearchPointSource {
    #[serde(default, rename = "pointspersecond")]
    pub points_per_second: i32,
    #[serde(default)]
    pub active: bool,
}

/// База изменилась (`TechnologyDatabaseModifiedEvent`): новые рецепты, если есть.
#[derive(Debug, Clone, Default)]
pub struct TechnologyDatabaseModified {
    pub newly_unlocked_recipes: Option<Vec<String>>,
}

/// База синхронизирована с сервером (`TechnologyDatabaseSynchronizedEvent`).
#[derive(Debug, Clone, Copy)]
pub struct TechnologyDatabaseSynchronized;

/// Клиент подключён к серверу или отключён (`ResearchRegistrationChangedEvent`).
#[derive(Debug, Clone, Copy)]
pub struct ResearchRegistrationChanged {
    pub server: Option<Entity>,
}

/// Очки сервера изменились (`ResearchServerPointsChangedEvent`). На клиентах.
#[derive(Debug, Clone, Copy)]
pub struct ResearchServerPointsChanged {
    pub server: Entity,
    pub total: i32,
    pub delta: i32,
}

/// Собрать очки в секунду (`ResearchServerGetPointsPerSecondEvent`). На клиентах.
#[derive(Debug, Clone, Copy)]
pub struct ResearchServerGetPointsPerSecond {
    pub server: Entity,
    pub points: i32,
}

/// Технология (`TechnologyPrototype`).
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Technology {
    #[serde(skip)]
    pub id: String,
    pub name: String,
    pub discipline: String,
    pub tier: i32,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default = "ten_thousand")]
    pub cost: i32,
    #[serde(default)]
    pub technology_prerequisites: Vec<String>,
    #[serde(default)]
    pub recipe_unlocks: Vec<String>,
    #[serde(default)]
    pub generic_unlocks: Vec<GenericUnlock>,
    /// Значок (`Icon`).
    #[serde(default, deserialize_with = "SpriteSpecifier::deserialize_option")]
    pub icon: Option<SpriteSpecifier>,
}

/// Прочее, что открывает технология (`GenericUnlock`).
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GenericUnlock {
    #[serde(default)]
    pub unlock_description: String,
}

/// Дисциплина (`TechDisciplinePrototype`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TechDiscipline {
    pub id: String,
    pub name: String,
    pub color: String,
    /// Значок (`Icon`).
    pub icon: Option<SpriteSpecifier>,
    /// Уровень → доля изученного на предыдущем уровне.
    pub tier_prerequisites: BTreeMap<i32, f32>,
    pub lockout_tier: i32,
}

/// Технологии и дисциплины. Ресурс мира, собирается при первом обращении.
#[derive(Resource, Debug, Clone, Default)]
pub struct ResearchPrototypes {
    /// Технологии в порядке прототипов.
    pub technologies: Vec<Arc<Technology>>,
    pub by_id: HashMap<String, Arc<Technology>>,
    pub disciplines: HashMap<String, Arc<TechDiscipline>>,
}

impl ResearchPrototypes {
    pub fn build(prototypes: &Prototypes) -> Self {
        let mut result = ResearchPrototypes::default();
        for id in prototypes.ids(TECHNOLOGY_KIND) {
            let Some(node) = prototypes.resolved_node(TECHNOLOGY_KIND, id) else {
                continue;
            };
            match astrocore_data::from_node::<Technology>(node) {
                Ok(mut technology) => {
                    technology.id = id.to_owned();
                    let technology = Arc::new(technology);
                    result.by_id.insert(id.to_owned(), technology.clone());
                    result.technologies.push(technology);
                }
                Err(error) => eprintln!("исследования: технология {id} не разобрана: {error}"),
            }
        }
        for id in prototypes.ids(DISCIPLINE_KIND) {
            let Some(node) = prototypes.resolved_node(DISCIPLINE_KIND, id) else {
                continue;
            };
            let text = |key: &str| node.get(key).and_then(DataNode::as_str).map(str::to_owned);
            let tier_prerequisites = node
                .get("tierPrerequisites")
                .and_then(DataNode::as_map)
                .map(|map| {
                    map.iter()
                        .filter_map(|(k, v)| {
                            Some((k.trim().parse().ok()?, v.as_str()?.trim().parse().ok()?))
                        })
                        .collect()
                })
                .unwrap_or_default();
            result.disciplines.insert(
                id.to_owned(),
                Arc::new(TechDiscipline {
                    id: id.to_owned(),
                    name: text("name").unwrap_or_default(),
                    color: text("color").unwrap_or_default(),
                    icon: node.get("icon").and_then(SpriteSpecifier::parse),
                    tier_prerequisites,
                    lockout_tier: text("lockoutTier")
                        .and_then(|t| t.parse().ok())
                        .unwrap_or_else(three),
                }),
            );
        }
        result
    }
}

/// Технологии мира.
pub fn research_prototypes(world: &mut World) -> &ResearchPrototypes {
    if world.get_resource::<ResearchPrototypes>().is_none() {
        let built = world
            .get_resource::<Prototypes>()
            .map(ResearchPrototypes::build)
            .unwrap_or_default();
        world.insert_resource(built);
    }
    world.resource::<ResearchPrototypes>()
}

/// Технологии без изменения мира (клиентские окна).
pub fn research_prototypes_of(world: &World) -> std::borrow::Cow<'_, ResearchPrototypes> {
    match world.get_resource::<ResearchPrototypes>() {
        Some(p) => std::borrow::Cow::Borrowed(p),
        None => std::borrow::Cow::Owned(
            world
                .get_resource::<Prototypes>()
                .map(ResearchPrototypes::build)
                .unwrap_or_default(),
        ),
    }
}

// Доступность технологий (общая часть).

/// Высший открытый уровень дисциплины (`GetHighestDisciplineTier`): первый дан всегда.
pub fn highest_discipline_tier(
    protos: &ResearchPrototypes,
    database: &TechnologyDatabase,
    discipline: &TechDiscipline,
) -> i32 {
    let all: Vec<&Arc<Technology>> = protos
        .technologies
        .iter()
        .filter(|t| t.discipline == discipline.id && !t.hidden)
        .collect();
    let unlocked: Vec<&Arc<Technology>> = database
        .unlocked_technologies
        .iter()
        .filter_map(|id| protos.by_id.get(id))
        .filter(|t| t.discipline == discipline.id)
        .collect();
    let highest = discipline
        .tier_prerequisites
        .keys()
        .max()
        .copied()
        .unwrap_or(0);
    let mut tier = 2;
    while tier <= highest {
        // Доля относится к предыдущему уровню.
        let unlocked_tier = unlocked.iter().filter(|t| t.tier == tier - 1).count();
        let all_tier = all.iter().filter(|t| t.tier == tier - 1).count();
        if all_tier == 0 {
            break;
        }
        let percent = unlocked_tier as f32 / all_tier as f32;
        let Some(&needed) = discipline.tier_prerequisites.get(&tier) else {
            break;
        };
        if percent < needed {
            break;
        }
        if tier >= discipline.lockout_tier
            && database
                .main_discipline
                .as_ref()
                .is_some_and(|main| *main != discipline.id)
        {
            break;
        }
        tier += 1;
    }
    tier - 1
}

/// Уровни поддерживаемых дисциплин (`GetDisciplineTiers`).
pub fn discipline_tiers(
    protos: &ResearchPrototypes,
    database: &TechnologyDatabase,
) -> HashMap<String, i32> {
    database
        .supported_disciplines
        .iter()
        .filter_map(|id| {
            let discipline = protos.disciplines.get(id)?;
            Some((
                id.clone(),
                highest_discipline_tier(protos, database, discipline),
            ))
        })
        .collect()
}

/// Доступна ли технология (`IsTechnologyAvailable`).
pub fn is_technology_available(
    protos: &ResearchPrototypes,
    database: &TechnologyDatabase,
    technology: &Technology,
    tiers: &HashMap<String, i32>,
) -> bool {
    !technology.hidden
        && database
            .supported_disciplines
            .contains(&technology.discipline)
        && tiers
            .get(&technology.discipline)
            .is_some_and(|tier| technology.tier <= *tier)
        && !database.unlocked_technologies.contains(&technology.id)
        && technology
            .technology_prerequisites
            .iter()
            .all(|p| database.unlocked_technologies.contains(p))
        && protos.by_id.contains_key(&technology.id)
}

/// Доступные технологии (`GetAvailableTechnologies`).
pub fn available_technologies(
    protos: &ResearchPrototypes,
    database: &TechnologyDatabase,
) -> Vec<Arc<Technology>> {
    let tiers = discipline_tiers(protos, database);
    protos
        .technologies
        .iter()
        .filter(|t| is_technology_available(protos, database, t, &tiers))
        .cloned()
        .collect()
}

/// Строки описания технологии (`GetTechnologyDescription`): уровень, цена, предпосылки,
/// что открывает.
pub fn technology_description(
    world: &World,
    technology: &Technology,
    include_cost: bool,
    include_tier: bool,
    include_prereqs: bool,
) -> Vec<String> {
    let protos = research_prototypes_of(world);
    let mut lines = Vec::new();
    if include_tier {
        let (name, color) = protos.disciplines.get(&technology.discipline).map_or_else(
            || (technology.discipline.clone(), String::new()),
            |d| (loc(world, &d.name, &[]), d.color.clone()),
        );
        lines.push(loc(
            world,
            "research-console-tier-discipline-info",
            &[
                ("tier", LocArg::from(technology.tier)),
                ("color", LocArg::from(color)),
                ("discipline", LocArg::from(name)),
            ],
        ));
    }
    if include_cost {
        lines.push(loc(
            world,
            "research-console-cost",
            &[("amount", LocArg::from(technology.cost))],
        ));
    }
    if include_prereqs && !technology.technology_prerequisites.is_empty() {
        lines.push(loc(world, "research-console-prereqs-list-start", &[]));
        for id in &technology.technology_prerequisites {
            let name = protos
                .by_id
                .get(id)
                .map_or_else(|| id.clone(), |t| loc(world, &t.name, &[]));
            lines.push(loc(
                world,
                "research-console-prereqs-list-entry",
                &[("text", LocArg::from(name))],
            ));
        }
    }
    lines.push(loc(world, "research-console-unlocks-list-start", &[]));
    let recipes = crate::lathe::lathe_recipes_of(world);
    for id in &technology.recipe_unlocks {
        let name = recipes
            .recipes
            .get(id)
            .map_or_else(|| id.clone(), |r| crate::lathe::recipe_name(world, r));
        lines.push(loc(
            world,
            "research-console-unlocks-list-entry",
            &[("name", LocArg::from(name))],
        ));
    }
    for generic in &technology.generic_unlocks {
        lines.push(loc(
            world,
            "research-console-unlocks-list-entry-generic",
            &[(
                "text",
                LocArg::from(loc(world, &generic.unlock_description, &[])),
            )],
        ));
    }
    lines
}

// База технологий.

fn database(world: &World, entity: Entity) -> Option<TechnologyDatabase> {
    world.get::<TechnologyDatabase>(entity).cloned()
}

/// Списки базы — общие у сервера и его клиентов (как в SS14): изменение у одного видно всем.
fn share_lists(world: &mut World, entity: Entity) {
    let Some(source) = database(world, entity) else {
        return;
    };
    let server = if world.get::<ResearchServer>(entity).is_some() {
        entity
    } else if let Some(server) = world.get::<ResearchClient>(entity).and_then(|c| c.server) {
        server
    } else {
        return;
    };
    if world.get::<TechnologyDatabase>(server).is_none() {
        return;
    }
    let mut members = vec![server];
    members.extend(
        world
            .get::<ResearchServer>(server)
            .map(|s| s.clients.clone())
            .unwrap_or_default(),
    );
    for member in members {
        if member == entity {
            continue;
        }
        if let Some(mut db) = world.get_mut::<TechnologyDatabase>(member) {
            db.current_technology_cards = source.current_technology_cards.clone();
            db.supported_disciplines = source.supported_disciplines.clone();
            db.unlocked_technologies = source.unlocked_technologies.clone();
            db.unlocked_recipes = source.unlocked_recipes.clone();
        }
    }
}

/// Новые карточки: по случайной доступной технологии на дисциплину (`UpdateTechnologyCards`).
pub fn update_technology_cards(world: &mut World, entity: Entity) {
    let Some(db) = database(world, entity) else {
        return;
    };
    let mut available = available_technologies(research_prototypes(world), &db);
    crate::random::shuffle(world, &mut available);
    let cards: Vec<String> = db
        .supported_disciplines
        .iter()
        .filter_map(|d| available.iter().find(|t| t.discipline == *d))
        .map(|t| t.id.clone())
        .collect();
    if let Some(mut db) = world.get_mut::<TechnologyDatabase>(entity) {
        db.current_technology_cards = cards;
    }
    share_lists(world, entity);
}

/// Изучена ли технология (`IsTechnologyUnlocked`).
pub fn is_technology_unlocked(world: &World, entity: Entity, technology: &str) -> bool {
    world
        .get::<TechnologyDatabase>(entity)
        .is_some_and(|db| db.unlocked_technologies.iter().any(|t| t == technology))
}

/// Главная дисциплина — с уровня блокировки (`TrySetMainDiscipline`).
pub fn try_set_main_discipline(world: &mut World, technology: &Technology, entity: Entity) {
    if world.get::<TechnologyDatabase>(entity).is_none() {
        return;
    }
    let Some(discipline) = research_prototypes(world)
        .disciplines
        .get(&technology.discipline)
        .cloned()
    else {
        return;
    };
    if technology.tier < discipline.lockout_tier {
        return;
    }
    if let Some(mut db) = world.get_mut::<TechnologyDatabase>(entity) {
        db.main_discipline = Some(technology.discipline.clone());
    }
    world.raise(entity, &mut TechnologyDatabaseModified::default());
}

/// Забыть технологию (`TryRemoveTechnology`): рецепты остаются, если их даёт другая.
pub fn try_remove_technology(world: &mut World, entity: Entity, technology: &str) -> bool {
    let Some(tech) = research_prototypes(world).by_id.get(technology).cloned() else {
        return false;
    };
    let protos = research_prototypes(world).clone();
    let Some(mut db) = world.get_mut::<TechnologyDatabase>(entity) else {
        return false;
    };
    let Some(index) = db.unlocked_technologies.iter().position(|t| *t == tech.id) else {
        return false;
    };
    db.unlocked_technologies.remove(index);
    for recipe in &tech.recipe_unlocks {
        let elsewhere = db.unlocked_technologies.iter().any(|t| {
            protos
                .by_id
                .get(t)
                .is_some_and(|p| p.recipe_unlocks.contains(recipe))
        });
        if !elsewhere && let Some(i) = db.unlocked_recipes.iter().position(|r| r == recipe) {
            db.unlocked_recipes.remove(i);
        }
    }
    share_lists(world, entity);
    update_technology_cards(world, entity);
    true
}

/// Забыть всё (`ClearTechs`).
pub fn clear_techs(world: &mut World, entity: Entity) {
    let Some(mut db) = world.get_mut::<TechnologyDatabase>(entity) else {
        return;
    };
    if db.unlocked_technologies.is_empty() {
        return;
    }
    db.unlocked_technologies.clear();
    share_lists(world, entity);
}

/// Открыть рецепт (`AddLatheRecipe`).
pub fn add_lathe_recipe(world: &mut World, entity: Entity, recipe: &str) {
    let Some(mut db) = world.get_mut::<TechnologyDatabase>(entity) else {
        return;
    };
    if db.unlocked_recipes.iter().any(|r| r == recipe) {
        return;
    }
    db.unlocked_recipes.push(recipe.to_owned());
    share_lists(world, entity);
    world.raise(
        entity,
        &mut TechnologyDatabaseModified {
            newly_unlocked_recipes: Some(vec![recipe.to_owned()]),
        },
    );
}

/// Изучить технологию в базе (`AddTechnology`): её рецепты открываются.
pub fn add_technology(world: &mut World, entity: Entity, technology: &str) {
    let Some(tech) = research_prototypes(world).by_id.get(technology).cloned() else {
        return;
    };
    let Some(mut db) = world.get_mut::<TechnologyDatabase>(entity) else {
        return;
    };
    db.unlocked_technologies.push(tech.id.clone());
    let mut added = Vec::new();
    for unlock in &tech.recipe_unlocks {
        if db.unlocked_recipes.contains(unlock) {
            continue;
        }
        db.unlocked_recipes.push(unlock.clone());
        added.push(unlock.clone());
    }
    share_lists(world, entity);
    world.raise(
        entity,
        &mut TechnologyDatabaseModified {
            newly_unlocked_recipes: Some(added),
        },
    );
}

/// Скопировать базу (`Sync`).
pub fn sync(world: &mut World, primary: Entity, other: Entity) {
    let Some(other_db) = database(world, other) else {
        return;
    };
    let Some(mut db) = world.get_mut::<TechnologyDatabase>(primary) else {
        return;
    };
    *db = other_db;
    world.raise(primary, &mut TechnologyDatabaseSynchronized);
}

/// Синхронизировать клиента с сервером (`SyncClientWithServer`).
pub fn sync_client_with_server(world: &mut World, client: Entity) {
    if world.get::<TechnologyDatabase>(client).is_none() {
        return;
    }
    let Some(server) = world.get::<ResearchClient>(client).and_then(|c| c.server) else {
        return;
    };
    if world.get::<TechnologyDatabase>(server).is_none() {
        return;
    }
    sync(world, client, server);
}

// Серверы и клиенты.

/// Сервер клиента (`TryGetClientServer`).
pub fn client_server(world: &World, client: Entity) -> Option<Entity> {
    let server = world.get::<ResearchClient>(client)?.server?;
    world.get::<ResearchServer>(server).map(|_| server)
}

/// Серверы на гриде клиента (`GetServers`), по номеру.
pub fn servers(world: &mut World, client: Entity) -> Vec<Entity> {
    let Some(grid) = world.get::<Transform>(client).and_then(Transform::grid) else {
        return Vec::new();
    };
    let mut list: Vec<(i32, Entity)> = world
        .query::<(Entity, &ResearchServer, &Transform)>()
        .iter(world)
        .filter(|(_, _, t)| t.grid() == Some(grid))
        .map(|(e, s, _)| (s.id, e))
        .collect();
    list.retain(|(_, e)| world.containing_container(*e).is_none());
    list.sort();
    list.into_iter().map(|(_, e)| e).collect()
}

/// Подключить клиента (`RegisterClient`).
pub fn register_client(world: &mut World, client: Entity, server: Entity) {
    if world.get::<ResearchClient>(client).is_none() {
        return;
    }
    let Some(mut component) = world.get_mut::<ResearchServer>(server) else {
        return;
    };
    if component.clients.contains(&client) {
        return;
    }
    component.clients.push(client);
    if let Some(mut c) = world.get_mut::<ResearchClient>(client) {
        c.server = Some(server);
    }
    sync_client_with_server(world, client);
    world.raise(
        client,
        &mut ResearchRegistrationChanged {
            server: Some(server),
        },
    );
}

/// Отключить клиента (`UnregisterClient`).
pub fn unregister_client(world: &mut World, client: Entity) {
    let Some(server) = world.get::<ResearchClient>(client).and_then(|c| c.server) else {
        return;
    };
    if let Some(mut component) = world.get_mut::<ResearchServer>(server) {
        component.clients.retain(|c| *c != client);
    } else {
        return;
    }
    if let Some(mut c) = world.get_mut::<ResearchClient>(client) {
        c.server = None;
    }
    sync_client_with_server(world, client);
    world.raise(client, &mut ResearchRegistrationChanged { server: None });
}

/// Очки в секунду от клиентов (`GetPointsPerSecond`); без питания — ноль.
pub fn points_per_second(world: &mut World, server: Entity) -> i32 {
    let Some(clients) = world
        .get::<ResearchServer>(server)
        .map(|s| s.clients.clone())
    else {
        return 0;
    };
    if !crate::power::is_powered(world, server) {
        return 0;
    }
    let mut event = ResearchServerGetPointsPerSecond { server, points: 0 };
    for client in clients {
        world.raise(client, &mut event);
    }
    event.points
}

/// Изменить очки (`ModifyServerPoints`); клиенты узнают событием.
pub fn modify_server_points(world: &mut World, server: Entity, points: i32) {
    if points == 0 {
        return;
    }
    let Some(mut component) = world.get_mut::<ResearchServer>(server) else {
        return;
    };
    component.points += points;
    let total = component.points;
    let clients = component.clients.clone();
    for client in clients {
        world.raise(
            client,
            &mut ResearchServerPointsChanged {
                server,
                total,
                delta: points,
            },
        );
    }
}

/// Может ли сервер клиента изучить (`CanServerUnlockTechnology`): по базе клиента.
pub fn can_server_unlock_technology(
    world: &mut World,
    client: Entity,
    technology: &Technology,
) -> bool {
    let Some(db) = database(world, client) else {
        return false;
    };
    let Some(server) = client_server(world, client) else {
        return false;
    };
    let protos = research_prototypes(world);
    let tiers = discipline_tiers(protos, &db);
    if !is_technology_available(protos, &db, technology, &tiers) {
        return false;
    }
    world
        .get::<ResearchServer>(server)
        .is_some_and(|s| technology.cost <= s.points)
}

/// Изучить с клиента (`UnlockTechnology`): технология — серверу, очки списываются.
pub fn unlock_technology(
    world: &mut World,
    client: Entity,
    technology: &str,
    user: Entity,
) -> bool {
    let Some(tech) = research_prototypes(world).by_id.get(technology).cloned() else {
        return false;
    };
    if world.get::<ResearchClient>(client).is_none()
        || world.get::<TechnologyDatabase>(client).is_none()
    {
        return false;
    }
    let Some(server) = client_server(world, client) else {
        return false;
    };
    if !can_server_unlock_technology(world, client, &tech) {
        return false;
    }
    add_technology(world, server, &tech.id);
    try_set_main_discipline(world, &tech, server);
    modify_server_points(world, server, -tech.cost);
    update_technology_cards(world, server);
    let text = format!(
        "{} unlocked {} (discipline: {}, tier: {}) at {}, for server {}.",
        world.entity_name(user),
        tech.id,
        tech.discipline,
        tech.tier,
        world.entity_name(client),
        world.entity_name(server)
    );
    add_admin_log(world, LogType::Action, LogImpact::Medium, &text, &[], &[]);
    true
}

// Окна.

/// Состояние окна консоли (`ResearchConsoleBoundInterfaceState`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResearchConsoleState {
    pub points: i32,
    /// База консоли. Отличие от SS14 (см. модуль).
    pub database: Option<TechnologyDatabase>,
}

/// Изучить технологию (`ConsoleUnlockTechnologyMessage`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConsoleUnlockTechnology {
    pub id: String,
}

/// Открыть выбор сервера (`ConsoleServerSelectionMessage`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ConsoleServerSelection;

/// Состояние окна выбора сервера (`ResearchClientBoundInterfaceState`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResearchClientState {
    pub server_count: i32,
    pub server_names: Vec<String>,
    pub server_ids: Vec<i32>,
    pub selected_server_id: i32,
}

/// Выбрать сервер (`ResearchClientServerSelectedMessage`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ResearchClientServerSelected {
    pub server_id: i32,
}

/// Отключиться (`ResearchClientServerDeselectedMessage`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ResearchClientServerDeselected;

/// Прислать состояние (`ResearchClientSyncMessage`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ResearchClientSync;

/// Обновить окно консоли (`UpdateConsoleInterface`).
pub fn update_console_interface(world: &mut World, console: Entity) {
    if world.get::<ResearchConsole>(console).is_none()
        || world.get::<ResearchClient>(console).is_none()
    {
        return;
    }
    let points = client_server(world, console)
        .and_then(|s| world.get::<ResearchServer>(s))
        .map_or(0, |s| s.points);
    let state = ResearchConsoleState {
        points,
        database: database(world, console),
    };
    world.set_ui_state(console, CONSOLE_UI_KEY, &state);
}

/// Обновить окно выбора сервера (`UpdateClientInterface`).
pub fn update_client_interface(world: &mut World, client: Entity) {
    if world.get::<ResearchClient>(client).is_none() {
        return;
    }
    let selected = client_server(world, client)
        .and_then(|s| world.get::<ResearchServer>(s))
        .map_or(-1, |s| s.id);
    let list: Vec<(String, i32)> = servers(world, client)
        .into_iter()
        .filter_map(|s| {
            world
                .get::<ResearchServer>(s)
                .map(|c| (c.server_name.clone(), c.id))
        })
        .collect();
    let state = ResearchClientState {
        server_count: list.len() as i32,
        server_names: list.iter().map(|(n, _)| n.clone()).collect(),
        server_ids: list.iter().map(|(_, i)| *i).collect(),
        selected_server_id: selected,
    };
    world.set_ui_state(client, CLIENT_UI_KEY, &state);
}

/// Изучение с консоли (`OnConsoleUnlock`): питание, доступ, объявление по радио.
pub fn console_unlock(world: &mut World, console: Entity, actor: Entity, id: &str) {
    if !crate::power::is_powered(world, console) {
        return;
    }
    let Some(tech) = research_prototypes(world).by_id.get(id).cloned() else {
        return;
    };
    if !crate::access::is_allowed(world, actor, console) {
        let text = loc(world, "research-console-no-access-popup", &[]);
        world.popup_entity(&text, actor, PopupType::Small);
        return;
    }
    if !unlock_technology(world, console, id, actor) {
        return;
    }
    // Взломанная консоль изучает молча.
    if !check_flag(world, console, EmagType::INTERACTION) {
        let channel = world
            .get::<ResearchConsole>(console)
            .map(|c| c.announcement_channel.clone())
            .unwrap_or_else(science);
        let approver = crate::access::identity_short_info(world, actor).unwrap_or_default();
        let message = loc(
            world,
            "research-console-unlock-technology-radio-broadcast",
            &[
                ("technology", LocArg::from(loc(world, &tech.name, &[]))),
                ("amount", LocArg::from(tech.cost)),
                ("approver", LocArg::from(approver)),
            ],
        );
        crate::radio::send_radio_message(world, console, &message, &channel, console, false);
    }
    sync_client_with_server(world, console);
    update_console_interface(world, console);
}

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

/// Очки серверов раз в интервал (`Update`, `UpdateServer`).
fn update(world: &mut World) {
    let current = now(world);
    let due: Vec<(Entity, f64)> = world
        .query::<(Entity, &ResearchServer)>()
        .iter(world)
        .filter(|(_, s)| s.next_update_time <= current)
        .map(|(e, s)| (e, s.research_console_update_time))
        .collect();
    for (server, interval) in due {
        if let Some(mut component) = world.get_mut::<ResearchServer>(server) {
            component.next_update_time = current + interval;
        }
        if !crate::power::is_powered(world, server) {
            continue;
        }
        let points = points_per_second(world, server) * interval as i32;
        modify_server_points(world, server, points);
    }
}

fn register_first_server(world: &mut World, client: Entity) {
    if let Some(server) = servers(world, client).first().copied() {
        register_client(world, client, server);
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<TechnologyDatabase>();
    world.register_data_component::<ResearchServer>();
    world.register_data_component::<ResearchClient>();
    world.register_data_component::<ResearchConsole>();
    world.register_data_component::<ResearchPointSource>();
    world.register_ui_message::<ConsoleUnlockTechnology>();
    world.register_ui_message::<ConsoleServerSelection>();
    world.register_ui_message::<ResearchClientServerSelected>();
    world.register_ui_message::<ResearchClientServerDeselected>();
    world.register_ui_message::<ResearchClientSync>();
    if !side.is_server() {
        return;
    }
    // База.
    world.subscribe::<TechnologyDatabase, MapInit>(|world, entity, _| {
        update_technology_cards(world, entity)
    });
    world.subscribe::<TechnologyDatabase, ResearchRegistrationChanged>(|world, entity, event| {
        if event.server.is_some() {
            return;
        }
        if let Some(mut db) = world.get_mut::<TechnologyDatabase>(entity) {
            *db = TechnologyDatabase::default();
        }
    });
    // Сервер.
    world.subscribe::<ResearchServer, ComponentStartup>(|world, server, _| {
        let id = world
            .query::<&ResearchServer>()
            .iter(world)
            .map(|s| s.id)
            .max()
            .unwrap_or(0)
            + 1;
        if let Some(mut component) = world.get_mut::<ResearchServer>(server) {
            component.id = id;
        }
    });
    world.subscribe::<ResearchServer, ComponentShutdown>(|world, server, _| {
        let clients = world
            .get::<ResearchServer>(server)
            .map(|s| s.clients.clone())
            .unwrap_or_default();
        for client in clients {
            unregister_client(world, client);
        }
    });
    world.subscribe::<ResearchServer, TechnologyDatabaseModified>(|world, server, event| {
        let clients = world
            .get::<ResearchServer>(server)
            .map(|s| s.clients.clone())
            .unwrap_or_default();
        for client in clients {
            world.raise(client, event);
        }
    });
    // Клиент.
    world.subscribe::<ResearchClient, MapInit>(|world, client, _| {
        register_first_server(world, client)
    });
    world.subscribe::<ResearchClient, ComponentShutdown>(|world, client, _| {
        unregister_client(world, client)
    });
    world.subscribe::<ResearchClient, BoundUiOpened>(|world, client, _| {
        update_client_interface(world, client)
    });
    world.subscribe::<ResearchClient, BoundUiMessage<ConsoleServerSelection>>(
        |world, client, event| {
            if !crate::power::is_powered(world, client) {
                return;
            }
            let actor = event.actor;
            if world.ui_open_for(client, CLIENT_UI_KEY, actor) {
                world.close_ui(client, CLIENT_UI_KEY, actor);
            } else {
                world.open_ui(client, CLIENT_UI_KEY, actor);
            }
        },
    );
    world.subscribe::<ResearchClient, AnchorStateChanged>(|world, client, event| {
        if event.anchored {
            if client_server(world, client).is_none() {
                register_first_server(world, client);
            }
        } else {
            unregister_client(world, client);
        }
    });
    world.subscribe::<ResearchClient, BoundUiMessage<ResearchClientSync>>(|world, client, _| {
        update_client_interface(world, client)
    });
    world.subscribe::<ResearchClient, BoundUiMessage<ResearchClientServerSelected>>(
        |world, client, event| {
            let id = event.message.server_id;
            // Только сервер со своего грида.
            let Some(server) = servers(world, client)
                .into_iter()
                .find(|s| world.get::<ResearchServer>(*s).is_some_and(|c| c.id == id))
            else {
                return;
            };
            unregister_client(world, client);
            register_client(world, client, server);
        },
    );
    world.subscribe::<ResearchClient, BoundUiMessage<ResearchClientServerDeselected>>(
        |world, client, _| unregister_client(world, client),
    );
    world.subscribe::<ResearchClient, ResearchRegistrationChanged>(|world, client, _| {
        update_client_interface(world, client)
    });
    // Источник очков.
    world.subscribe::<ResearchPointSource, ResearchServerGetPointsPerSecond>(
        |world, source, event| {
            if world
                .get::<ResearchPointSource>(source)
                .is_some_and(|s| s.active)
                && crate::power::is_powered(world, source)
            {
                event.points += world
                    .get::<ResearchPointSource>(source)
                    .unwrap()
                    .points_per_second;
            }
        },
    );
    // Консоль.
    world.subscribe::<ResearchConsole, BoundUiMessage<ConsoleUnlockTechnology>>(
        |world, console, event| {
            let (actor, id) = (event.actor, event.message.id.clone());
            console_unlock(world, console, actor, &id);
        },
    );
    world.subscribe::<ResearchConsole, BeforeActivatableUiOpen>(|world, console, _| {
        sync_client_with_server(world, console)
    });
    world.subscribe::<ResearchConsole, BoundUiOpened>(|world, console, _| {
        update_console_interface(world, console)
    });
    world.subscribe::<ResearchConsole, GotEmagged>(|world, console, event| {
        if interaction_applies(world, console, event) {
            event.handled = true;
        }
    });
    world.subscribe::<ResearchConsole, ResearchServerPointsChanged>(|world, console, _| {
        update_console_interface(world, console)
    });
    world.subscribe::<ResearchConsole, ResearchRegistrationChanged>(|world, console, _| {
        sync_client_with_server(world, console);
        update_console_interface(world, console);
    });
    world.subscribe::<ResearchConsole, TechnologyDatabaseModified>(|world, console, _| {
        sync_client_with_server(world, console);
        update_console_interface(world, console);
    });
    world.subscribe::<ResearchConsole, TechnologyDatabaseSynchronized>(|world, console, _| {
        update_console_interface(world, console)
    });
    world.add_game_systems(Update, update);
}

#[cfg(test)]
mod tests;
