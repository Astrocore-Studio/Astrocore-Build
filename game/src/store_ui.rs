//! Окно магазина на клиенте: баланс, снятие наличных, возврат, поиск, вкладки категорий,
//! товары со значками, ценой и скидкой, подвал предателя. Образец — `StoreBoundUserInterface`,
//! `StoreMenu`, `StoreListingControl`, `StoreWithdrawWindow` клиента SS14 @ 2f4a2aad;
//! подмодули повторяют их части.
//!
//! Как в SS14: окно перестраивается по состоянию от сервера; отсчёт пополнения товара
//! обновляется каждую секунду (окно перестраивается только при идущем отсчёте).

pub mod icons;
pub mod listing;
pub mod menu;
pub mod withdraw;

use astrocore_client::{Game, KeyboardFocus, UiStyle, WindowKinds};
use astrocore_ui::OpenUis;
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::prelude::*;
use bevy_ecs::entity::Entity as GameEntity;
use bevy_ecs::world::World as GameWorld;

use crate::store::StoreUpdateState;

/// Вид окна магазина.
pub const KIND: &str = crate::store::components::STORE_UI_KIND;

const DISABLED: Color = Color::srgba(0.12, 0.12, 0.14, 1.0);
const DIM: Color = Color::srgb(0.6, 0.6, 0.65);
const SELECTED: Color = Color::srgba(0.20, 0.30, 0.45, 1.0);
const FIELD: Color = Color::srgba(0.12, 0.14, 0.18, 1.0);
const FIELD_FOCUSED: Color = Color::srgba(0.20, 0.24, 0.34, 1.0);

/// Поиск, вкладка и снятие наличных окна. Ресурс мира клиента.
#[derive(bevy_ecs::resource::Resource, Debug, Clone, Default, PartialEq)]
pub struct StoreMenu {
    pub store: Option<GameEntity>,
    pub search: String,
    pub focused: bool,
    /// Выбранная категория; пусто — первая.
    pub category: String,
    pub withdraw_open: bool,
    pub withdraw_amount: i32,
}

fn redraw(world: &mut GameWorld) {
    if let Some(mut open) = world.get_resource_mut::<OpenUis>() {
        open.revision += 1;
    }
}

/// Изменить состояние окна магазина `store` (другой магазин — с чистого листа) и
/// перерисовать.
pub fn edit_menu(world: &mut GameWorld, store: GameEntity, change: impl FnOnce(&mut StoreMenu)) {
    let mut menu = world.get_resource_or_insert_with(StoreMenu::default);
    if menu.store != Some(store) {
        *menu = StoreMenu {
            store: Some(store),
            ..StoreMenu::default()
        };
    }
    change(&mut menu);
    redraw(world);
}

/// Недоступная кнопка: серая надпись без действия.
fn disabled_button(commands: &mut Commands, parent: Entity, style: &UiStyle, text: &str) {
    let node = commands
        .spawn((
            ChildOf(parent),
            Node {
                padding: UiRect::axes(Val::Px(10.0), Val::Px(4.0)),
                margin: UiRect::top(Val::Px(6.0)),
                ..default()
            },
            BackgroundColor(DISABLED),
        ))
        .id();
    commands
        .spawn((ChildOf(node), style.text(text, 14.0)))
        .insert(TextColor(DIM));
}

fn open_store(world: &GameWorld) -> Option<GameEntity> {
    let store = world.get_resource::<StoreMenu>().and_then(|m| m.store)?;
    world
        .get_resource::<OpenUis>()?
        .list
        .iter()
        .any(|u| u.kind == KIND && u.entity == store)
        .then_some(store)
}

/// Набор в поиск: Backspace, Escape и Enter — конец набора.
fn keys(
    mut events: MessageReader<KeyboardInput>,
    mut game: ResMut<Game>,
    mut focus: ResMut<KeyboardFocus>,
) {
    let world = &mut game.0;
    let focused = world.get_resource::<StoreMenu>().is_some_and(|m| m.focused);
    if open_store(world).is_none() || !focused {
        if focused {
            world.resource_mut::<StoreMenu>().focused = false;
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
        let mut menu = world.resource_mut::<StoreMenu>();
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
    focus.0 = world.get_resource::<StoreMenu>().is_some_and(|m| m.focused);
}

/// Раз в секунду перерисовать окно, где идёт отсчёт пополнения товара (`FrameUpdate`).
fn tick(mut game: ResMut<Game>, time: Res<Time>, mut since: Local<f32>) {
    *since += time.delta_secs();
    if *since < 1.0 {
        return;
    }
    *since = 0.0;
    let world = &mut game.0;
    let time = menu::station_time(world);
    let counting = world.get_resource::<OpenUis>().is_some_and(|o| {
        o.list
            .iter()
            .filter(|u| u.kind == KIND)
            .filter_map(|u| u.state::<StoreUpdateState>())
            .any(|s| {
                s.listings
                    .iter()
                    .any(|l| listing::restock_left(l, time).is_some())
            })
    });
    if counting {
        redraw(world);
    }
}

/// Окно магазина.
pub struct StoreUiPlugin;

impl Plugin for StoreUiPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .resource_mut::<WindowKinds>()
            .register(KIND, menu::window);
        app.add_systems(Update, (keys, tick));
        // После перерисовки окон в `Update`: значки видны в том же кадре.
        app.add_systems(PostUpdate, icons::load_listing_icons);
    }
}

#[cfg(test)]
mod tests;
