//! Фабрикаторы (лейты): рецепты из постоянных наборов (`staticPacks`) и тех, что добавят
//! подписчики события [`LatheGetRecipes`] (исследования — `dynamicPacks`); очередь партий —
//! материалы списываются сразу при постановке (со скидкой машины), подряд одинаковые
//! рецепты сливаются в одну партию; печать — по одному предмету, только с питанием, время
//! рецепта × ускорение реагентами × множитель машины; готовый предмет появляется на месте
//! машины и сливается со стопками рядом, реагенты наливаются в ёмкость слота или
//! разливаются. Без питания печать прерывается, предмет возвращается в очередь; удаление
//! партии и отмена текущей печати возвращают материалы. Окно (`LatheUiKey.Key`): рецепты,
//! очередь, перестановка, отмена. Разрешённые материалы машины — из всех её возможных
//! рецептов. Горячие машины (`LatheHeatProducing`) раз в секунду греют воздух своей и
//! соседних клеток. Образец — `LatheSystem` (сервер, клиент), `SharedLatheSystem`,
//! `LatheComponent`, `LatheProducingComponent`, `LatheHeatProducingComponent`,
//! `LatheRecipePrototype`, `LatheRecipePackPrototype`, `LatheCategoryPrototype`,
//! `LatheMessages`, `LatheVisuals` SS14 @ 2f4a2aad.
//!
//! Как в SS14: проверка «хватит ли» округляет цену со скидкой вверх, а списание и возврат —
//! вниз, так что машина со скидкой списывает чуть меньше, чем проверяет; при отмене текущей
//! печати возвращается цена одного предмета, хотя его партия могла уже уйти из очереди.
//! Отличие: окно получает запасы материалов в своём состоянии (в SS14 их читает клиент из
//! сетевого `MaterialStorageComponent`). Рецепты наборов исследований (`dynamicPacks`) —
//! открытые в базе технологий машины; машины с `LatheAnnouncing` объявляют по радио о новых
//! рецептах. Образец добавочно — `LatheAnnouncingComponent`. Взломанная электромагнитом
//! машина с `EmagLatheRecipes` открывает рецепты взлома (постоянные и открытые в базе
//! технологий); при сборе недоступных они есть всегда. Нет пока: значков рецептов в окне.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_data::DataNode;
use astrocore_ecs::{
    ComponentStartup, EventWorldExt, GameTime, GameWorldExt, MapInit, RegistryWorldExt, Update,
};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::{ContainerWorldExt, SpawnWorldExt, TileCoord, Transform, TransformWorldExt};
use astrocore_net::AppearanceWorldExt;
use astrocore_prototypes::Prototypes;
use astrocore_ui::{BoundUiMessage, UiWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::activatable_ui::BeforeActivatableUiOpen;
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::emag::{EmagType, Emagged, GotEmagged, check_flag, interaction_applies};
use crate::examine::{Examined, loc};
use crate::fixed_point::FixedPoint2;
use crate::materials::{self, GetMaterialWhitelist, MaterialAmountChanged};
use crate::popups::{PopupType, PopupWorldExt};
use crate::power::PowerChanged;
use crate::solution::{ReagentId, Solution};
use crate::solution_container as containers;
use crate::sprite_specifier::SpriteSpecifier;

/// Ключ окна (`LatheUiKey.Key`).
pub const UI_KEY: &str = "enum.LatheUiKey.Key";
/// Вид «печатает» (`LatheVisuals.IsRunning`).
pub const IS_RUNNING_VISUALS: &str = "enum.LatheVisuals.IsRunning";
/// Вид «принимает» (`LatheVisuals.IsInserting`).
pub const IS_INSERTING_VISUALS: &str = "enum.LatheVisuals.IsInserting";
/// Слой «печатает» (`LatheVisualLayers.IsRunning`).
pub const RUNNING_LAYER: &str = "enum.LatheVisualLayers.IsRunning";
/// Слой питания (`PowerDeviceVisualLayers.Powered`).
pub const POWERED_LAYER: &str = "enum.PowerDeviceVisualLayers.Powered";
/// Предел одной просьбы (`MaxItemsPerRequest`).
pub const MAX_ITEMS_PER_REQUEST: i32 = 10_000;

const RECIPE_KIND: &str = "latheRecipe";
const PACK_KIND: &str = "latheRecipePack";
const CATEGORY_KIND: &str = "latheCategory";

fn one() -> i32 {
    1
}
fn one_f32() -> f32 {
    1.0
}
fn yes() -> bool {
    true
}
fn five_seconds() -> f64 {
    5.0
}
fn thirty_thousand() -> f32 {
    30_000.0
}

/// Партия очереди (`LatheRecipeBatch`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LatheRecipeBatch {
    pub recipe: String,
    #[serde(default)]
    pub items_printed: i32,
    #[serde(default)]
    pub items_requested: i32,
}

impl LatheRecipeBatch {
    pub fn new(recipe: impl Into<String>, items_printed: i32, items_requested: i32) -> Self {
        Self {
            recipe: recipe.into(),
            items_printed,
            items_requested,
        }
    }
}

/// Фабрикатор (`LatheComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Lathe {
    #[serde(default)]
    pub static_packs: Vec<String>,
    #[serde(default)]
    pub dynamic_packs: Vec<String>,
    #[serde(default)]
    pub queue: Vec<LatheRecipeBatch>,
    #[serde(default)]
    pub producing_sound: Option<SoundSpecifier>,
    #[serde(default)]
    pub reagent_output_slot_id: Option<String>,
    #[serde(default = "one")]
    pub default_production_amount: i32,
    #[serde(default)]
    pub idle_state: Option<String>,
    #[serde(default)]
    pub running_state: Option<String>,
    #[serde(default)]
    pub unlit_idle_state: Option<String>,
    #[serde(default)]
    pub unlit_running_state: Option<String>,
    /// Что печатается сейчас (не данные).
    #[serde(skip)]
    pub current_recipe: Option<String>,
    #[serde(default = "one_f32")]
    pub time_multiplier: f32,
    #[serde(default = "one_f32")]
    pub material_use_multiplier: f32,
}

/// Объявлять по радио о новых рецептах (`LatheAnnouncingComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LatheAnnouncing {
    pub channels: Vec<String>,
    #[serde(default = "five_items")]
    pub maximum_items: usize,
}

fn five_items() -> usize {
    5
}

/// Идёт печать (`LatheProducingComponent`). Секунды.
#[derive(Component, Debug, Clone, Copy, PartialEq, Default)]
pub struct LatheProducing {
    pub start_time: f64,
    pub production_length: f64,
}

/// Машина греет воздух при печати (`LatheHeatProducingComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LatheHeatProducing {
    #[serde(default = "thirty_thousand")]
    pub energy_per_second: f32,
    #[serde(default)]
    pub next_second: f64,
}

/// Рецепты взломанной машины (`EmagLatheRecipesComponent`): наборы, которые открывает взлом
/// электромагнитом.
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmagLatheRecipes {
    #[serde(default)]
    pub emag_dynamic_packs: Vec<String>,
    #[serde(default)]
    pub emag_static_packs: Vec<String>,
}

/// Собрать доступные рецепты (`LatheGetRecipesEvent`). На машине.
#[derive(Debug, Clone)]
pub struct LatheGetRecipes {
    pub lathe: Entity,
    pub dynamic_packs: Vec<String>,
    /// Нужны и недоступные (для белого списка материалов).
    pub get_unavailable: bool,
    pub recipes: BTreeSet<String>,
}

/// Началась печать предмета (`LatheStartPrintingEvent`). На машине.
#[derive(Debug, Clone)]
pub struct LatheStartPrinting {
    pub recipe: String,
}

/// Рецепт (`LatheRecipePrototype`). Время — секунды.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LatheRecipe {
    #[serde(skip)]
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub result: Option<String>,
    /// Значок в окне вместо вида результата (`Icon`).
    #[serde(default, deserialize_with = "SpriteSpecifier::deserialize_option")]
    pub icon: Option<SpriteSpecifier>,
    #[serde(default)]
    pub result_reagents: Option<BTreeMap<String, FixedPoint2>>,
    #[serde(
        default = "five_seconds",
        rename = "completetime",
        deserialize_with = "crate::signal_timer::seconds"
    )]
    pub complete_time: f64,
    #[serde(default)]
    pub materials: BTreeMap<String, i32>,
    #[serde(default = "yes")]
    pub apply_material_discount: bool,
    #[serde(default)]
    pub categories: Vec<String>,
}

/// Разобранные рецепты и наборы. Ресурс мира, собирается при первом обращении.
#[derive(Resource, Debug, Clone, Default)]
pub struct LatheRecipes {
    pub recipes: HashMap<String, Arc<LatheRecipe>>,
    /// Рецепты набора вместе с родительскими (`AlwaysPushInheritance`).
    pub packs: HashMap<String, BTreeSet<String>>,
    /// Предмет → рецепты, которые его делают (`InverseRecipes`).
    pub inverse: HashMap<String, Vec<String>>,
}

impl LatheRecipes {
    pub fn build(prototypes: &Prototypes) -> Self {
        let mut result = LatheRecipes::default();
        for id in prototypes.ids(RECIPE_KIND) {
            if prototypes.is_abstract(RECIPE_KIND, id) {
                continue;
            }
            let Some(node) = prototypes.resolved_node(RECIPE_KIND, id) else {
                continue;
            };
            let mut recipe = match astrocore_data::from_node::<LatheRecipe>(node) {
                Ok(recipe) => recipe,
                Err(error) => {
                    eprintln!("фабрикатор: рецепт {id} не разобран: {error}");
                    continue;
                }
            };
            recipe.id = id.to_owned();
            if let Some(item) = &recipe.result {
                result
                    .inverse
                    .entry(item.clone())
                    .or_default()
                    .push(id.to_owned());
            }
            result.recipes.insert(id.to_owned(), Arc::new(recipe));
        }
        for id in prototypes.ids(PACK_KIND) {
            let mut recipes = BTreeSet::new();
            let mut queue = vec![id.to_owned()];
            let mut seen = BTreeSet::new();
            while let Some(next) = queue.pop() {
                if !seen.insert(next.clone()) {
                    continue;
                }
                if let Some(list) = prototypes
                    .resolved_node(PACK_KIND, &next)
                    .and_then(|n| n.get("recipes"))
                    .and_then(DataNode::as_seq)
                {
                    recipes.extend(list.iter().filter_map(DataNode::as_str).map(str::to_owned));
                }
                queue.extend(prototypes.parents(PACK_KIND, &next).iter().cloned());
            }
            result.packs.insert(id.to_owned(), recipes);
        }
        result
    }
}

/// Рецепты мира.
pub fn lathe_recipes(world: &mut World) -> &LatheRecipes {
    if world.get_resource::<LatheRecipes>().is_none() {
        let built = world
            .get_resource::<Prototypes>()
            .map(LatheRecipes::build)
            .unwrap_or_default();
        world.insert_resource(built);
    }
    world.resource::<LatheRecipes>()
}

/// Рецепты без изменения мира (клиентские окна): готовые или собранные заново.
pub fn lathe_recipes_of(world: &World) -> std::borrow::Cow<'_, LatheRecipes> {
    match world.get_resource::<LatheRecipes>() {
        Some(recipes) => std::borrow::Cow::Borrowed(recipes),
        None => std::borrow::Cow::Owned(
            world
                .get_resource::<Prototypes>()
                .map(LatheRecipes::build)
                .unwrap_or_default(),
        ),
    }
}

/// Рецепт по имени.
pub fn recipe(world: &mut World, id: &str) -> Option<Arc<LatheRecipe>> {
    lathe_recipes(world).recipes.get(id).cloned()
}

/// Добавить рецепты наборов (`AddRecipesFromPacks`).
pub fn add_recipes_from_packs(
    recipes: &LatheRecipes,
    into: &mut BTreeSet<String>,
    packs: &[String],
) {
    for pack in packs {
        if let Some(list) = recipes.packs.get(pack) {
            into.extend(list.iter().cloned());
        }
    }
}

/// Открытые рецепты наборов исследований (`AddRecipesFromDynamicPacks`).
pub fn add_recipes_from_dynamic_packs(
    recipes: &LatheRecipes,
    event: &mut LatheGetRecipes,
    unlocked: &BTreeSet<String>,
    packs: &[String],
) {
    for pack in packs {
        for recipe in recipes.packs.get(pack).into_iter().flatten() {
            if event.get_unavailable || unlocked.contains(recipe) {
                event.recipes.insert(recipe.clone());
            }
        }
    }
}

/// Все рецепты, которые машина когда-нибудь сможет делать (`GetAllPossibleRecipes`).
pub fn all_possible_recipes(recipes: &LatheRecipes, lathe: &Lathe) -> BTreeSet<String> {
    let mut result = BTreeSet::new();
    add_recipes_from_packs(recipes, &mut result, &lathe.static_packs);
    add_recipes_from_packs(recipes, &mut result, &lathe.dynamic_packs);
    result
}

/// Рецепты, которые делают предмет (`TryGetRecipesFromEntity`).
pub fn recipes_from_entity(world: &mut World, prototype: &str) -> Vec<Arc<LatheRecipe>> {
    let recipes = lathe_recipes(world);
    recipes
        .inverse
        .get(prototype)
        .into_iter()
        .flatten()
        .filter_map(|id| recipes.recipes.get(id).cloned())
        .collect()
}

/// Цена со скидкой для проверки (`AdjustMaterial`): вверх.
pub fn adjust_material(original: i32, reduce: bool, multiplier: f32) -> i32 {
    if reduce {
        (original as f32 * multiplier).ceil() as i32
    } else {
        original
    }
}

/// Цена со скидкой для списания (`GetAdjustedAmount`): вниз. Как в SS14.
fn adjusted_amount(lathe: &Lathe, recipe: &LatheRecipe) -> Vec<(String, i32)> {
    recipe
        .materials
        .iter()
        .map(|(material, &amount)| {
            let adjusted = if recipe.apply_material_discount {
                (amount as f32 * lathe.material_use_multiplier) as i32
            } else {
                amount
            };
            (material.clone(), adjusted)
        })
        .collect()
}

/// Хватит ли материалов (`HasMaterials`).
pub fn has_materials(
    materials: &BTreeMap<String, i32>,
    recipe: &LatheRecipe,
    multiplier: f32,
    amount: i32,
) -> bool {
    recipe.materials.iter().all(|(material, &needed)| {
        let Some(&available) = materials.get(material) else {
            return false;
        };
        let adjusted = adjust_material(needed, recipe.apply_material_discount, multiplier);
        available >= adjusted * amount
    })
}

/// Доступные рецепты (`GetAvailableRecipes`).
pub fn available_recipes(world: &mut World, lathe: Entity, get_unavailable: bool) -> Vec<String> {
    let Some(component) = world.get::<Lathe>(lathe).cloned() else {
        return Vec::new();
    };
    let mut recipes = BTreeSet::new();
    add_recipes_from_packs(lathe_recipes(world), &mut recipes, &component.static_packs);
    let mut event = LatheGetRecipes {
        lathe,
        dynamic_packs: component.dynamic_packs,
        get_unavailable,
        recipes,
    };
    world.raise(lathe, &mut event);
    event.recipes.into_iter().collect()
}

/// Есть ли рецепт у машины (`HasRecipe` сервера).
fn has_recipe(world: &mut World, lathe: Entity, recipe: &str) -> bool {
    available_recipes(world, lathe, false)
        .iter()
        .any(|r| r == recipe)
}

/// Можно ли сделать (`CanProduce`).
pub fn can_produce(world: &mut World, lathe: Entity, recipe: &LatheRecipe, amount: i32) -> bool {
    let Some(multiplier) = world.get::<Lathe>(lathe).map(|l| l.material_use_multiplier) else {
        return false;
    };
    if !has_recipe(world, lathe, &recipe.id) || amount <= 0 {
        return false;
    }
    let stored = materials::stored_materials(world, lathe, false);
    has_materials(&stored, recipe, multiplier, amount)
}

/// Название рецепта (`GetRecipeName`).
pub fn recipe_name(world: &World, recipe: &LatheRecipe) -> String {
    if let Some(name) = recipe.name.as_deref().filter(|n| !n.trim().is_empty()) {
        return loc(world, name, &[]);
    }
    if let Some(result) = &recipe.result {
        return prototype_text(world, result).0;
    }
    if let Some(reagents) = &recipe.result_reagents {
        let catalog = crate::solution::reagents_of(world);
        let items: Vec<String> = reagents
            .iter()
            .map(|(reagent, amount)| {
                let name = catalog
                    .get(reagent)
                    .map_or_else(|| reagent.clone(), |r| loc(world, &r.name, &[]));
                loc(
                    world,
                    "lathe-menu-result-reagent-display",
                    &[
                        ("reagent", LocArg::from(name)),
                        ("amount", LocArg::from(amount.to_string())),
                    ],
                )
            })
            .collect();
        return crate::tools::format_list(world, &items);
    }
    String::new()
}

/// Описание рецепта (`GetRecipeDescription`).
pub fn recipe_description(world: &World, recipe: &LatheRecipe) -> String {
    if let Some(description) = recipe
        .description
        .as_deref()
        .filter(|d| !d.trim().is_empty())
    {
        return loc(world, description, &[]);
    }
    if let Some(result) = &recipe.result {
        return prototype_text(world, result).1;
    }
    // Описания реагентов не складываются: берётся первое.
    if let Some((reagent, _)) = recipe.result_reagents.iter().flatten().next() {
        return crate::solution::reagents_of(world)
            .get(reagent)
            .map_or_else(String::new, |r| loc(world, &r.desc, &[]));
    }
    String::new()
}

/// Название и описание прототипа сущности.
fn prototype_text(world: &World, id: &str) -> (String, String) {
    let text = world
        .get_resource::<astrocore_loc::EntityNames>()
        .and_then(|names| names.get(id));
    (
        text.and_then(|t| t.name.clone())
            .unwrap_or_else(|| id.to_owned()),
        text.and_then(|t| t.description.clone()).unwrap_or_default(),
    )
}

/// Название категории (`LatheCategoryPrototype.Name`).
pub fn category_name(world: &World, id: &str) -> String {
    let key = world
        .get_resource::<Prototypes>()
        .and_then(|p| p.resolved_node(CATEGORY_KIND, id))
        .and_then(|node| node.get("name"))
        .and_then(DataNode::as_str)
        .map(str::to_owned);
    match key {
        Some(key) => loc(world, &key, &[]),
        None => id.to_owned(),
    }
}

/// Поставить в очередь (`TryAddToQueue`): материалы списываются сразу.
pub fn try_add_to_queue(
    world: &mut World,
    lathe: Entity,
    recipe: &LatheRecipe,
    quantity: i32,
) -> bool {
    if world.get::<Lathe>(lathe).is_none() || quantity <= 0 {
        return false;
    }
    let quantity = quantity.min(MAX_ITEMS_PER_REQUEST);
    if !can_produce(world, lathe, recipe, quantity) {
        return false;
    }
    let component = world.get::<Lathe>(lathe).cloned().expect("проверено");
    for (material, amount) in adjusted_amount(&component, recipe) {
        materials::try_change_material_amount(world, lathe, &material, -amount * quantity, false);
    }
    let mut component = world.get_mut::<Lathe>(lathe).expect("проверено");
    match component.queue.last_mut() {
        Some(last) if last.recipe == recipe.id => last.items_requested += quantity,
        _ => component
            .queue
            .push(LatheRecipeBatch::new(recipe.id.clone(), 0, quantity)),
    }
    true
}

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

/// Начать печать следующего (`TryStartProducing`): нужно питание.
pub fn try_start_producing(world: &mut World, lathe: Entity) -> bool {
    let Some(component) = world.get::<Lathe>(lathe).cloned() else {
        return false;
    };
    if component.current_recipe.is_some()
        || component.queue.is_empty()
        || !crate::power::is_powered(world, lathe)
    {
        return false;
    }
    let recipe_id = {
        let mut component = world.get_mut::<Lathe>(lathe).expect("проверено");
        let batch = &mut component.queue[0];
        batch.items_printed += 1;
        let recipe = batch.recipe.clone();
        // Проверка на переполнение — как в SS14.
        if batch.items_printed >= batch.items_requested || batch.items_printed < 0 {
            component.queue.remove(0);
        }
        recipe
    };
    let Some(recipe) = recipe(world, &recipe_id) else {
        return false;
    };
    let time = crate::reagent_speed::apply_speed(world, lathe, recipe.complete_time)
        * f64::from(component.time_multiplier);
    let start = now(world);
    world.entity_mut(lathe).insert(LatheProducing {
        start_time: start,
        production_length: time,
    });
    if let Some(mut component) = world.get_mut::<Lathe>(lathe) {
        component.current_recipe = Some(recipe_id.clone());
    }
    world.raise(lathe, &mut LatheStartPrinting { recipe: recipe_id });
    if let Some(sound) = &component.producing_sound {
        world.play_entity(sound, lathe, None);
    }
    update_running_appearance(world, lathe, true);
    update_user_interface_state(world, lathe);
    if time == 0.0 {
        finish_producing(world, lathe);
    }
    true
}

/// Готово (`FinishProducing`): предмет и реагенты, затем следующий.
pub fn finish_producing(world: &mut World, lathe: Entity) {
    let Some(component) = world.get::<Lathe>(lathe).cloned() else {
        return;
    };
    if world.get::<LatheProducing>(lathe).is_none() {
        return;
    }
    if let Some(current) = component
        .current_recipe
        .as_deref()
        .and_then(|id| recipe(world, id))
    {
        if let Some(result) = &current.result
            && let Some(at) = world.coordinates(lathe)
            && let Ok(spawned) = world.spawn_attached(result, at)
        {
            crate::stack::try_merge_to_contacts(world, spawned);
        }
        if let (Some(reagents), Some(slot)) =
            (&current.result_reagents, &component.reagent_output_slot_id)
        {
            let to_add = Solution::from_reagents(
                reagents
                    .iter()
                    .map(|(reagent, amount)| (ReagentId::new(reagent), *amount)),
            );
            // В ёмкость слота, если она есть, иначе — на пол.
            let target = world
                .container(lathe, slot)
                .filter(|c| c.entities().len() == 1)
                .map(|c| c.entities()[0]);
            match target.and_then(|t| containers::fits_in_dispenser_solution(world, t)) {
                Some(solution) => {
                    containers::add_solution(world, solution, &to_add);
                }
                None => {
                    let name = LocArg::from(world.entity_arg(lathe));
                    let text = loc(
                        world,
                        "lathe-reagent-dispense-no-container",
                        &[("name", name)],
                    );
                    world.popup_entity(&text, lathe, PopupType::Small);
                    crate::puddle::try_spill_at_entity(world, lathe, &to_add, true);
                }
            }
        }
    }
    if let Some(mut component) = world.get_mut::<Lathe>(lathe) {
        component.current_recipe = None;
    }
    let start = now(world);
    if let Some(mut producing) = world.get_mut::<LatheProducing>(lathe) {
        producing.start_time = start;
    }
    if !try_start_producing(world, lathe) {
        world.entity_mut(lathe).remove::<LatheProducing>();
        update_user_interface_state(world, lathe);
        update_running_appearance(world, lathe, false);
    }
}

/// Состояние окна (`LatheUpdateState`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LatheUpdateState {
    pub recipes: Vec<String>,
    pub queue: Vec<LatheRecipeBatch>,
    pub currently_producing: Option<String>,
    /// Запасы материалов с подключёнными хранилищами. Отличие от SS14 (см. модуль).
    pub materials: BTreeMap<String, i32>,
}

/// Обновить окно (`UpdateUserInterfaceState`).
pub fn update_user_interface_state(world: &mut World, lathe: Entity) {
    let Some(component) = world.get::<Lathe>(lathe).cloned() else {
        return;
    };
    let producing = component
        .current_recipe
        .clone()
        .or_else(|| component.queue.first().map(|b| b.recipe.clone()));
    let state = LatheUpdateState {
        recipes: available_recipes(world, lathe, false),
        queue: component.queue,
        currently_producing: producing,
        materials: materials::stored_materials(world, lathe, false),
    };
    world.set_ui_state(lathe, UI_KEY, &state);
}

fn update_running_appearance(world: &mut World, lathe: Entity, running: bool) {
    world.set_appearance(lathe, IS_RUNNING_VISUALS, running);
}

/// Вернуть материалы текущей печати (`RefundCurrentRecipe`).
fn refund_current_recipe(world: &mut World, lathe: Entity) {
    let Some(component) = world.get::<Lathe>(lathe).cloned() else {
        return;
    };
    let Some(recipe) = component
        .current_recipe
        .as_deref()
        .and_then(|id| recipe(world, id))
    else {
        return;
    };
    for (material, amount) in adjusted_amount(&component, &recipe) {
        materials::try_change_material_amount(world, lathe, &material, amount, false);
    }
}

/// Вернуть материалы недопечатанной части партии (`RefundBatch`).
fn refund_batch(world: &mut World, lathe: Entity, batch: &LatheRecipeBatch) {
    let Some(component) = world.get::<Lathe>(lathe).cloned() else {
        return;
    };
    let Some(recipe) = recipe(world, &batch.recipe) else {
        return;
    };
    let delta = batch.items_requested - batch.items_printed;
    for (material, amount) in adjusted_amount(&component, &recipe) {
        materials::try_change_material_amount(world, lathe, &material, amount * delta, false);
    }
}

/// Прервать печать: предмет возвращается в очередь (`AbortProduction`).
pub fn abort_production(world: &mut World, lathe: Entity) {
    let Some(mut component) = world.get_mut::<Lathe>(lathe) else {
        return;
    };
    if let Some(current) = component.current_recipe.take() {
        match component.queue.first_mut() {
            // Сверху другой рецепт — своя партия на один предмет.
            Some(batch) if batch.recipe != current => {
                component
                    .queue
                    .insert(0, LatheRecipeBatch::new(current, 0, 1));
            }
            // Партия начата — минус напечатанный.
            Some(batch) if batch.items_printed > 0 => batch.items_printed -= 1,
            // Партия не начата — плюс заказанный.
            Some(batch) => batch.items_requested += 1,
            None => component
                .queue
                .insert(0, LatheRecipeBatch::new(current, 0, 1)),
        }
    }
    world.entity_mut(lathe).remove::<LatheProducing>();
    update_user_interface_state(world, lathe);
    update_running_appearance(world, lathe, false);
}

/// Поставить в очередь (`LatheQueueRecipeMessage`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LatheQueueRecipe {
    pub id: String,
    pub quantity: i32,
}

/// Прислать состояние (`LatheSyncRequestMessage`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LatheSyncRequest;

/// Удалить партию (`LatheDeleteRequestMessage`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LatheDeleteRequest {
    pub index: i32,
}

/// Передвинуть партию (`LatheMoveRequestMessage`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LatheMoveRequest {
    pub index: i32,
    pub change: i32,
}

/// Отменить текущую печать (`LatheAbortFabricationMessage`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LatheAbortFabrication;

fn log_action(world: &mut World, actor: Entity, lathe: Entity, what: String) {
    let text = format!(
        "{} {what} at {}",
        world.entity_name(actor),
        world.entity_name(lathe)
    );
    add_admin_log(world, LogType::Action, LogImpact::Low, &text, &[], &[]);
}

fn on_queue_recipe(world: &mut World, lathe: Entity, actor: Entity, message: &LatheQueueRecipe) {
    if let Some(recipe) = recipe(world, &message.id)
        && try_add_to_queue(world, lathe, &recipe, message.quantity)
    {
        let name = recipe_name(world, &recipe);
        log_action(
            world,
            actor,
            lathe,
            format!("queued {} {name}", message.quantity),
        );
    }
    try_start_producing(world, lathe);
    update_user_interface_state(world, lathe);
}

/// Удалить партию по номеру с возвратом материалов (`OnLatheDeleteRequestMessage`).
pub fn delete_batch(world: &mut World, lathe: Entity, actor: Option<Entity>, index: i32) {
    let Some(component) = world.get::<Lathe>(lathe) else {
        return;
    };
    if index < 0 || index as usize >= component.queue.len() {
        return;
    }
    let batch = component.queue[index as usize].clone();
    if let Some(actor) = actor {
        let name = recipe(world, &batch.recipe)
            .map(|r| recipe_name(world, &r))
            .unwrap_or_default();
        log_action(
            world,
            actor,
            lathe,
            format!(
                "deleted a lathe job for ({}/{}) {name}",
                batch.items_printed, batch.items_requested
            ),
        );
    }
    refund_batch(world, lathe, &batch);
    if let Some(mut component) = world.get_mut::<Lathe>(lathe) {
        component.queue.remove(index as usize);
    }
    update_user_interface_state(world, lathe);
}

/// Передвинуть партию (`OnLatheMoveRequestMessage`).
pub fn move_batch(world: &mut World, lathe: Entity, index: i32, change: i32) {
    let Some(mut component) = world.get_mut::<Lathe>(lathe) else {
        return;
    };
    let count = component.queue.len() as i32;
    if change == 0 || index < 0 || index >= count {
        return;
    }
    // Новое место — в пределах очереди.
    let new_index = index + change;
    if new_index < 0 || new_index >= count {
        return;
    }
    let batch = component.queue.remove(index as usize);
    component.queue.insert(new_index as usize, batch);
    update_user_interface_state(world, lathe);
}

/// Отменить текущую печать с возвратом (`OnLatheAbortFabricationMessage`).
pub fn abort_fabrication(world: &mut World, lathe: Entity, actor: Option<Entity>) {
    let Some(current) = world
        .get::<Lathe>(lathe)
        .and_then(|l| l.current_recipe.clone())
    else {
        return;
    };
    if let Some(actor) = actor {
        let name = recipe(world, &current)
            .map(|r| recipe_name(world, &r))
            .unwrap_or_default();
        log_action(world, actor, lathe, format!("aborted printing {name}"));
    }
    refund_current_recipe(world, lathe);
    if let Some(mut component) = world.get_mut::<Lathe>(lathe) {
        component.current_recipe = None;
    }
    finish_producing(world, lathe);
}

/// Разрешённые материалы — из всех возможных рецептов (`OnGetWhitelist`).
fn on_get_whitelist(world: &mut World, lathe: Entity, event: &mut GetMaterialWhitelist) {
    let ids = available_recipes(world, lathe, true);
    let recipes = lathe_recipes(world);
    let mut whitelist: Vec<String> = Vec::new();
    for id in ids {
        let Some(recipe) = recipes.recipes.get(&id) else {
            continue;
        };
        for material in recipe.materials.keys() {
            if !whitelist.contains(material) {
                whitelist.push(material.clone());
            }
        }
    }
    for material in whitelist {
        if !event.whitelist.contains(&material) {
            event.whitelist.push(material);
        }
    }
}

/// Тепло горячих машин раз в секунду: поровну на свою и соседние клетки.
fn produce_heat(world: &mut World) {
    let current = now(world);
    let machines: Vec<(Entity, f32)> = world
        .query::<(Entity, &LatheHeatProducing, &LatheProducing)>()
        .iter(world)
        .filter(|(_, heat, _)| current >= heat.next_second)
        .map(|(entity, heat, _)| (entity, heat.energy_per_second))
        .collect();
    for (entity, energy) in machines {
        if let Some(mut heat) = world.get_mut::<LatheHeatProducing>(entity) {
            heat.next_second += 1.0;
        }
        let Some(transform) = world.get::<Transform>(entity) else {
            continue;
        };
        // Вне грида — воздух карты, космос не нагреть.
        let Some(grid) = transform.grid() else {
            continue;
        };
        let cell = TileCoord::containing(transform.local_position(), transform.level());
        heat_tiles(world, grid, cell, energy);
    }
}

/// Тепло своей клетке (с пробуждением) и соседям (`GetTileMixture` и
/// `GetAdjacentTileMixtures`: в SS14 у соседей пробуждение не работает — как в SS14).
fn heat_tiles(world: &mut World, grid: Entity, cell: TileCoord, energy: f32) {
    let data = crate::atmos::gas_data(world);
    let Some(mut atmos) = world.get_mut::<crate::atmos::GridAtmosphere>(grid) else {
        return;
    };
    let Some(index) = atmos.tile_index(cell) else {
        return;
    };
    let own = atmos.tile(index).air.is_some().then_some(index);
    let mut tiles: Vec<u32> = own.into_iter().collect();
    for adjacent in atmos.tile(index).adjacent.into_iter().flatten() {
        if atmos.tile(adjacent).air.is_some() {
            tiles.push(adjacent);
        }
    }
    if tiles.is_empty() {
        return;
    }
    let per_tile = energy / tiles.len() as f32;
    for tile in tiles {
        if let Some(air) = atmos.tile_mut(tile).air.as_mut() {
            crate::atmos_portables::add_heat(&data, air, per_tile);
        }
    }
    if let Some(index) = own {
        crate::atmos::sim::add_active_tile(&mut atmos, index);
    }
}

/// Печать и тепло (`Update`).
fn update(world: &mut World) {
    let current = now(world);
    let done: Vec<Entity> = world
        .query::<(Entity, &LatheProducing, &Lathe)>()
        .iter(world)
        .filter(|(_, producing, lathe)| {
            lathe.current_recipe.is_some()
                && current - producing.start_time >= producing.production_length
        })
        .map(|(entity, _, _)| entity)
        .collect();
    for lathe in done {
        finish_producing(world, lathe);
    }
    produce_heat(world);
}

/// Объявить новые рецепты по радио (`OnTechnologyDatabaseModified`): не больше
/// `maximum_items` названий, остальные — числом.
fn announce_recipes(world: &mut World, lathe: Entity, newly: &[String]) {
    let Some(announcing) = world.get::<LatheAnnouncing>(lathe).cloned() else {
        return;
    };
    if world.get::<Lathe>(lathe).is_none() {
        return;
    }
    let potential = available_recipes(world, lathe, false);
    let mut names = Vec::new();
    for id in newly {
        if !potential.contains(id) {
            continue;
        }
        let Some(recipe) = recipe(world, id) else {
            continue;
        };
        let item = recipe_name(world, &recipe);
        names.push(loc(
            world,
            "lathe-unlock-recipe-radio-broadcast-item",
            &[("item", LocArg::from(item))],
        ));
    }
    if names.is_empty() {
        return;
    }
    let message = if names.len() > announcing.maximum_items {
        let items = crate::tools::format_list(world, &names[..announcing.maximum_items]);
        loc(
            world,
            "lathe-unlock-recipe-radio-broadcast-overflow",
            &[
                ("items", LocArg::from(items)),
                ("count", LocArg::from(names.len())),
            ],
        )
    } else {
        let items = crate::tools::format_list(world, &names);
        loc(
            world,
            "lathe-unlock-recipe-radio-broadcast",
            &[("items", LocArg::from(items))],
        )
    };
    for channel in &announcing.channels {
        crate::radio::send_radio_message(world, lathe, &message, channel, lathe, false);
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Lathe>();
    world.register_data_component::<LatheAnnouncing>();
    world.register_data_component::<LatheHeatProducing>();
    world.register_data_component::<EmagLatheRecipes>();
    world.register_ui_message::<LatheQueueRecipe>();
    world.register_ui_message::<LatheSyncRequest>();
    world.register_ui_message::<LatheDeleteRequest>();
    world.register_ui_message::<LatheMoveRequest>();
    world.register_ui_message::<LatheAbortFabrication>();
    world.subscribe::<Lathe, Examined>(|world, lathe, event| {
        if event.is_in_details_range
            && world
                .get::<Lathe>(lathe)
                .is_some_and(|l| l.reagent_output_slot_id.is_some())
        {
            let text = loc(world, "lathe-menu-reagent-slot-examine", &[]);
            event.push_markup(text, 0);
        }
    });
    if !side.is_server() {
        return;
    }
    world.subscribe::<Lathe, GetMaterialWhitelist>(on_get_whitelist);
    // Вид нужно задать сразу, иначе слои ломаются.
    world.subscribe::<Lathe, MapInit>(|world, lathe, _| {
        world.set_appearance(lathe, IS_INSERTING_VISUALS, false);
        world.set_appearance(lathe, IS_RUNNING_VISUALS, false);
        materials::update_material_whitelist(world, lathe);
    });
    world.subscribe::<Lathe, PowerChanged>(|world, lathe, event| {
        if event.powered {
            try_start_producing(world, lathe);
        } else {
            abort_production(world, lathe);
        }
    });
    world.subscribe::<Lathe, BeforeActivatableUiOpen>(|world, lathe, _| {
        update_user_interface_state(world, lathe)
    });
    world.subscribe::<Lathe, MaterialAmountChanged>(|world, lathe, _| {
        update_user_interface_state(world, lathe)
    });
    world.subscribe::<LatheHeatProducing, LatheStartPrinting>(|world, entity, _| {
        let current = now(world);
        if let Some(mut heat) = world.get_mut::<LatheHeatProducing>(entity) {
            heat.next_second = current;
        }
    });
    world.subscribe::<Lathe, BoundUiMessage<LatheQueueRecipe>>(|world, lathe, event| {
        let (actor, message) = (event.actor, event.message.clone());
        on_queue_recipe(world, lathe, actor, &message);
    });
    world.subscribe::<Lathe, BoundUiMessage<LatheSyncRequest>>(|world, lathe, _| {
        update_user_interface_state(world, lathe)
    });
    world.subscribe::<Lathe, BoundUiMessage<LatheDeleteRequest>>(|world, lathe, event| {
        let (actor, index) = (event.actor, event.message.index);
        delete_batch(world, lathe, Some(actor), index);
    });
    world.subscribe::<Lathe, BoundUiMessage<LatheMoveRequest>>(|world, lathe, event| {
        let message = event.message;
        move_batch(world, lathe, message.index, message.change);
    });
    world.subscribe::<Lathe, BoundUiMessage<LatheAbortFabrication>>(|world, lathe, event| {
        let actor = event.actor;
        abort_fabrication(world, lathe, Some(actor));
    });
    // Рецепты исследований — из базы технологий самой машины (`OnGetRecipes`).
    world.subscribe::<crate::research::TechnologyDatabase, LatheGetRecipes>(
        |world, entity, event| {
            if entity != event.lathe {
                return;
            }
            let Some(unlocked) = world
                .get::<crate::research::TechnologyDatabase>(entity)
                .map(|db| db.unlocked_recipes.iter().cloned().collect::<BTreeSet<_>>())
            else {
                return;
            };
            let packs = event.dynamic_packs.clone();
            add_recipes_from_dynamic_packs(lathe_recipes(world), event, &unlocked, &packs);
        },
    );
    world.subscribe::<EmagLatheRecipes, GotEmagged>(|world, lathe, event| {
        if interaction_applies(world, lathe, event) {
            event.handled = true;
        }
    });
    // Рецепты взлома — у взломанной машины или при сборе недоступных (`GetEmagLatheRecipes`).
    world.subscribe::<EmagLatheRecipes, LatheGetRecipes>(|world, lathe, event| {
        if lathe != event.lathe {
            return;
        }
        if !event.get_unavailable && !check_flag(world, lathe, EmagType::INTERACTION) {
            return;
        }
        let Some(component) = world.get::<EmagLatheRecipes>(lathe).cloned() else {
            return;
        };
        add_recipes_from_packs(
            lathe_recipes(world),
            &mut event.recipes,
            &component.emag_static_packs,
        );
        let Some(unlocked) = world
            .get::<crate::research::TechnologyDatabase>(lathe)
            .map(|db| db.unlocked_recipes.iter().cloned().collect::<BTreeSet<_>>())
        else {
            return;
        };
        add_recipes_from_dynamic_packs(
            lathe_recipes(world),
            event,
            &unlocked,
            &component.emag_dynamic_packs,
        );
    });
    world.subscribe::<Emagged, ComponentStartup>(|world, entity, _| {
        if world.get::<Lathe>(entity).is_some() {
            update_user_interface_state(world, entity);
        }
    });
    world.subscribe::<Lathe, crate::research::TechnologyDatabaseModified>(|world, lathe, _| {
        update_user_interface_state(world, lathe)
    });
    world.subscribe::<LatheAnnouncing, crate::research::TechnologyDatabaseModified>(
        |world, lathe, event| {
            if let Some(newly) = event.newly_unlocked_recipes.clone() {
                announce_recipes(world, lathe, &newly);
            }
        },
    );
    world.subscribe::<Lathe, crate::research::ResearchRegistrationChanged>(|world, lathe, _| {
        update_user_interface_state(world, lathe)
    });
    world.add_game_systems(Update, update);
}

#[cfg(test)]
mod tests;
