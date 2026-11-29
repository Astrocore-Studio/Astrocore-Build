//! Микроволновка: в неё кладут предметы (не больше вместимости и размера), окно выбирает время
//! (0 — «мгновенно», шаг 5 с, не больше предела), запуск по кнопке или сигналу порта `On`. На
//! старте каждый предмет получает событие «его греют» (карта доступа может сгореть, сломать
//! печь или получить новый доступ), металл вызывает сбои (каждую секунду шанс взрыва), пластик
//! превращается в горелую массу; по ингредиентам выбирается рецепт (тайные рецепты машины —
//! раньше, затем по приоритету и сложности), который укладывается во время целое число раз.
//! Пока греет, содержимое нагревается раз в секунду, реакции с реагентами рецепта не идут;
//! в конце ингредиенты рецепта списываются (сначала целые предметы, потом стопки, потом
//! реагенты), появляются порции блюда, звенит звонок, всё выгружается. Без питания, при поломке
//! и откреплении печь останавливается и выгружает содержимое. Образец — `MicrowaveSystem` (с
//! `API`, `Active`, `Container`, `Cooking`, `Recipes`, `UI`), `ServerMicrowaveSystem`,
//! `MicrowaveComponent`, `ActiveMicrowaveComponent`, `ActivelyMicrowavedComponent`,
//! `FoodRecipeProviderComponent`, `MicrowaveMealRecipePrototype`, `CookingIngredients`,
//! `RecipeSystem`, `BeingMicrowavedEvent`, `GetSecretRecipesEvent`, `IdCardSystem.OnMicrowaved`
//! SS14 @ 2f4a2aad.
//!
//! Как в SS14: при равных приоритете и сложности рецепт выбирается по порядку прототипов;
//! распознавание учитывает все предметы, стопки и реагенты разом, а списание идёт по порядку,
//! поэтому печь может «найти» больше ингредиентов, чем потом спишет. Нет пока: молний при
//! сбое (`ShootRandomLightnings`), самоубийства головой в печи (`SuicideByEnvironment`),
//! очистки плат машины при взрыве, отмены температурных шагов строительства, реакций
//! пИИ, диска ядерной бомбы, батарей и артефактов на нагрев.

use std::collections::BTreeMap;
use std::sync::Arc;

use astrocore_audio::{AudioParams, AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{
    ComponentInit, EventWorldExt, GameTime, GameWorldExt, LifecycleWorldExt, MapInit, MetaData,
    RegistryWorldExt, Update,
};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::{
    AnchorStateChanged, ContainerIsInsertingAttempt, ContainerKind, ContainerWorldExt,
    EntInsertedIntoContainer, EntRemovedFromContainer, SpawnWorldExt, TransformWorldExt,
};
use astrocore_net::{AppearanceWorldExt, NetEntities, NetEntity};
use astrocore_prototypes::Prototypes;
use astrocore_ui::{BoundUiMessage, BoundUiOpened, UiWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::destructible::Broken;
use crate::device_linking::SignalReceived;
use crate::examine::loc;
use crate::fixed_point::FixedPoint2;
use crate::hands::HandsWorldExt;
use crate::interaction::InteractUsing;
use crate::popups::{PopupType, PopupWorldExt};
use crate::power::PowerChanged;
use crate::reactions::ReactionAttempt;
use crate::solution_container::{self as containers, SolutionComponent};
use crate::stack::{Stack, StackWorldExt};
use crate::whitelist::EntityWhitelist;

/// Ключ окна (`MicrowaveUiKey.Key`).
pub const UI_KEY: &str = "enum.MicrowaveUiKey.Key";
/// Ключ вида (`PowerDeviceVisuals.VisualState`).
pub const VISUAL_STATE: &str = "enum.PowerDeviceVisuals.VisualState";
/// Состояния вида (`MicrowaveVisualState`).
pub const IDLE: &str = "Idle";
pub const COOKING: &str = "Cooking";
pub const BROKEN: &str = "Broken";

fn one() -> f32 {
    1.0
}
fn hundred() -> f32 {
    100.0
}
fn failure_result() -> String {
    "FoodBadRecipe".into()
}
fn begin_sound() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Machines/microwave_start_beep.ogg")
}
fn done_sound() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Machines/microwave_done_beep.ogg")
}
fn click_sound() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Machines/machine_switch.ogg").with_params(AudioParams {
        volume: -2.0,
        ..AudioParams::default()
    })
}
fn looping_sound() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Machines/microwave_loop.ogg")
}
fn on_port() -> String {
    "On".into()
}
fn thirty() -> u32 {
    30
}
fn boiling() -> f32 {
    373.15
}
fn container_id() -> String {
    "microwave_entity_container".into()
}
fn ten() -> usize {
    10
}
fn normal() -> String {
    "Normal".into()
}
fn one_second() -> f64 {
    1.0
}
fn explosion_chance() -> f32 {
    0.1
}
fn lightning_chance() -> f32 {
    0.75
}
fn yes() -> bool {
    true
}
fn metal() -> Option<EntityWhitelist> {
    Some(EntityWhitelist {
        tags: Some(vec!["Metal".into()]),
        ..EntityWhitelist::default()
    })
}
fn plastic() -> Option<EntityWhitelist> {
    Some(EntityWhitelist {
        tags: Some(vec!["Plastic".into()]),
        ..EntityWhitelist::default()
    })
}
fn spark() -> String {
    "Spark".into()
}

/// Микроволновка (`MicrowaveComponent`). Времена — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Microwave {
    #[serde(default = "one")]
    pub cook_time_multiplier: f32,
    #[serde(default = "hundred")]
    pub delta_heat: f32,
    #[serde(default = "hundred")]
    pub object_heat_multiplier: f32,
    #[serde(default = "failure_result")]
    pub failure_result: String,
    #[serde(default = "begin_sound")]
    pub begin_cooking_sound: SoundSpecifier,
    #[serde(default = "done_sound")]
    pub food_done_sound: SoundSpecifier,
    #[serde(default = "click_sound")]
    pub click_sound: SoundSpecifier,
    #[serde(default = "looping_sound")]
    pub looping_sound: SoundSpecifier,
    #[serde(default)]
    pub broken: bool,
    #[serde(default = "on_port")]
    pub on_port: String,
    #[serde(default)]
    pub current_cook_timer_time: u32,
    #[serde(default)]
    pub current_cook_time_button_index: i32,
    #[serde(default = "thirty")]
    pub max_cook_time: u32,
    #[serde(default = "boiling")]
    pub temperature_upper_threshold: f32,
    #[serde(default = "container_id")]
    pub container_id: String,
    #[serde(default = "ten")]
    pub capacity: usize,
    #[serde(default = "normal")]
    pub max_item_size: String,
    #[serde(default = "one_second")]
    pub malfunction_interval: f64,
    #[serde(default = "one_second")]
    pub update_interval: f64,
    #[serde(default = "explosion_chance")]
    pub explosion_chance: f32,
    #[serde(default = "lightning_chance")]
    pub lightning_chance: f32,
    #[serde(default = "yes")]
    pub can_microwave_ids_safely: bool,
    #[serde(default = "metal")]
    pub malfunction_when_cooked_whitelist: Option<EntityWhitelist>,
    #[serde(default = "plastic")]
    pub burn_when_cooked_whitelist: Option<EntityWhitelist>,
    #[serde(default = "spark")]
    pub malfunction_spark: String,
}

/// Рецепт и сколько порций (`PortionedRecipe`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortionedRecipe {
    pub recipe: String,
    pub count: u32,
}

/// Печь греет (`ActiveMicrowaveComponent`). Времена — секунды времени игры.
#[derive(Component, Debug, Clone, PartialEq, Default)]
pub struct ActiveMicrowave {
    pub malfunctioning: bool,
    pub portioned_recipe: Option<PortionedRecipe>,
    pub total_time: f32,
    pub cook_time_end: f64,
    pub last_cook_updated: f64,
    pub next_cook_update: f64,
    pub next_malfunction: f64,
}

/// Предмет греется (`ActivelyMicrowavedComponent`).
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct ActivelyMicrowaved {
    pub microwave: Entity,
}

/// Тайные рецепты машины (`FoodRecipeProviderComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FoodRecipeProvider {
    #[serde(default)]
    pub provided_recipes: Vec<String>,
}

/// Предмет греют (`BeingMicrowavedEvent`). На предмете; `handled` останавливает запуск.
#[derive(Debug, Clone, Copy)]
pub struct BeingMicrowaved {
    pub microwave: Entity,
    pub user: Option<Entity>,
    pub handled: bool,
}

/// Тайные рецепты машины (`GetSecretRecipesEvent`). На машине.
#[derive(Debug, Clone, Default)]
pub struct GetSecretRecipes {
    pub recipes: Vec<String>,
}

/// Ингредиенты (`CookingIngredients`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CookingIngredients {
    pub solids: BTreeMap<String, i32>,
    pub stacks: BTreeMap<String, i32>,
    pub reagents: BTreeMap<String, FixedPoint2>,
}

impl CookingIngredients {
    pub fn add_solid(&mut self, id: &str, count: i32) {
        if count == 0 {
            return;
        }
        let new = self.solids.get(id).copied().unwrap_or(0) + count;
        if new > 0 {
            self.solids.insert(id.to_owned(), new);
        } else {
            self.solids.remove(id);
        }
    }

    pub fn add_stack(&mut self, id: &str, count: i32) {
        if count == 0 {
            return;
        }
        let new = self.stacks.get(id).copied().unwrap_or(0) + count;
        if new > 0 {
            self.stacks.insert(id.to_owned(), new);
        } else {
            self.stacks.remove(id);
        }
    }

    pub fn add_reagent(&mut self, id: &str, quantity: FixedPoint2) {
        if quantity == FixedPoint2::ZERO {
            return;
        }
        let new = self.reagents.get(id).copied().unwrap_or(FixedPoint2::ZERO) + quantity;
        if new > FixedPoint2::ZERO {
            self.reagents.insert(id.to_owned(), new);
        } else {
            self.reagents.remove(id);
        }
    }

    /// Сложность для порядка рецептов (`Count`).
    pub fn count(&self) -> FixedPoint2 {
        let solids: i32 = self.solids.values().sum();
        let stacks: i32 = self.stacks.values().sum();
        FixedPoint2::new(solids + self.reagents.len() as i32 + stacks)
    }

    /// Сколько раз из этого можно сделать рецепт (`PortionForRecipe`).
    pub fn portion_for_recipe(&self, recipe: &CookingIngredients) -> u32 {
        fn fulfilled<T: Copy>(
            ours: &BTreeMap<String, T>,
            needed: &BTreeMap<String, T>,
            divide: impl Fn(T, T) -> u32,
        ) -> u32 {
            let mut portions = u32::MAX;
            for (id, count) in needed {
                let Some(available) = ours.get(id) else {
                    return 0;
                };
                portions = portions.min(divide(*available, *count));
            }
            portions
        }
        let solids = fulfilled(&self.solids, &recipe.solids, |a, c| (a / c) as u32);
        if solids == 0 {
            return 0;
        }
        let stacks = fulfilled(&self.stacks, &recipe.stacks, |a, c| (a / c) as u32);
        if stacks == 0 {
            return 0;
        }
        let reagents = fulfilled(&self.reagents, &recipe.reagents, |a, c| {
            (a / c).int() as u32
        });
        if reagents == 0 {
            return 0;
        }
        solids.min(stacks).min(reagents)
    }

    /// Умножить на число (`operator *`).
    pub fn scaled(&self, scalar: i32) -> Self {
        Self {
            solids: self
                .solids
                .iter()
                .map(|(k, v)| (k.clone(), v * scalar))
                .collect(),
            stacks: self
                .stacks
                .iter()
                .map(|(k, v)| (k.clone(), v * scalar))
                .collect(),
            reagents: self
                .reagents
                .iter()
                .map(|(k, v)| (k.clone(), *v * scalar))
                .collect(),
        }
    }
}

/// Рецепт (`MicrowaveMealRecipePrototype`).
#[derive(Debug, Clone, PartialEq)]
pub struct MealRecipe {
    pub id: String,
    pub group: String,
    pub ingredients: CookingIngredients,
    pub result: String,
    pub time: u32,
    pub secret_recipe: bool,
    pub priority: i32,
}

/// Рецепты из прототипов. Ресурс `World`.
#[derive(Resource, Debug, Default)]
pub struct MealRecipes {
    pub all: BTreeMap<String, Arc<MealRecipe>>,
    /// Обычные рецепты по приоритету и сложности (`RecipeSystem.Recipes`).
    pub ordered: Vec<Arc<MealRecipe>>,
}

fn parse_recipe(id: &str, node: &astrocore_data::DataNode) -> MealRecipe {
    let mut ingredients = CookingIngredients::default();
    let entries = |key: &str| -> Vec<(String, f32)> {
        node.get(key)
            .and_then(astrocore_data::DataNode::as_map)
            .map(|map| {
                map.iter()
                    .filter_map(|(k, v)| {
                        Some((k.to_string(), astrocore_data::from_node::<f32>(v).ok()?))
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    for (key, count) in entries("solids") {
        ingredients.add_solid(&key, count as i32);
    }
    for (key, count) in entries("stacks") {
        ingredients.add_stack(&key, count as i32);
    }
    for (key, quantity) in entries("reagents") {
        ingredients.add_reagent(&key, FixedPoint2::from_f32(quantity));
    }
    let text = |key: &str| crate::entity_effects::text(node, key);
    MealRecipe {
        id: id.to_owned(),
        group: text("group").unwrap_or_else(|| "Other".into()),
        ingredients,
        result: text("result").unwrap_or_default(),
        time: crate::entity_effects::number(node, "time").map_or(5, |t| t as u32),
        secret_recipe: crate::entity_effects::flag(node, "secretRecipe").unwrap_or(false),
        priority: crate::entity_effects::number(node, "priority").map_or(0, |p| p as i32),
    }
}

fn sort_recipes(list: &mut [Arc<MealRecipe>]) {
    // Устойчиво: при равенстве — порядок прототипов.
    list.sort_by(|a, b| {
        b.priority
            .cmp(&a.priority)
            .then(b.ingredients.count().cmp(&a.ingredients.count()))
    });
}

/// Рецепты (`RecipeSystem`): строятся при первом обращении.
pub fn meal_recipes(world: &mut World) -> &MealRecipes {
    if world.get_resource::<MealRecipes>().is_none() {
        let mut all = BTreeMap::new();
        let mut ordered = Vec::new();
        if let Some(prototypes) = world.get_resource::<Prototypes>() {
            for id in prototypes.ids("microwaveMealRecipe") {
                let Some(node) = prototypes.resolved_node("microwaveMealRecipe", id) else {
                    continue;
                };
                let recipe = Arc::new(parse_recipe(id, node));
                if !recipe.secret_recipe {
                    ordered.push(recipe.clone());
                }
                all.insert(id.to_owned(), recipe);
            }
        }
        sort_recipes(&mut ordered);
        world.insert_resource(MealRecipes { all, ordered });
    }
    world.resource::<MealRecipes>()
}

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

fn contents(world: &World, microwave: Entity) -> Vec<Entity> {
    let Some(id) = world
        .get::<Microwave>(microwave)
        .map(|m| m.container_id.clone())
    else {
        return Vec::new();
    };
    world
        .container(microwave, &id)
        .map(|c| c.entities().to_vec())
        .unwrap_or_default()
}

/// Греет ли (`IsActiveMicrowave`).
pub fn is_active(world: &World, microwave: Entity) -> bool {
    world.get::<Microwave>(microwave).is_some() && world.get::<ActiveMicrowave>(microwave).is_some()
}

/// Есть ли содержимое (`HasContents`).
pub fn has_contents(world: &World, microwave: Entity) -> bool {
    !contents(world, microwave).is_empty()
}

fn empty_container(world: &mut World, microwave: Entity) {
    if let Some(id) = world
        .get::<Microwave>(microwave)
        .map(|m| m.container_id.clone())
    {
        world.empty_container(microwave, &id);
    }
}

/// Рецепты, доступные машине (`GetAvailableRecipes`): тайные — первыми.
pub fn available_recipes(world: &mut World, microwave: Entity) -> Vec<Arc<MealRecipe>> {
    let mut event = GetSecretRecipes::default();
    world.raise(microwave, &mut event);
    let recipes = meal_recipes(world);
    let mut secret: Vec<Arc<MealRecipe>> = event
        .recipes
        .iter()
        .filter_map(|id| recipes.all.get(id).cloned())
        .collect();
    sort_recipes(&mut secret);
    secret.extend(recipes.ordered.iter().cloned());
    secret
}

/// Порции рецепта за время (`GetRecipePortions`): время кратно времени рецепта.
pub fn recipe_portions(
    recipe: &MealRecipe,
    ingredients: &CookingIngredients,
    cook_time: u32,
) -> u32 {
    if recipe.time == 0 || !cook_time.is_multiple_of(recipe.time) {
        return 0;
    }
    (cook_time / recipe.time).min(ingredients.portion_for_recipe(&recipe.ingredients))
}

/// Первый подходящий рецепт (`GetRecipe`).
pub fn get_recipe(
    world: &mut World,
    microwave: Entity,
    ingredients: &CookingIngredients,
    cook_time: u32,
) -> Option<PortionedRecipe> {
    available_recipes(world, microwave)
        .iter()
        .map(|r| PortionedRecipe {
            recipe: r.id.clone(),
            count: recipe_portions(r, ingredients, cook_time),
        })
        .find(|p| p.count > 0)
}

fn prototype_of(world: &World, item: Entity) -> Option<String> {
    world
        .get::<MetaData>(item)
        .and_then(|m| m.prototype.as_deref().map(str::to_owned))
}

fn add_item_ingredients(world: &mut World, item: Entity, ingredients: &mut CookingIngredients) {
    if let Some(id) = prototype_of(world, item) {
        ingredients.add_solid(&id, 1);
    }
    if let Some(stack) = world.get::<Stack>(item) {
        let (id, count) = (stack.stack_type.clone(), stack.count);
        ingredients.add_stack(&id, count);
    }
    if let Some(soln) = containers::drainable_solution(world, item)
        && let Some(solution) = containers::solution(world, soln)
    {
        for (id, quantity) in &solution.contents {
            ingredients.add_reagent(&id.prototype, *quantity);
        }
    }
}

/// Все ингредиенты (`GetTotalIngredients`).
pub fn total_ingredients(world: &mut World, items: &[Entity]) -> CookingIngredients {
    let mut ingredients = CookingIngredients::default();
    for item in items {
        add_item_ingredients(world, *item, &mut ingredients);
    }
    ingredients
}

fn set_visual(world: &mut World, microwave: Entity, state: &str) {
    let broken = world.get::<Microwave>(microwave).is_some_and(|m| m.broken);
    let display = if broken { BROKEN } else { state };
    world.set_appearance(microwave, VISUAL_STATE, display);
}

fn play_click(world: &mut World, microwave: Entity, extra_volume: f32) {
    let Some(mut sound) = world
        .get::<Microwave>(microwave)
        .map(|m| m.click_sound.clone())
    else {
        return;
    };
    let params = sound.params();
    sound = sound.with_params(AudioParams {
        volume: params.volume + extra_volume,
        ..params
    });
    world.play_entity(&sound, microwave, None);
}

/// Задать время (`SetCookTime`): кратно 5 и не больше предела.
pub fn set_cook_time(world: &mut World, microwave: Entity, time: u32, button_index: i32) {
    let Some(component) = world.get::<Microwave>(microwave).cloned() else {
        return;
    };
    if is_active(world, microwave) || !crate::power::is_powered(world, microwave) {
        return;
    }
    if !time.is_multiple_of(5) || time > component.max_cook_time {
        return;
    }
    if let Some(mut stored) = world.get_mut::<Microwave>(microwave) {
        stored.current_cook_time_button_index = button_index;
        stored.current_cook_timer_time = time;
    }
    play_click(world, microwave, 0.0);
    update_ui(world, microwave);
}

/// Нагреть содержимое (`AddTemperature`).
fn add_temperature(world: &mut World, microwave: Entity, time: f32) {
    let Some(component) = world.get::<Microwave>(microwave).cloned() else {
        return;
    };
    let heat = time * component.delta_heat;
    let object_heat = heat * component.object_heat_multiplier;
    for entity in contents(world, microwave) {
        crate::temperature::change_heat(world, entity, object_heat, false);
        for (_, soln) in containers::enumerate_solutions(world, entity) {
            if containers::solution(world, soln)
                .is_some_and(|s| s.temperature > component.temperature_upper_threshold)
            {
                continue;
            }
            containers::add_thermal_energy(world, soln, heat);
        }
    }
}

/// Сбой (`RollMalfunction`): шанс взрыва.
fn roll_malfunction(world: &mut World, microwave: Entity) {
    let Some(chance) = world
        .get::<Microwave>(microwave)
        .map(|m| m.explosion_chance)
    else {
        return;
    };
    if crate::random::random(world).prob(chance) {
        explode(world, microwave);
    }
}

/// Взорваться (`Explode`).
pub fn explode(world: &mut World, microwave: Entity) {
    let Some(mut component) = world.get_mut::<Microwave>(microwave) else {
        return;
    };
    component.broken = true;
    crate::explosion::trigger_explosive(world, microwave, None);
    let text = format!(
        "{} exploded from unsafe cooking!",
        world.entity_name(microwave)
    );
    add_admin_log(world, LogType::Action, LogImpact::Medium, &text, &[], &[]);
}

/// Запустить (`StartCooking`).
pub fn start_cooking(world: &mut World, microwave: Entity, user: Option<Entity>) {
    if !has_contents(world, microwave)
        || is_active(world, microwave)
        || !crate::power::is_powered(world, microwave)
    {
        return;
    }
    let items = contents(world, microwave);
    let mut malfunctioning = false;
    let Some(ingredient_items) =
        try_start_microwaving(world, microwave, &items, user, &mut malfunctioning)
    else {
        return;
    };
    let ingredients = total_ingredients(world, &ingredient_items);
    let cook_time = world
        .get::<Microwave>(microwave)
        .map_or(0, |m| m.current_cook_timer_time);
    let recipe = get_recipe(world, microwave, &ingredients, cook_time);
    activate(world, microwave, recipe, malfunctioning, user);
}

fn activate(
    world: &mut World,
    microwave: Entity,
    recipe: Option<PortionedRecipe>,
    malfunctioning: bool,
    _user: Option<Entity>,
) {
    let Some(component) = world.get::<Microwave>(microwave).cloned() else {
        return;
    };
    let time = now(world);
    let cook_time = component.current_cook_timer_time as f32 * component.cook_time_multiplier;
    world.play_entity(&component.begin_cooking_sound, microwave, None);
    world.entity_mut(microwave).insert(ActiveMicrowave {
        portioned_recipe: recipe,
        total_time: component.current_cook_timer_time as f32,
        cook_time_end: time + f64::from(cook_time),
        malfunctioning,
        next_malfunction: if malfunctioning {
            time + component.malfunction_interval
        } else {
            0.0
        },
        // Начало цикла (`OnCookStart`).
        next_cook_update: time + component.update_interval,
        last_cook_updated: time,
    });
    set_visual(world, microwave, COOKING);
    crate::emitter::set_working_state(world, microwave, true);
    update_ui(world, microwave);
}

/// Каждый предмет перед запуском (`TryStartMicrowavingContents`): `None` — запуск отменён.
fn try_start_microwaving(
    world: &mut World,
    microwave: Entity,
    items: &[Entity],
    user: Option<Entity>,
    malfunctioning: &mut bool,
) -> Option<Vec<Entity>> {
    let mut ingredients = items.to_vec();
    for item in items.iter().copied() {
        let mut event = BeingMicrowaved {
            microwave,
            user,
            handled: false,
        };
        world.raise(item, &mut event);
        if event.handled {
            update_ui(world, microwave);
            return None;
        }
        let component = world.get::<Microwave>(microwave).cloned()?;
        if component
            .malfunction_when_cooked_whitelist
            .as_ref()
            .is_some_and(|w| w.is_valid(world, item))
        {
            *malfunctioning = true;
        }
        if component
            .burn_when_cooked_whitelist
            .as_ref()
            .is_some_and(|w| w.is_valid(world, item))
        {
            ingredients.retain(|e| *e != item);
            create_burned_mess(world, microwave, item);
        }
    }
    for item in &ingredients {
        world
            .entity_mut(*item)
            .insert(ActivelyMicrowaved { microwave });
    }
    Some(ingredients)
}

/// Горелая масса вместо предмета (`CreateBurnedMess`).
fn create_burned_mess(world: &mut World, microwave: Entity, item: Entity) {
    let Some(component) = world.get::<Microwave>(microwave).cloned() else {
        return;
    };
    if let Some(at) = world.coordinates(microwave)
        && let Ok(junk) = world.spawn_attached(&component.failure_result, at)
    {
        let _ = world.insert_into_container(junk, microwave, &component.container_id);
    }
    world.queue_delete(item);
}

fn subtract_contents(world: &mut World, microwave: Entity, portioned: &PortionedRecipe) {
    let Some(recipe) = meal_recipes(world).all.get(&portioned.recipe).cloned() else {
        return;
    };
    let Some(container_id) = world
        .get::<Microwave>(microwave)
        .map(|m| m.container_id.clone())
    else {
        return;
    };
    let mut spend = recipe.ingredients.scaled(portioned.count as i32);
    for item in contents(world, microwave) {
        if !spend.solids.is_empty()
            && let Some(id) = prototype_of(world, item)
            && spend.solids.contains_key(&id)
        {
            // Целый предмет уходит — ни стопки, ни реагенты с него уже не берутся.
            spend.add_solid(&id, -1);
            let _ = world.remove_from_container(item, None);
            world.queue_delete(item);
            let _ = &container_id;
            continue;
        }
        if !spend.stacks.is_empty()
            && let Some(stack) = world.get::<Stack>(item).cloned()
            && let Some(remaining) = spend.stacks.get(&stack.stack_type).copied()
        {
            let spent = stack.count.min(remaining);
            spend.add_stack(&stack.stack_type, -spent);
            world.reduce_stack(item, spent);
            if world.get_entity(item).is_err()
                || world.get::<Stack>(item).is_none_or(|s| s.count <= 0)
            {
                continue;
            }
        }
        if spend.reagents.is_empty() {
            continue;
        }
        let Some(soln) = containers::drainable_solution(world, item) else {
            continue;
        };
        let Some(solution) = containers::solution(world, soln).cloned() else {
            continue;
        };
        if solution.volume <= FixedPoint2::ZERO {
            continue;
        }
        for reagent in spend.reagents.keys().cloned().collect::<Vec<_>>() {
            let available = solution.prototype_quantity(&reagent);
            if available == FixedPoint2::ZERO {
                continue;
            }
            let Some(remaining) = spend.reagents.get(&reagent).copied() else {
                continue;
            };
            let spent = available.min(remaining);
            spend.add_reagent(&reagent, -spent);
            remove_prototype(world, soln, &reagent, spent);
        }
    }
}

/// Убрать реагент по прототипу (`RemoveReagent(soln, prototype, quantity)`).
fn remove_prototype(world: &mut World, soln: Entity, reagent: &str, quantity: FixedPoint2) {
    containers::modify(world, soln, |s, _| {
        let ids: Vec<_> = s
            .contents
            .iter()
            .filter(|(id, _)| id.prototype == reagent)
            .map(|(id, _)| id.clone())
            .collect();
        let mut left = quantity;
        for id in ids {
            if left <= FixedPoint2::ZERO {
                break;
            }
            let have = s
                .contents
                .iter()
                .find(|(i, _)| *i == id)
                .map_or(FixedPoint2::ZERO, |e| e.1);
            let take = have.min(left);
            s.remove_reagent(&id, take, false);
            left -= take;
        }
    });
}

fn complete_cooking(world: &mut World, microwave: Entity) {
    let Some(active) = world.get::<ActiveMicrowave>(microwave).cloned() else {
        return;
    };
    let Some(component) = world.get::<Microwave>(microwave).cloned() else {
        return;
    };
    if let Some(portioned) = &active.portioned_recipe {
        subtract_contents(world, microwave, portioned);
        let result = meal_recipes(world)
            .all
            .get(&portioned.recipe)
            .map(|r| r.result.clone());
        if let (Some(result), Some(at)) = (result, world.coordinates(microwave)) {
            for _ in 0..portioned.count {
                let _ = world.spawn_attached(&result, at);
            }
        }
    }
    world.play_entity(&component.food_done_sound, microwave, None);
    empty_container(world, microwave);
    stop_cooking(world, microwave);
}

/// Остановить (`StopCooking`): конец цикла (`OnCookEnd`).
fn stop_cooking(world: &mut World, microwave: Entity) {
    if world.get::<ActiveMicrowave>(microwave).is_none() {
        return;
    }
    world.entity_mut(microwave).remove::<ActiveMicrowave>();
    set_visual(world, microwave, IDLE);
    crate::emitter::set_working_state(world, microwave, false);
    for item in contents(world, microwave) {
        world.entity_mut(item).remove::<ActivelyMicrowaved>();
    }
    update_ui(world, microwave);
}

fn update(world: &mut World) {
    let time = now(world);
    let active: Vec<Entity> = world
        .query_filtered::<Entity, (
            bevy_ecs::query::With<ActiveMicrowave>,
            bevy_ecs::query::With<Microwave>,
        )>()
        .iter(world)
        .collect();
    for microwave in active {
        let Some(component) = world.get::<Microwave>(microwave).cloned() else {
            continue;
        };
        let Some(state) = world.get::<ActiveMicrowave>(microwave).cloned() else {
            continue;
        };
        if state.malfunctioning && state.next_malfunction < time {
            if let Some(mut stored) = world.get_mut::<ActiveMicrowave>(microwave) {
                stored.next_malfunction += component.malfunction_interval;
            }
            roll_malfunction(world, microwave);
        }
        let Some(state) = world.get::<ActiveMicrowave>(microwave).cloned() else {
            continue;
        };
        let elapsed = (time - state.last_cook_updated) as f32;
        if state.cook_time_end < time {
            add_temperature(world, microwave, elapsed);
            complete_cooking(world, microwave);
            continue;
        }
        if state.next_cook_update > time {
            continue;
        }
        if let Some(mut stored) = world.get_mut::<ActiveMicrowave>(microwave) {
            stored.next_cook_update += component.update_interval;
            stored.last_cook_updated = time;
        }
        add_temperature(world, microwave, elapsed);
    }
}

/// Помещается ли (`CanFitInMicrowave`).
fn can_fit(world: &World, microwave: Entity, item: Entity) -> bool {
    let Some(component) = world.get::<Microwave>(microwave) else {
        return false;
    };
    let Some(size) = crate::item::item_size(world, item) else {
        return false;
    };
    if contents(world, microwave).len() >= component.capacity {
        return false;
    }
    crate::item::size_weight(world, &size)
        <= crate::item::size_weight(world, &component.max_item_size)
}

fn popup(world: &mut World, key: &str, args: &[(&str, LocArg)], on: Entity, user: Entity) {
    let text = loc(world, key, args);
    world.popup_entity_for(&text, on, user, PopupType::Small);
}

fn on_interact_using(world: &mut World, microwave: Entity, event: &mut InteractUsing) {
    if event.handled {
        return;
    }
    let Some(component) = world.get::<Microwave>(microwave).cloned() else {
        return;
    };
    let user = event.user;
    if !crate::power::is_powered(world, microwave) {
        popup(
            world,
            "microwave-component-interact-using-no-power",
            &[],
            microwave,
            user,
        );
        return;
    }
    if component.broken {
        popup(
            world,
            "microwave-component-interact-using-broken",
            &[],
            microwave,
            user,
        );
        return;
    }
    let used = event.used;
    let Some(size) = crate::item::item_size(world, used) else {
        popup(
            world,
            "microwave-component-interact-using-transfer-fail",
            &[],
            microwave,
            user,
        );
        return;
    };
    if crate::item::size_weight(world, &size)
        > crate::item::size_weight(world, &component.max_item_size)
    {
        let name = world.entity_arg(used);
        popup(
            world,
            "microwave-component-interact-item-too-big",
            &[("item", LocArg::from(name))],
            microwave,
            user,
        );
        return;
    }
    if contents(world, microwave).len() >= component.capacity {
        popup(
            world,
            "microwave-component-interact-full",
            &[],
            microwave,
            user,
        );
        return;
    }
    // Положить из руки (`TryDropIntoContainer`).
    if let Some(hand) = world.hand_holding(user, used)
        && world.can_drop_held(user, &hand, true)
    {
        let _ = world.insert_into_container(used, microwave, &component.container_id);
    }
    event.handled = true;
}

/// Состояние окна.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MicrowaveUiState {
    /// Содержимое: сетевой номер и имя.
    pub contents: Vec<(NetEntity, String)>,
    pub current_cook_timer_time: u32,
    pub current_cook_time_button_index: i32,
    pub active: bool,
    /// Конец готовки, секунды времени сервера.
    pub cook_time_end: f64,
}

/// Начать (`MicrowaveStartCookMessage`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MicrowaveStartCook;

/// Выгрузить всё (`MicrowaveEjectMessage`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MicrowaveEject;

/// Вынуть одно (`MicrowaveEjectSolidIndexedMessage`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MicrowaveEjectSolidIndexed {
    pub entity_id: NetEntity,
}

/// Выбрать время (`MicrowaveSelectCookTimeMessage`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MicrowaveSelectCookTime {
    pub button_index: i32,
    pub new_cook_time: u32,
}

/// Обновить окно (`UpdateUI`).
pub fn update_ui(world: &mut World, microwave: Entity) {
    let Some(component) = world.get::<Microwave>(microwave).cloned() else {
        return;
    };
    let list = contents(world, microwave)
        .into_iter()
        .filter_map(|e| Some((*world.get::<NetEntity>(e)?, world.entity_name(e))))
        .collect();
    let active = world.get::<ActiveMicrowave>(microwave).cloned();
    let state = MicrowaveUiState {
        contents: list,
        current_cook_timer_time: component.current_cook_timer_time,
        current_cook_time_button_index: component.current_cook_time_button_index,
        active: active.is_some(),
        cook_time_end: active.map_or(0.0, |a| a.cook_time_end),
    };
    world.set_ui_state(microwave, UI_KEY, &state);
}

/// Карта доступа в печи (`IdCardSystem.OnMicrowaved`): может сгореть, взорвать печь,
/// лишиться доступа или получить случайный новый.
fn on_id_card_microwaved(world: &mut World, card: Entity, event: &mut BeingMicrowaved) {
    if !world
        .get::<crate::access::IdCard>(card)
        .is_some_and(|c| c.can_microwave)
    {
        return;
    }
    let Some(micro) = world.get::<Microwave>(event.microwave).cloned() else {
        return;
    };
    if micro.broken || world.get::<crate::access::Access>(card).is_none() {
        return;
    }
    let pick = crate::random::random(world).next_f32();
    let id = world.entity_arg(card);
    if pick <= 0.15 {
        if let Some(at) = world.coordinates(card) {
            let text = loc(
                world,
                "id-card-component-microwave-burnt",
                &[("id", LocArg::from(id.clone()))],
            );
            if let Some(map_at) = world.map_coordinates(card) {
                world.popup_coordinates(&text, map_at, PopupType::Medium);
            }
            let _ = world.spawn_attached("FoodBadRecipe", at);
        }
        let text = format!(
            "{} burnt {}",
            world.entity_name(event.microwave),
            world.entity_name(card)
        );
        add_admin_log(world, LogType::Action, LogImpact::Medium, &text, &[], &[]);
        world.queue_delete(card);
        return;
    }
    if !micro.can_microwave_ids_safely {
        explode(world, event.microwave);
        return;
    }
    if pick <= 0.25 {
        let text = loc(
            world,
            "id-card-component-microwave-bricked",
            &[("id", LocArg::from(id))],
        );
        world.popup_entity(&text, card, PopupType::Small);
        if let Some(mut access) = world.get_mut::<crate::access::Access>(card) {
            access.tags.clear();
        }
        let text = format!(
            "{} cleared access on {}",
            world.entity_name(event.microwave),
            world.entity_name(card)
        );
        add_admin_log(world, LogType::Action, LogImpact::Medium, &text, &[], &[]);
    } else {
        let text = loc(
            world,
            "id-card-component-microwave-safe",
            &[("id", LocArg::from(id))],
        );
        world.popup_entity(&text, card, PopupType::Medium);
    }
    // Новый доступ в утешение.
    let levels: Vec<String> = world
        .get_resource::<Prototypes>()
        .map(|p| {
            p.ids("accessLevel")
                .filter(|id| {
                    p.resolved_node("accessLevel", id)
                        .and_then(|n| crate::entity_effects::flag(n, "canAddToIdCard"))
                        .unwrap_or(true)
                })
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    if levels.is_empty() {
        return;
    }
    let index = crate::random::random(world).range(0, levels.len() as i32) as usize;
    let level = levels[index].clone();
    if let Some(mut access) = world.get_mut::<crate::access::Access>(card) {
        access.tags.insert(level.clone());
    }
    let text = format!(
        "{} added {} access to {}",
        world.entity_name(event.microwave),
        level,
        world.entity_name(card)
    );
    add_admin_log(world, LogType::Action, LogImpact::High, &text, &[], &[]);
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Microwave>();
    world.register_data_component::<FoodRecipeProvider>();
    world.register_ui_message::<MicrowaveStartCook>();
    world.register_ui_message::<MicrowaveEject>();
    world.register_ui_message::<MicrowaveEjectSolidIndexed>();
    world.register_ui_message::<MicrowaveSelectCookTime>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<Microwave, ComponentInit>(|world, microwave, _| {
        if let Some(id) = world
            .get::<Microwave>(microwave)
            .map(|m| m.container_id.clone())
        {
            world.ensure_container(microwave, &id, ContainerKind::List);
        }
    });
    world.subscribe::<Microwave, MapInit>(|world, microwave, _| {
        if let Some(port) = world.get::<Microwave>(microwave).map(|m| m.on_port.clone()) {
            crate::device_linking::ensure_sink_ports(world, microwave, &[port.as_str()]);
        }
    });
    world.subscribe::<Microwave, Broken>(|world, microwave, _| {
        if let Some(mut component) = world.get_mut::<Microwave>(microwave) {
            component.broken = true;
        }
        set_visual(world, microwave, BROKEN);
        stop_cooking(world, microwave);
        empty_container(world, microwave);
        update_ui(world, microwave);
    });
    world.subscribe::<Microwave, PowerChanged>(|world, microwave, event| {
        if !event.powered {
            set_visual(world, microwave, IDLE);
            stop_cooking(world, microwave);
        }
        update_ui(world, microwave);
    });
    world.subscribe::<Microwave, AnchorStateChanged>(|world, microwave, event| {
        if !event.anchored {
            empty_container(world, microwave);
        }
    });
    world.subscribe::<Microwave, SignalReceived>(|world, microwave, event| {
        let Some(component) = world.get::<Microwave>(microwave).cloned() else {
            return;
        };
        if component.broken || !crate::power::is_powered(world, microwave) {
            return;
        }
        if event.port == component.on_port {
            start_cooking(world, microwave, None);
        }
    });
    world.subscribe::<Microwave, ContainerIsInsertingAttempt>(|world, microwave, event| {
        let Some(component) = world.get::<Microwave>(microwave).cloned() else {
            return;
        };
        if *event.container != component.container_id {
            return;
        }
        if component.broken
            || is_active(world, microwave)
            || !can_fit(world, microwave, event.entity)
        {
            event.cancelled = true;
        }
    });
    world.subscribe::<Microwave, InteractUsing>(on_interact_using);
    world.subscribe::<Microwave, EntInsertedIntoContainer>(|world, microwave, event| {
        let id = world
            .get::<Microwave>(microwave)
            .map(|m| m.container_id.clone());
        if id.as_deref() != Some(&*event.container) {
            return;
        }
        // Положенное в греющую печь тоже греется.
        if world.get::<ActiveMicrowave>(microwave).is_some() {
            world
                .entity_mut(event.entity)
                .insert(ActivelyMicrowaved { microwave });
        }
        update_ui(world, microwave);
    });
    world.subscribe::<Microwave, EntRemovedFromContainer>(|world, microwave, event| {
        let id = world
            .get::<Microwave>(microwave)
            .map(|m| m.container_id.clone());
        if id.as_deref() != Some(&*event.container) {
            return;
        }
        if world.get::<ActiveMicrowave>(microwave).is_some()
            && world.get_entity(event.entity).is_ok()
        {
            world
                .entity_mut(event.entity)
                .remove::<ActivelyMicrowaved>();
        }
        update_ui(world, microwave);
    });
    // Греющиеся реагенты рецепта не реагируют.
    world.subscribe::<SolutionComponent, ReactionAttempt>(|world, soln, event| {
        if event.cancelled {
            return;
        }
        let owner = containers::solution_owner(world, soln);
        let Some(microwave) = world.get::<ActivelyMicrowaved>(owner).map(|a| a.microwave) else {
            return;
        };
        let Some(recipe_id) = world
            .get::<ActiveMicrowave>(microwave)
            .and_then(|a| a.portioned_recipe.as_ref().map(|p| p.recipe.clone()))
        else {
            return;
        };
        let Some(recipe) = meal_recipes(world).all.get(&recipe_id).cloned() else {
            return;
        };
        let reactions = crate::reactions::reactions(world);
        let Some(reaction) = reactions.get(&event.reaction) else {
            return;
        };
        if recipe
            .ingredients
            .reagents
            .keys()
            .any(|r| reaction.reactants.iter().any(|(name, _)| name == r))
        {
            event.cancelled = true;
        }
    });
    world.subscribe::<FoodRecipeProvider, GetSecretRecipes>(|world, entity, event| {
        if let Some(provider) = world.get::<FoodRecipeProvider>(entity) {
            event
                .recipes
                .extend(provider.provided_recipes.iter().cloned());
        }
    });
    world.subscribe::<crate::access::IdCard, BeingMicrowaved>(on_id_card_microwaved);
    world.subscribe::<Microwave, BoundUiOpened>(|world, microwave, _| update_ui(world, microwave));
    world.subscribe::<Microwave, BoundUiMessage<MicrowaveStartCook>>(|world, microwave, event| {
        let actor = event.actor;
        start_cooking(world, microwave, Some(actor));
    });
    world.subscribe::<Microwave, BoundUiMessage<MicrowaveEject>>(|world, microwave, _| {
        if !has_contents(world, microwave) || is_active(world, microwave) {
            return;
        }
        empty_container(world, microwave);
        play_click(world, microwave, -2.0);
    });
    world.subscribe::<Microwave, BoundUiMessage<MicrowaveEjectSolidIndexed>>(
        |world, microwave, event| {
            if !has_contents(world, microwave) || is_active(world, microwave) {
                return;
            }
            let Some(item) = world
                .get_resource::<NetEntities>()
                .and_then(|n| n.entity(event.message.entity_id))
            else {
                return;
            };
            if !contents(world, microwave).contains(&item) {
                return;
            }
            let _ = world.remove_from_container(item, None);
            play_click(world, microwave, 0.0);
        },
    );
    world.subscribe::<Microwave, BoundUiMessage<MicrowaveSelectCookTime>>(
        |world, microwave, event| {
            let message = event.message;
            set_cook_time(
                world,
                microwave,
                message.new_cook_time,
                message.button_index,
            );
        },
    );
    world.add_game_systems(Update, update);
}

#[cfg(test)]
mod tests;
