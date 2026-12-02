//! Окно автомата на клиенте: поиск по названию (щелчок — набор с клавиатуры), категории
//! набора (если товары есть больше чем в одной; «Все» — без отбора), товары строками
//! «[число] название» (серые, если товара нет или идёт выдача; щелчок — выдать), «нет в
//! наличии», когда запас пуст. Вид автомата: слои основы, подсветки и экрана по виду, который
//! прислал сервер. Образец — `VendingMachineBoundUserInterface`, `VendingMachineMenu`,
//! `VendingMachineSystem` (вид) клиента SS14 @ 2f4a2aad.
//!
//! Значки: у вкладок категорий — значок категории («Все» — сетка `grid.svg`), у товаров —
//! значок прототипа (`EntityPrototypeView` в SS14 — весь спрайт).
//!
//! Отличия: вкладки категорий — кнопки; анимации выдачи и отказа — смена
//! состояния слоя на время вида (сервер сам возвращает обычный вид).

use astrocore_client::{
    Game, KeyboardFocus, Sprite, UiAction, UiStyle, UiTexture, WindowKinds, spawn_button,
    spawn_label,
};

/// Значок вкладки «Все» (`VendingAllCategoryIcon`).
const ALL_CATEGORY_ICON: &str = "/Textures/Interface/grid.svg.96dpi.png";
use astrocore_ecs::EventWorldExt;
use astrocore_loc::EntityNames;
use astrocore_net::{AppearanceChange, AppearanceValue, AppearanceWorldExt};
use astrocore_prototypes::Prototypes;
use astrocore_ui::{OpenUi, OpenUis, UiWorldExt};
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::prelude::*;
use bevy::ui::DeprecatedInteraction as Interaction;
use bevy_ecs::entity::Entity as GameEntity;
use bevy_ecs::world::World as GameWorld;

use crate::examine::loc;
use crate::vending::{
    InventoryCategory, UI_KEY, VISUAL_STATE, VendingMachine, VendingMachineEjectMessage,
    VendingMachineInventoryEntry, VendingMachineUiState, VendingMachineVisuals,
    inventory_categories,
};

const KIND: &str = "VendingMachineBoundUserInterface";
const DISABLED: Color = Color::srgba(0.12, 0.12, 0.14, 1.0);
const DIM: Color = Color::srgb(0.6, 0.6, 0.65);
const SELECTED: Color = Color::srgba(0.20, 0.30, 0.45, 1.0);
const FIELD: Color = Color::srgba(0.12, 0.14, 0.18, 1.0);
const FIELD_FOCUSED: Color = Color::srgba(0.20, 0.24, 0.34, 1.0);

/// Слои вида (`VendingMachineVisualLayers`).
pub const BASE_LAYER: &str = "enum.VendingMachineVisualLayers.Base";
pub const UNSHADED_LAYER: &str = "enum.VendingMachineVisualLayers.BaseUnshaded";
pub const SCREEN_LAYER: &str = "enum.VendingMachineVisualLayers.Screen";

/// Поиск и выбранная категория окна. Ресурс мира клиента.
#[derive(bevy_ecs::resource::Resource, Debug, Clone, Default)]
pub struct VendingMenu {
    pub machine: Option<GameEntity>,
    pub search: String,
    pub focused: bool,
    /// Название выбранной категории; `None` — все.
    pub category: Option<String>,
}

fn redraw(world: &mut GameWorld) {
    if let Some(mut open) = world.get_resource_mut::<OpenUis>() {
        open.revision += 1;
    }
}

/// Название товара (`GetItemName`): с этикеткой прототипа, если она есть.
pub fn item_name(world: &GameWorld, prototype: &str) -> String {
    let name = world
        .get_resource::<EntityNames>()
        .and_then(|n| n.get(prototype)?.name.clone())
        .unwrap_or_else(|| prototype.to_owned());
    let label = world
        .get_resource::<Prototypes>()
        .and_then(|p| p.entity(prototype))
        .and_then(|proto| proto.component("Label"))
        .and_then(|label| {
            label
                .node
                .get("localizedLabel")
                .and_then(astrocore_data::DataNode::as_str)
                .map(str::to_owned)
        });
    match label {
        Some(key) => {
            let label = loc(world, &key, &[]);
            loc(
                world,
                "comp-label-format",
                &[
                    ("baseName", astrocore_loc::LocArg::from(name)),
                    ("label", astrocore_loc::LocArg::from(label)),
                ],
            )
        }
        None => name,
    }
}

fn in_category(category: &InventoryCategory, entry: &VendingMachineInventoryEntry) -> bool {
    category
        .inventory(entry.kind)
        .iter()
        .any(|(id, _)| *id == entry.id)
}

/// Категории, в которых есть товары (`PopulateCategories`); меньше двух — без вкладок.
pub fn visible_categories(
    categories: &[InventoryCategory],
    inventory: &[VendingMachineInventoryEntry],
) -> Vec<InventoryCategory> {
    let visible: Vec<InventoryCategory> = categories
        .iter()
        .filter(|c| inventory.iter().any(|e| in_category(c, e)))
        .cloned()
        .collect();
    if visible.len() > 1 {
        visible
    } else {
        Vec::new()
    }
}

/// Строки окна (`PopulateInventory`): по категории и поиску без учёта регистра.
pub fn shown_items(
    world: &GameWorld,
    inventory: &[VendingMachineInventoryEntry],
    category: Option<&InventoryCategory>,
    search: &str,
) -> Vec<(VendingMachineInventoryEntry, String)> {
    let filter = search.to_lowercase();
    inventory
        .iter()
        .filter(|e| category.is_none_or(|c| in_category(c, e)))
        .filter(|e| {
            world
                .get_resource::<Prototypes>()
                .is_none_or(|p| p.entity(&e.id).is_some())
        })
        .map(|e| (e.clone(), item_name(world, &e.id)))
        .filter(|(_, name)| filter.is_empty() || name.to_lowercase().contains(&filter))
        .collect()
}

fn window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let machine = ui.entity;
    let state = ui.state::<VendingMachineUiState>().unwrap_or_default();
    let menu = world
        .get_resource::<VendingMenu>()
        .filter(|m| m.machine == Some(machine))
        .cloned()
        .unwrap_or_default();
    spawn_label(commands, content, style, &world_name(world, machine));
    let categories = world
        .get::<VendingMachine>(machine)
        .map(|v| inventory_categories(world, &v.pack_prototype_id))
        .unwrap_or_default();
    let visible = visible_categories(&categories, &state.inventory);
    let selected = menu
        .category
        .as_ref()
        .and_then(|name| visible.iter().find(|c| c.name == *name));

    if state.inventory.is_empty() {
        let text = loc(
            world,
            "vending-machine-component-try-eject-out-of-stock",
            &[],
        );
        spawn_label(commands, content, style, &text);
        return;
    }

    // Поиск.
    let placeholder = match (visible.is_empty(), selected) {
        (true, _) => loc(world, "vending-machine-component-search-filter", &[]),
        (false, category) => {
            let name = category.map_or("vending-machine-category-all", |c| c.name.as_str());
            let name = loc(world, name, &[]);
            loc(
                world,
                "vending-machine-component-search-category-filter",
                &[("category", astrocore_loc::LocArg::from(name))],
            )
        }
    };
    let shown_text = if menu.focused {
        format!("{}_", menu.search)
    } else if menu.search.is_empty() {
        placeholder
    } else {
        menu.search.clone()
    };
    let search = commands
        .spawn((
            ChildOf(content),
            Interaction::default(),
            Node {
                min_height: Val::Px(24.0),
                min_width: Val::Px(320.0),
                padding: UiRect::axes(Val::Px(6.0), Val::Px(4.0)),
                margin: UiRect::vertical(Val::Px(4.0)),
                ..default()
            },
            BackgroundColor(if menu.focused { FIELD_FOCUSED } else { FIELD }),
            UiAction::new(move |world| {
                let mut menu = world.get_resource_or_insert_with(VendingMenu::default);
                if menu.machine != Some(machine) {
                    *menu = VendingMenu {
                        machine: Some(machine),
                        ..VendingMenu::default()
                    };
                }
                menu.focused = true;
                redraw(world);
            }),
        ))
        .id();
    let text = commands
        .spawn((ChildOf(search), style.text(shown_text, 13.0)))
        .id();
    if menu.search.is_empty() && !menu.focused {
        commands.entity(text).insert(TextColor(DIM));
    }

    let body = commands
        .spawn((
            ChildOf(content),
            Node {
                column_gap: Val::Px(8.0),
                ..default()
            },
        ))
        .id();
    if !visible.is_empty() {
        let tabs = commands
            .spawn((
                ChildOf(body),
                Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(2.0),
                    ..default()
                },
            ))
            .id();
        type Tab = (Option<String>, String, Option<UiTexture>);
        let mut entries: Vec<Tab> = vec![(
            None,
            loc(world, "vending-machine-category-all", &[]),
            Some(UiTexture::path(ALL_CATEGORY_ICON)),
        )];
        entries.extend(visible.iter().map(|c| {
            (
                Some(c.name.clone()),
                loc(world, &c.name, &[]),
                c.icon.as_ref().map(|i| i.ui_texture()),
            )
        }));
        for (category, name, icon) in entries {
            let chosen = selected.map(|c| c.name.clone()) == category;
            let button = spawn_button(
                commands,
                tabs,
                style,
                &name,
                UiAction::new(move |world| {
                    let mut menu = world.get_resource_or_insert_with(VendingMenu::default);
                    if menu.machine != Some(machine) {
                        *menu = VendingMenu {
                            machine: Some(machine),
                            ..VendingMenu::default()
                        };
                    }
                    menu.category = category.clone();
                    redraw(world);
                }),
            );
            if let Some(icon) = icon {
                crate::cargo_ui::spawn_icon(commands, button, icon, true);
            }
            if chosen {
                commands.entity(button).insert(BackgroundColor(SELECTED));
            }
        }
    }
    let list = commands
        .spawn((
            ChildOf(body),
            Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(2.0),
                max_height: Val::Px(360.0),
                overflow: Overflow::scroll_y(),
                ..default()
            },
        ))
        .id();
    for (entry, name) in shown_items(world, &state.inventory, selected, &menu.search) {
        let text = format!("[{}] {name}", entry.amount);
        if !state.enabled || entry.amount == 0 {
            let node = commands
                .spawn((
                    ChildOf(list),
                    Node {
                        padding: UiRect::axes(Val::Px(10.0), Val::Px(4.0)),
                        ..default()
                    },
                    BackgroundColor(DISABLED),
                ))
                .id();
            crate::cargo_ui::spawn_icon(commands, node, UiTexture::prototype(&entry.id), false);
            commands
                .spawn((ChildOf(node), style.text(text, 14.0)))
                .insert(TextColor(DIM));
            continue;
        }
        let message = VendingMachineEjectMessage {
            kind: entry.kind,
            id: entry.id.clone(),
        };
        let icon = UiTexture::prototype(&entry.id);
        let button = spawn_button(
            commands,
            list,
            style,
            &text,
            UiAction::new(move |world| world.send_ui_message(machine, UI_KEY, &message)),
        );
        crate::cargo_ui::spawn_icon(commands, button, icon, true);
    }
}

fn world_name(world: &GameWorld, entity: GameEntity) -> String {
    astrocore_loc::EntityNameWorldExt::entity_name(world, entity)
}

/// Набор в поиск: Backspace, Escape и Enter — конец набора.
fn keys(
    mut events: MessageReader<KeyboardInput>,
    mut game: ResMut<Game>,
    mut focus: ResMut<KeyboardFocus>,
) {
    let world = &mut game.0;
    let machine = world.get_resource::<VendingMenu>().and_then(|m| m.machine);
    let open = world.get_resource::<OpenUis>().is_some_and(|o| {
        o.list
            .iter()
            .any(|u| u.kind == KIND && Some(u.entity) == machine)
    });
    let focused = world
        .get_resource::<VendingMenu>()
        .is_some_and(|m| m.focused);
    if !open || !focused {
        if focused {
            world.resource_mut::<VendingMenu>().focused = false;
            focus.0 = false;
        }
        events.read().for_each(drop);
        return;
    }
    let mut changed = false;
    for event in events.read() {
        if event.state != ButtonState::Pressed {
            continue;
        }
        let mut menu = world.resource_mut::<VendingMenu>();
        match &event.logical_key {
            Key::Escape | Key::Enter => menu.focused = false,
            Key::Backspace => {
                menu.search.pop();
            }
            Key::Space => menu.search.push(' '),
            Key::Character(typed) => menu
                .search
                .extend(typed.chars().filter(|c| !c.is_control())),
            _ => continue,
        }
        changed = true;
    }
    if changed {
        redraw(world);
    }
    focus.0 = world
        .get_resource::<VendingMenu>()
        .is_some_and(|m| m.focused);
}

fn set_layer(sprite: &mut Sprite, key: &str, state: Option<&String>) {
    let Some(state) = state.filter(|s| !s.is_empty()) else {
        return;
    };
    let Some(index) = sprite.layer_index(key) else {
        return;
    };
    sprite.layers[index].visible = true;
    sprite.layers[index].state = Some(state.clone());
}

fn hide_layer(sprite: &mut Sprite, key: &str) {
    if let Some(index) = sprite.layer_index(key) {
        sprite.layers[index].visible = false;
    }
}

/// Слои по виду (`UpdateAppearance`).
pub fn apply_visual_state(sprite: &mut Sprite, visuals: &VendingMachineVisuals, state: &str) {
    set_layer(sprite, BASE_LAYER, visuals.off_state.as_ref());
    match state {
        "Normal" => {
            set_layer(sprite, UNSHADED_LAYER, visuals.normal_state.as_ref());
            set_layer(sprite, SCREEN_LAYER, visuals.screen_state.as_ref());
        }
        "Deny" => {
            set_layer(sprite, UNSHADED_LAYER, visuals.deny_state.as_ref());
            set_layer(sprite, SCREEN_LAYER, visuals.screen_state.as_ref());
        }
        "Eject" => {
            set_layer(sprite, UNSHADED_LAYER, visuals.eject_state.as_ref());
            set_layer(sprite, SCREEN_LAYER, visuals.screen_state.as_ref());
        }
        "Broken" => {
            hide_layer(sprite, UNSHADED_LAYER);
            hide_layer(sprite, SCREEN_LAYER);
            set_layer(sprite, BASE_LAYER, visuals.broken_state.as_ref());
        }
        _ => {
            hide_layer(sprite, UNSHADED_LAYER);
            hide_layer(sprite, SCREEN_LAYER);
        }
    }
}

fn update_visuals(world: &mut GameWorld, entity: GameEntity) {
    let Some(AppearanceValue::Text(state)) = world.appearance(entity, VISUAL_STATE).cloned() else {
        return;
    };
    let Some(visuals) = world.get::<VendingMachineVisuals>(entity).cloned() else {
        return;
    };
    let Some(mut sprite) = world.get::<Sprite>(entity).cloned() else {
        return;
    };
    apply_visual_state(&mut sprite, &visuals, &state);
    if world.get::<Sprite>(entity) != Some(&sprite) {
        world.entity_mut(entity).insert(sprite);
    }
}

/// Подписка вида автомата (клиентский `World`).
pub fn install(world: &mut GameWorld) {
    world.subscribe::<VendingMachineVisuals, AppearanceChange>(|world, entity, _| {
        update_visuals(world, entity);
    });
}

/// Окно автомата.
pub struct VendingUiPlugin;

impl Plugin for VendingUiPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .resource_mut::<WindowKinds>()
            .register(KIND, window);
        app.add_systems(Update, keys);
    }
}

#[cfg(test)]
mod tests {
    use astrocore_client::SpriteLayer;

    use super::*;
    use crate::vending::InventoryType;

    fn entry(id: &str, amount: u32) -> VendingMachineInventoryEntry {
        VendingMachineInventoryEntry {
            kind: InventoryType::Regular,
            id: id.into(),
            amount,
        }
    }

    #[test]
    fn categories_and_search_filter_the_list() {
        let world =
            crate::testing::world_with("- type: entity\n  id: Chips\n- type: entity\n  id: Cola\n");
        let snacks = InventoryCategory {
            name: "snacks".into(),
            starting: vec![("Chips".into(), 1)],
            ..InventoryCategory::default()
        };
        let drinks = InventoryCategory {
            name: "drinks".into(),
            starting: vec![("Cola".into(), 1)],
            ..InventoryCategory::default()
        };
        let empty = InventoryCategory {
            name: "empty".into(),
            ..InventoryCategory::default()
        };
        let inventory = vec![entry("Chips", 1), entry("Cola", 0)];
        let visible = visible_categories(&[snacks.clone(), drinks, empty], &inventory);
        assert_eq!(visible.len(), 2);
        // Одна категория — без вкладок.
        assert!(visible_categories(std::slice::from_ref(&snacks), &inventory).is_empty());
        let shown = shown_items(&world, &inventory, Some(&snacks), "");
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].0.id, "Chips");
        let found = shown_items(&world, &inventory, None, "co");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0.id, "Cola");
    }

    #[test]
    fn visual_state_drives_the_layers() {
        let layer = |key: &str, state: &str| SpriteLayer {
            map: vec![key.into()],
            state: Some(state.into()),
            ..SpriteLayer::default()
        };
        let mut sprite = Sprite {
            layers: vec![
                layer(BASE_LAYER, "off"),
                layer(UNSHADED_LAYER, "normal-unshaded"),
                layer(SCREEN_LAYER, "screen"),
            ],
            ..Sprite::default()
        };
        let visuals = VendingMachineVisuals {
            off_state: Some("off".into()),
            screen_state: Some("screen".into()),
            normal_state: Some("normal-unshaded".into()),
            eject_state: Some("eject-unshaded".into()),
            deny_state: Some("deny-unshaded".into()),
            broken_state: Some("broken".into()),
            loop_deny_animation: true,
        };
        apply_visual_state(&mut sprite, &visuals, "Eject");
        assert_eq!(sprite.layers[1].state.as_deref(), Some("eject-unshaded"));
        apply_visual_state(&mut sprite, &visuals, "Broken");
        assert_eq!(sprite.layers[0].state.as_deref(), Some("broken"));
        assert!(!sprite.layers[1].visible);
        assert!(!sprite.layers[2].visible);
        apply_visual_state(&mut sprite, &visuals, "Normal");
        assert_eq!(sprite.layers[0].state.as_deref(), Some("off"));
        assert!(sprite.layers[1].visible);
        assert_eq!(sprite.layers[1].state.as_deref(), Some("normal-unshaded"));
    }
}
