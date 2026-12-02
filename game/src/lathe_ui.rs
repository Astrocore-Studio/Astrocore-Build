//! Окно фабрикатора на клиенте: поиск и фильтр по категориям, количество (не больше
//! предела просьбы), рецепты по алфавиту — кнопка доступна, только если хватит материалов
//! на всё количество; в подсказке рецепта — цена в листах (сколько не хватает) и описание; что
//! печатается сейчас — с отменой; очередь партий с перестановкой и удалением; материалы
//! машины с выдачей по 1, 5 и 10 листов. Образец — `LatheBoundUserInterface`, `LatheMenu`,
//! `RecipeControl`, `QueuedRecipeControl`, `MaterialStorageControl`, `MaterialDisplay`
//! клиента SS14 @ 2f4a2aad.
//!
//! Кнопка списка серверов исследований — у машин с наборами исследований. Значок рецепта
//! (`GetRecipeDisplayControl`) — свой значок рецепта, иначе вид результата — в списке, у
//! печатаемого и в очереди.
//!
//! Подсказка рецепта (цена, нехватка, описание) — по наведению на кнопку.
//!
//! Отличия: вид
//! результата — значок прототипа (`GetPrototypeIcon`), в SS14 — весь спрайт
//! (`EntityPrototypeView`).

use std::collections::BTreeMap;
use std::sync::Arc;

use astrocore_client::{
    Game, KeyboardFocus, Tooltip, UiAction, UiStyle, UiTexture, WindowKinds, spawn_label,
};
use astrocore_loc::LocArg;
use astrocore_net::NetEventWorldExt;
use astrocore_ui::{OpenUi, OpenUis, UiWorldExt};
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::prelude::*;
use bevy::ui::DeprecatedInteraction as Interaction;
use bevy_ecs::entity::Entity as GameEntity;
use bevy_ecs::world::World as GameWorld;

use crate::cargo_ui::{button, column, redraw, row, spawn_icon, text};
use crate::examine::loc;
use crate::lathe::{
    LatheAbortFabrication, LatheDeleteRequest, LatheMoveRequest, LatheQueueRecipe, LatheRecipe,
    LatheRecipeBatch, LatheUpdateState, MAX_ITEMS_PER_REQUEST, UI_KEY, adjust_material,
    category_name, has_materials, lathe_recipes_of, recipe_description, recipe_name,
};
use crate::materials::{EjectMaterial, material, sheet_volume};

const KIND: &str = "LatheBoundUserInterface";
const DIM: Color = Color::srgb(0.6, 0.6, 0.65);
const RED: Color = Color::srgb(0.9, 0.25, 0.25);
const FIELD: Color = Color::srgba(0.12, 0.14, 0.18, 1.0);
const FIELD_FOCUSED: Color = Color::srgba(0.20, 0.24, 0.34, 1.0);
/// Листы для выдачи (`sheetsToEjectArray`).
const EJECT_SHEETS: [i32; 3] = [1, 5, 10];

/// Поле ввода окна.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LatheField {
    Search,
    Amount,
}

/// Состояние окна. Ресурс мира клиента.
#[derive(bevy_ecs::resource::Resource, Debug, Clone, Default, PartialEq)]
pub struct LatheMenu {
    pub lathe: Option<GameEntity>,
    pub search: String,
    pub amount: String,
    pub category: Option<String>,
    pub focus: Option<LatheField>,
}

impl LatheMenu {
    fn field_mut(&mut self, field: LatheField) -> &mut String {
        match field {
            LatheField::Search => &mut self.search,
            LatheField::Amount => &mut self.amount,
        }
    }
}

/// Меню для машины: для другой — заново, количество по умолчанию — из машины (`SetEntity`).
fn fresh(world: &GameWorld, lathe: GameEntity) -> LatheMenu {
    let amount = world
        .get::<crate::lathe::Lathe>(lathe)
        .map_or(1, |l| l.default_production_amount);
    LatheMenu {
        lathe: Some(lathe),
        amount: amount.to_string(),
        ..LatheMenu::default()
    }
}

fn effective(world: &GameWorld, lathe: GameEntity) -> LatheMenu {
    match world.get_resource::<LatheMenu>() {
        Some(menu) if menu.lathe == Some(lathe) => menu.clone(),
        _ => fresh(world, lathe),
    }
}

fn menu_for(world: &mut GameWorld, lathe: GameEntity) -> bevy_ecs::world::Mut<'_, LatheMenu> {
    let menu = effective(world, lathe);
    world.insert_resource(menu);
    world.resource_mut::<LatheMenu>()
}

/// Число из поля количества (`AmountLineEdit.OnTextChanged`): не больше предела.
pub fn clamp_amount(text: &str) -> String {
    match text.parse::<i64>() {
        Ok(value) if value > i64::from(MAX_ITEMS_PER_REQUEST) => MAX_ITEMS_PER_REQUEST.to_string(),
        Ok(value) if value < 0 => "0".into(),
        _ => text.to_owned(),
    }
}

/// Сколько печатать: не число или не больше нуля — один.
pub fn quantity(text: &str) -> i32 {
    text.parse::<i32>().ok().filter(|q| *q > 0).unwrap_or(1)
}

/// Рецепты окна (`PopulateRecipes`): категория, поиск по названию, по алфавиту.
pub fn shown_recipes(
    world: &GameWorld,
    recipes: &[String],
    category: Option<&str>,
    search: &str,
) -> Vec<(Arc<LatheRecipe>, String)> {
    let all = lathe_recipes_of(world);
    let search = search.trim().to_lowercase();
    let mut shown: Vec<(Arc<LatheRecipe>, String)> = recipes
        .iter()
        .filter_map(|id| all.recipes.get(id).cloned())
        .filter(|recipe| category.is_none_or(|c| recipe.categories.iter().any(|r| r == c)))
        .map(|recipe| {
            let name = recipe_name(world, &recipe);
            (recipe, name)
        })
        .filter(|(_, name)| search.is_empty() || name.to_lowercase().contains(&search))
        .collect();
    shown.sort_by(|a, b| a.1.cmp(&b.1));
    shown
}

/// Категории рецептов (`UpdateCategories`): по названию.
pub fn categories(world: &GameWorld, recipes: &[String]) -> Vec<(String, String)> {
    let all = lathe_recipes_of(world);
    let mut ids: Vec<String> = Vec::new();
    for recipe in recipes.iter().filter_map(|id| all.recipes.get(id)) {
        for category in &recipe.categories {
            if !ids.contains(category) {
                ids.push(category.clone());
            }
        }
    }
    let mut named: Vec<(String, String)> = ids
        .into_iter()
        .map(|id| {
            let name = category_name(world, &id);
            (id, name)
        })
        .collect();
    named.sort_by(|a, b| a.1.cmp(&b.1));
    named
}

fn sheets_text(world: &GameWorld, amount: f32, unit: &str) -> String {
    text(
        world,
        "lathe-menu-material-amount",
        &[
            ("amount", LocArg::from(amount)),
            ("unit", LocArg::from(loc(world, unit, &[]))),
        ],
    )
}

/// Строки подсказки рецепта (`GenerateTooltipText`): цена каждого материала в листах,
/// сколько не хватает, описание.
pub fn tooltip(
    world: &GameWorld,
    recipe: &LatheRecipe,
    multiplier: f32,
    stored: &BTreeMap<String, i32>,
) -> Vec<String> {
    let mut lines = Vec::new();
    for (id, &amount) in &recipe.materials {
        let Some(proto) = material(world, id) else {
            continue;
        };
        let adjusted = adjust_material(amount, recipe.apply_material_discount, multiplier);
        let volume = sheet_volume(world, &proto) as f32;
        let sheets = adjusted as f32 / volume;
        let available = stored.get(id).copied().unwrap_or(0);
        let missing = (adjusted - available).max(0) as f32 / volume;
        let name = loc(world, &proto.name, &[]);
        let unit = loc(world, &proto.unit, &[]);
        let line = if missing > 0.0 {
            text(
                world,
                "lathe-menu-material-amount-missing",
                &[
                    ("amount", LocArg::from(sheets)),
                    ("missingAmount", LocArg::from(missing)),
                    ("unit", LocArg::from(unit)),
                    ("material", LocArg::from(name)),
                ],
            )
        } else {
            let amount = sheets_text(world, sheets, &proto.unit);
            text(
                world,
                "lathe-menu-tooltip-display",
                &[
                    ("material", LocArg::from(name)),
                    ("amount", LocArg::from(amount)),
                ],
            )
        };
        lines.push(line);
    }
    let description = recipe_description(world, recipe);
    if !description.trim().is_empty() {
        lines.push(text(
            world,
            "lathe-menu-description-display",
            &[("description", LocArg::from(description))],
        ));
    }
    lines
}

/// Строка партии очереди (`PopulateQueueList`).
/// Значок рецепта (`GetRecipeDisplayControl`): свой значок, иначе вид результата.
pub fn recipe_texture(recipe: &LatheRecipe) -> Option<UiTexture> {
    match (&recipe.icon, &recipe.result) {
        (Some(icon), _) => Some(icon.ui_texture()),
        (None, Some(result)) => Some(UiTexture::prototype(result)),
        (None, None) => None,
    }
}

/// Значок рецепта по номеру в начале строки.
fn recipe_icon(commands: &mut Commands, parent: Entity, world: &GameWorld, id: &str) {
    if let Some(texture) = lathe_recipes_of(world)
        .recipes
        .get(id)
        .and_then(|r| recipe_texture(r))
    {
        spawn_icon(commands, parent, texture, true);
    }
}

pub fn batch_text(world: &GameWorld, index: usize, batch: &LatheRecipeBatch) -> String {
    let name = lathe_recipes_of(world)
        .recipes
        .get(&batch.recipe)
        .map_or_else(|| batch.recipe.clone(), |r| recipe_name(world, r));
    if batch.items_requested > 1 {
        text(
            world,
            "lathe-menu-item-batch",
            &[
                ("index", LocArg::from(index + 1)),
                ("name", LocArg::from(name)),
                ("printed", LocArg::from(batch.items_printed)),
                ("total", LocArg::from(batch.items_requested)),
            ],
        )
    } else {
        text(
            world,
            "lathe-menu-item-single",
            &[
                ("index", LocArg::from(index + 1)),
                ("name", LocArg::from(name)),
            ],
        )
    }
}

/// Строка материала и сколько целых листов можно выдать (`MaterialDisplay.UpdateVolume`).
pub fn material_line(world: &GameWorld, id: &str, volume: i32) -> (String, i32) {
    let Some(proto) = material(world, id) else {
        return (id.to_owned(), 0);
    };
    let sheets = volume as f32 / sheet_volume(world, &proto) as f32;
    let amount = sheets_text(world, sheets, &proto.unit);
    let name = loc(world, &proto.name, &[]);
    let line = text(
        world,
        "lathe-menu-material-display",
        &[
            ("material", LocArg::from(name)),
            ("amount", LocArg::from(amount)),
        ],
    );
    (line, sheets.floor() as i32)
}

fn input(
    commands: &mut Commands,
    parent: Entity,
    style: &UiStyle,
    menu: &LatheMenu,
    lathe: GameEntity,
    field: LatheField,
    placeholder: &str,
) {
    let focused = menu.focus == Some(field);
    let value = match field {
        LatheField::Search => &menu.search,
        LatheField::Amount => &menu.amount,
    };
    let shown = match (focused, value.is_empty()) {
        (true, _) => format!("{value}_"),
        (false, true) => placeholder.to_owned(),
        (false, false) => value.clone(),
    };
    let node = commands
        .spawn((
            ChildOf(parent),
            Interaction::default(),
            Node {
                min_height: Val::Px(24.0),
                min_width: Val::Px(if field == LatheField::Search {
                    180.0
                } else {
                    56.0
                }),
                padding: UiRect::axes(Val::Px(6.0), Val::Px(4.0)),
                ..default()
            },
            BackgroundColor(if focused { FIELD_FOCUSED } else { FIELD }),
            UiAction::new(move |world| {
                menu_for(world, lathe).focus = Some(field);
                redraw(world);
            }),
        ))
        .id();
    let label = commands
        .spawn((ChildOf(node), style.text(shown, 13.0)))
        .id();
    if !focused && value.is_empty() {
        commands.entity(label).insert(TextColor(DIM));
    }
}

fn dim(commands: &mut Commands, parent: Entity, style: &UiStyle, line: String) {
    commands
        .spawn((ChildOf(parent), style.text(line, 12.0)))
        .insert(TextColor(DIM));
}

fn window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let lathe = ui.entity;
    let Some(state) = ui.state::<LatheUpdateState>() else {
        return;
    };
    let menu = effective(world, lathe);
    let multiplier = world
        .get::<crate::lathe::Lathe>(lathe)
        .map_or(1.0, |l| l.material_use_multiplier);

    // Поиск, количество, категории.
    let top = row(commands, content);
    input(
        commands,
        top,
        style,
        &menu,
        lathe,
        LatheField::Search,
        &text(world, "lathe-menu-search-designs", &[]),
    );
    spawn_label(commands, top, style, &text(world, "lathe-menu-amount", &[]));
    input(commands, top, style, &menu, lathe, LatheField::Amount, "1");
    // Список серверов — только у машин с рецептами исследований.
    if world
        .get::<crate::lathe::Lathe>(lathe)
        .is_some_and(|l| !l.dynamic_packs.is_empty())
    {
        button(
            commands,
            top,
            style,
            &text(world, "lathe-menu-server-list", &[]),
            true,
            UiAction::new(move |world| {
                world.send_ui_message(lathe, UI_KEY, &crate::research::ConsoleServerSelection);
            }),
        );
    }
    let filters = row(commands, content);
    spawn_label(
        commands,
        filters,
        style,
        &text(world, "lathe-menu-search-filter", &[]),
    );
    let all_label = text(world, "lathe-menu-category-all", &[]);
    let mut options = vec![(None, all_label)];
    options.extend(
        categories(world, &state.recipes)
            .into_iter()
            .map(|(id, name)| (Some(id), name)),
    );
    for (id, name) in options {
        let selected = menu.category == id;
        let label = if selected { format!("[{name}]") } else { name };
        button(
            commands,
            filters,
            style,
            &label,
            !selected,
            UiAction::new(move |world| {
                menu_for(world, lathe).category = id.clone();
                redraw(world);
            }),
        );
    }

    // Рецепты.
    let shown = shown_recipes(
        world,
        &state.recipes,
        menu.category.as_deref(),
        &menu.search,
    );
    let quantity = quantity(&menu.amount);
    dim(
        commands,
        content,
        style,
        text(
            world,
            "lathe-menu-recipe-count",
            &[("count", LocArg::from(shown.len()))],
        ),
    );
    let list = column(commands, content);
    for (recipe, name) in shown {
        let can_produce = has_materials(&state.materials, &recipe, multiplier, quantity);
        let line = column(commands, list);
        let id = recipe.id.clone();
        let recipe_button = button(
            commands,
            line,
            style,
            &name,
            can_produce,
            UiAction::new(move |world| {
                let amount = world
                    .get_resource::<LatheMenu>()
                    .map_or(1, |m| self::quantity(&m.amount));
                world.send_ui_message(
                    lathe,
                    UI_KEY,
                    &LatheQueueRecipe {
                        id: id.clone(),
                        quantity: amount,
                    },
                );
            }),
        );
        if let Some(texture) = recipe_texture(&recipe) {
            spawn_icon(commands, recipe_button, texture, true);
        }
        // Подсказка рецепта по наведению (`RecipeTooltip`).
        let tip = tooltip(world, &recipe, multiplier, &state.materials).join("\n");
        // Подсказка видна и у серой кнопки: наведение отслеживается всегда.
        commands
            .entity(recipe_button)
            .insert((Tooltip(tip), Interaction::default()));
    }

    // Что печатается и очередь.
    if let Some(current) = &state.currently_producing {
        let line = row(commands, content);
        spawn_label(
            commands,
            line,
            style,
            &text(world, "lathe-menu-fabricating-message", &[]),
        );
        let name = lathe_recipes_of(world)
            .recipes
            .get(current)
            .map_or_else(|| current.clone(), |r| recipe_name(world, r));
        spawn_label(commands, line, style, &name);
        recipe_icon(commands, line, world, current);
        button(
            commands,
            line,
            style,
            "✕",
            true,
            UiAction::new(move |world| {
                world.send_ui_message(lathe, UI_KEY, &LatheAbortFabrication);
            }),
        );
    }
    spawn_label(
        commands,
        content,
        style,
        &text(world, "lathe-menu-queue-title", &[]),
    );
    let queue = column(commands, content);
    for (index, batch) in state.queue.iter().enumerate() {
        let line = row(commands, queue);
        recipe_icon(commands, line, world, &batch.recipe);
        spawn_label(commands, line, style, &batch_text(world, index, batch));
        let index = index as i32;
        for (label, change) in [("▲", -1), ("▼", 1)] {
            button(
                commands,
                line,
                style,
                label,
                true,
                UiAction::new(move |world| {
                    world.send_ui_message(lathe, UI_KEY, &LatheMoveRequest { index, change });
                }),
            );
        }
        button(
            commands,
            line,
            style,
            "✕",
            true,
            UiAction::new(move |world| {
                world.send_ui_message(lathe, UI_KEY, &LatheDeleteRequest { index });
            }),
        );
    }

    // Материалы.
    spawn_label(
        commands,
        content,
        style,
        &text(world, "lathe-menu-materials-title", &[]),
    );
    let stock = column(commands, content);
    let stored: Vec<(&String, &i32)> = state.materials.iter().filter(|(_, v)| **v > 0).collect();
    if stored.is_empty() {
        let message = text(world, "lathe-menu-no-materials-message", &[]);
        commands
            .spawn((ChildOf(stock), style.text(message, 13.0)))
            .insert(TextColor(RED));
    }
    let can_eject = world
        .get::<crate::materials::MaterialStorage>(lathe)
        .is_none_or(|s| s.can_eject_stored_materials);
    let net = world.get::<astrocore_net::NetEntity>(lathe).copied();
    for (id, &volume) in stored {
        let line = row(commands, stock);
        let (label, max_sheets) = material_line(world, id, volume);
        spawn_label(commands, line, style, &label);
        let (true, Some(net)) = (can_eject, net) else {
            continue;
        };
        for sheets in EJECT_SHEETS {
            let material = id.clone();
            button(
                commands,
                line,
                style,
                &sheets.to_string(),
                max_sheets >= sheets,
                UiAction::new(move |world| {
                    world.send_net_event_to_server(&EjectMaterial {
                        entity: net,
                        material: material.clone(),
                        sheets_to_extract: sheets,
                    });
                }),
            );
        }
    }
}

/// Набор в полях окна: поиск — любые буквы, количество — цифры.
fn keys(
    mut events: MessageReader<KeyboardInput>,
    mut game: ResMut<Game>,
    mut focus: ResMut<KeyboardFocus>,
) {
    let world = &mut game.0;
    let open = world
        .get_resource::<OpenUis>()
        .is_some_and(|o| o.list.iter().any(|u| u.kind == KIND));
    let field = world.get_resource::<LatheMenu>().and_then(|m| m.focus);
    let Some(field) = field.filter(|_| open) else {
        if field.is_some() {
            world.resource_mut::<LatheMenu>().focus = None;
            focus.0 = false;
        }
        events.read().for_each(drop);
        return;
    };
    let mut changed = false;
    for event in events.read() {
        if event.state != ButtonState::Pressed {
            continue;
        }
        let mut menu = world.resource_mut::<LatheMenu>();
        match &event.logical_key {
            Key::Escape | Key::Enter => menu.focus = None,
            Key::Backspace => {
                menu.field_mut(field).pop();
            }
            Key::Space if field == LatheField::Search => menu.search.push(' '),
            Key::Character(typed) => {
                let digits = field == LatheField::Amount;
                let value = menu.field_mut(field);
                value.extend(
                    typed
                        .chars()
                        .filter(|c| !c.is_control() && (!digits || c.is_ascii_digit())),
                );
                if digits {
                    value.truncate(9);
                    *value = clamp_amount(value);
                }
            }
            _ => continue,
        }
        changed = true;
    }
    if changed {
        redraw(world);
    }
    focus.0 = world
        .get_resource::<LatheMenu>()
        .is_some_and(|m| m.focus.is_some());
}

/// Окно фабрикатора.
pub struct LatheUiPlugin;

impl Plugin for LatheUiPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .resource_mut::<WindowKinds>()
            .register(KIND, window);
        app.add_systems(PreUpdate, keys.after(bevy::input::InputSystems));
    }
}

#[cfg(test)]
mod tests;
