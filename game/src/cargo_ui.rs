//! Окна карго на клиенте. Консоль заказов: счёт консоли, баланс, «заказано/вместимость»;
//! вкладка заказов — поиск (по названию и описанию) или категория, товары по алфавиту с ценой,
//! форма заказа (товар, описание, цена, кто заказал, причина, количество от 1 до вместимости),
//! заявки с «одобрить» (не для консоли, шлющей заказы на основной счёт) и «отменить»; у
//! консоли-принтера заявок нет. Вкладка переводов — лимит (и «без лимита»), снять наличными или
//! перевести на счёт другого отдела, сумма, кнопка (пока сумма не в лимите или идёт пауза —
//! серая), снятие лимита. Консоль продажи: оценка, число товаров, «оценить» и «продать».
//! Консоль наград: вкладка заданий (что собрать, награда, описание, номер, «печать этикетки»,
//! «пропустить» с отсчётом «мм:сс» до возможности) и история (новые сверху: время, выполнено
//! или кем пропущено). Образец — `CargoOrderConsoleBoundUserInterface`, `CargoConsoleMenu`,
//! `CargoConsoleOrderMenu`, `CargoOrderRow`, `CargoProductRow`,
//! `CargoPalletConsoleBoundUserInterface`, `CargoPalletMenu`,
//! `CargoBountyConsoleBoundUserInterface`, `CargoBountyMenu`, `BountyEntry`,
//! `BountyHistoryEntry` клиента SS14 @ 2f4a2aad.
//!
//! Значки: у товара — свой значок (`Icon`), у заявки — значок прототипа товара; полоса под
//! заголовком заявки — цвета счёта.
//!
//! Отличия: форма заказа — в том же окне, а не отдельным; выпадающие списки — ряды кнопок;
//! без всплывающих описаний (описание — в форме заказа); цвет в тексте (разметка) не
//! показывается.

use astrocore_client::{
    Game, KeyboardFocus, RichText, UiAction, UiStyle, UiTexture, WindowKinds, spawn_button,
    spawn_label,
};
use astrocore_ecs::GameTime;
use astrocore_loc::LocArg;
use astrocore_net::ClientNet;
use astrocore_ui::{OpenUi, OpenUis, UiWorldExt};
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::prelude::*;
use bevy::ui::DeprecatedInteraction as Interaction;
use bevy_ecs::entity::Entity as GameEntity;
use bevy_ecs::world::World as GameWorld;

use crate::cargo_bounty::{
    BOUNTY_UI_KEY, BountyPrintLabel, BountyResult, BountySkip, CargoBounty,
    CargoBountyConsoleState, cargo_bounty,
};
use crate::cargo_orders::{
    CargoConsoleAddOrder, CargoConsoleApproveOrder, CargoConsoleInterfaceState,
    CargoConsoleRemoveOrder, CargoConsoleToggleLimit, CargoConsoleWithdrawFunds,
    CargoOrderConsoleMode, CargoPalletAppraise, CargoPalletConsoleInterfaceState, CargoPalletSell,
    CargoProduct, ORDERS_UI_KEY, SALE_UI_KEY, cargo_product,
};
use crate::examine::loc;
use astrocore_loc::remove_markup;

const ORDERS_KIND: &str = "CargoOrderConsoleBoundUserInterface";
const BOUNTY_KIND: &str = "CargoBountyConsoleBoundUserInterface";
const SALE_KIND: &str = "CargoPalletConsoleBoundUserInterface";
const DISABLED: Color = Color::srgba(0.12, 0.12, 0.14, 1.0);
const DIM: Color = Color::srgb(0.6, 0.6, 0.65);
const SELECTED: Color = Color::srgba(0.20, 0.30, 0.45, 1.0);
const FIELD: Color = Color::srgba(0.12, 0.14, 0.18, 1.0);
const FIELD_FOCUSED: Color = Color::srgba(0.20, 0.24, 0.34, 1.0);

/// Поле ввода окна.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CargoField {
    Search,
    Requester,
    Reason,
    Amount,
    Transfer,
}

impl CargoField {
    fn digits_only(self) -> bool {
        matches!(self, CargoField::Amount | CargoField::Transfer)
    }
}

/// Вкладка окна заказов.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CargoTab {
    #[default]
    Orders,
    Funds,
}

/// Что набрано и выбрано в окне заказов. Ресурс мира клиента.
#[derive(bevy_ecs::resource::Resource, Debug, Clone, Default)]
pub struct CargoMenu {
    pub console: Option<GameEntity>,
    pub tab: CargoTab,
    pub search: String,
    /// Название категории; `None` — все.
    pub category: Option<String>,
    /// Товар в форме заказа.
    pub product: Option<String>,
    pub requester: String,
    pub reason: String,
    pub amount: String,
    /// Куда переводить; `None` — снять наличными.
    pub transfer_to: Option<String>,
    pub transfer: String,
    pub focus: Option<CargoField>,
}

impl CargoMenu {
    fn field_mut(&mut self, field: CargoField) -> &mut String {
        match field {
            CargoField::Search => &mut self.search,
            CargoField::Requester => &mut self.requester,
            CargoField::Reason => &mut self.reason,
            CargoField::Amount => &mut self.amount,
            CargoField::Transfer => &mut self.transfer,
        }
    }

    fn field(&self, field: CargoField) -> &str {
        match field {
            CargoField::Search => &self.search,
            CargoField::Requester => &self.requester,
            CargoField::Reason => &self.reason,
            CargoField::Amount => &self.amount,
            CargoField::Transfer => &self.transfer,
        }
    }
}

pub(crate) fn redraw(world: &mut GameWorld) {
    if let Some(mut open) = world.get_resource_mut::<OpenUis>() {
        open.revision += 1;
    }
}

/// Меню окна консоли: для другой консоли — заново.
fn menu_for(world: &mut GameWorld, console: GameEntity) -> bevy_ecs::world::Mut<'_, CargoMenu> {
    let mut menu = world.get_resource_or_insert_with(CargoMenu::default);
    if menu.console != Some(console) {
        *menu = CargoMenu {
            console: Some(console),
            ..CargoMenu::default()
        };
    }
    menu
}

fn client_seconds(world: &GameWorld) -> f64 {
    world
        .get_resource::<GameTime>()
        .map_or(0.0, |t| t.cur_time().as_secs_f64())
}

/// Категории товаров (`PopulateCategories`): по алфавиту, первой — «Все».
pub fn categories(world: &GameWorld, products: &[CargoProduct]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for product in products {
        let name = loc(world, &product.category, &[]);
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names.sort();
    names.insert(
        0,
        loc(
            world,
            "cargo-console-menu-populate-categories-all-text",
            &[],
        ),
    );
    names
}

/// Показанные товары (`PopulateProducts`): по алфавиту без учёта регистра; поиск — по названию
/// и описанию, без поиска — по категории.
pub fn shown_products(
    world: &GameWorld,
    products: &[CargoProduct],
    category: Option<&str>,
    search: &str,
) -> Vec<CargoProduct> {
    let mut list = products.to_vec();
    list.sort_by_key(|p| p.name.to_lowercase());
    let search = search.trim().to_lowercase();
    list.into_iter()
        .filter(|p| match (search.is_empty(), category) {
            (true, None) => true,
            (true, Some(category)) => loc(world, &p.category, &[]) == category,
            (false, _) => {
                p.name.to_lowercase().contains(&search)
                    || p.description.to_lowercase().contains(&search)
            }
        })
        .collect()
}

/// Можно ли заказать столько (`AddOrder`).
pub fn amount_allowed(amount: i32, capacity: i32) -> bool {
    (1..=capacity).contains(&amount)
}

/// Предел перевода (`TransferLimitLabel`).
pub fn transfer_limit(state: &CargoConsoleInterfaceState) -> i32 {
    (f64::from(state.balance) * f64::from(state.transfer_limit)) as i32
}

/// Доступна ли кнопка перевода (`AccountActionButton.Disabled`).
pub fn transfer_allowed(state: &CargoConsoleInterfaceState, amount: i32, now: f64) -> bool {
    amount > 0
        && f64::from(amount) <= f64::from(state.balance) * f64::from(state.transfer_limit)
        && now >= state.next_account_action_time
}

pub(crate) fn account_code(world: &GameWorld, account: &str) -> String {
    crate::cargo::cargo_account(world, account)
        .map_or_else(|| account.to_owned(), |a| loc(world, &a.code, &[]))
}

pub(crate) fn text(world: &GameWorld, key: &str, args: &[(&str, LocArg)]) -> String {
    remove_markup(&loc(world, key, args))
}

/// Кнопка; выключенная — серая и без действия.
pub(crate) fn button(
    commands: &mut Commands,
    parent: Entity,
    style: &UiStyle,
    label: &str,
    enabled: bool,
    action: UiAction,
) -> Entity {
    if enabled {
        return spawn_button(commands, parent, style, label, action);
    }
    let node = commands
        .spawn((
            ChildOf(parent),
            Node {
                padding: UiRect::axes(Val::Px(10.0), Val::Px(4.0)),
                ..default()
            },
            BackgroundColor(DISABLED),
        ))
        .id();
    commands
        .spawn((ChildOf(node), style.text(label, 14.0)))
        .insert(TextColor(DIM));
    node
}

pub(crate) fn row(commands: &mut Commands, parent: Entity) -> Entity {
    commands
        .spawn((
            ChildOf(parent),
            Node {
                align_items: AlignItems::Center,
                column_gap: Val::Px(8.0),
                flex_wrap: FlexWrap::Wrap,
                ..default()
            },
        ))
        .id()
}

/// Значок 32×32 (`TextureRect` строк товаров и заявок); `first` — перед текстом кнопки.
pub(crate) fn spawn_icon(commands: &mut Commands, parent: Entity, texture: UiTexture, first: bool) {
    let icon = commands
        .spawn((
            Node {
                width: Val::Px(32.0),
                height: Val::Px(32.0),
                flex_shrink: 0.0,
                margin: UiRect::right(Val::Px(6.0)),
                ..default()
            },
            texture,
        ))
        .id();
    if first {
        commands.entity(parent).insert_children(0, &[icon]);
    } else {
        commands.entity(parent).add_child(icon);
    }
}

pub(crate) fn column(commands: &mut Commands, parent: Entity) -> Entity {
    commands
        .spawn((
            ChildOf(parent),
            Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(2.0),
                ..default()
            },
        ))
        .id()
}

/// Поле ввода: щелчок — набор с клавиатуры.
#[allow(clippy::too_many_arguments)]
fn input(
    commands: &mut Commands,
    parent: Entity,
    style: &UiStyle,
    menu: &CargoMenu,
    console: GameEntity,
    field: CargoField,
    placeholder: &str,
    width: f32,
) {
    let focused = menu.focus == Some(field);
    let value = menu.field(field);
    let shown = if focused {
        format!("{value}_")
    } else if value.is_empty() {
        placeholder.to_owned()
    } else {
        value.to_owned()
    };
    let node = commands
        .spawn((
            ChildOf(parent),
            Interaction::default(),
            Node {
                min_height: Val::Px(24.0),
                min_width: Val::Px(width),
                padding: UiRect::axes(Val::Px(6.0), Val::Px(4.0)),
                margin: UiRect::vertical(Val::Px(2.0)),
                ..default()
            },
            BackgroundColor(if focused { FIELD_FOCUSED } else { FIELD }),
            UiAction::new(move |world| {
                menu_for(world, console).focus = Some(field);
                redraw(world);
            }),
        ))
        .id();
    let label = commands
        .spawn((ChildOf(node), style.text(shown, 13.0)))
        .id();
    if value.is_empty() && !focused {
        commands.entity(label).insert(TextColor(DIM));
    }
}

/// Строка разметки (`RichTextLabel`).
pub(crate) fn rich_label(commands: &mut Commands, parent: Entity, markup: &str) {
    commands.spawn((ChildOf(parent), RichText::new(markup, 14.0)));
}

fn labeled(commands: &mut Commands, parent: Entity, style: &UiStyle, label: &str, value: &str) {
    let line = row(commands, parent);
    spawn_label(commands, line, style, label);
    spawn_label(commands, line, style, value);
}

fn orders_window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let console = ui.entity;
    let state = ui.state::<CargoConsoleInterfaceState>().unwrap_or_default();
    let menu = world
        .get_resource::<CargoMenu>()
        .filter(|m| m.console == Some(console))
        .cloned()
        .unwrap_or_default();
    let account = crate::cargo::cargo_account(world, &state.account);
    let account_name = match &account {
        Some(a) => loc(
            world,
            "cargo-console-menu-account-name-format",
            &[
                (
                    "color",
                    LocArg::from(a.color.unwrap_or(astrocore_math::Color::WHITE).to_hex()),
                ),
                ("name", LocArg::from(loc(world, &a.name, &[]))),
                ("code", LocArg::from(loc(world, &a.code, &[]))),
            ],
        ),
        None => loc(world, "cargo-console-menu-account-name-none-text", &[]),
    };
    let points = |amount: i32| {
        text(
            world,
            "cargo-console-menu-points-amount",
            &[("amount", LocArg::from(amount.to_string()))],
        )
    };
    let line = row(commands, content);
    spawn_label(
        commands,
        line,
        style,
        &loc(world, "cargo-console-menu-account-name-label", &[]),
    );
    rich_label(commands, line, &account_name);
    labeled(
        commands,
        content,
        style,
        &loc(world, "cargo-console-menu-points-label", &[]),
        &points(state.balance),
    );
    labeled(
        commands,
        content,
        style,
        &loc(world, "cargo-console-menu-order-capacity-label", &[]),
        &loc(
            world,
            "cargo-console-menu-order-capacity-number",
            &[
                ("count", LocArg::from(i64::from(state.count))),
                ("capacity", LocArg::from(i64::from(state.capacity))),
            ],
        ),
    );

    let tabs = row(commands, content);
    for (tab, key) in [
        (CargoTab::Orders, "cargo-console-menu-tab-title-orders"),
        (CargoTab::Funds, "cargo-console-menu-tab-title-funds"),
    ] {
        let tab_button = spawn_button(
            commands,
            tabs,
            style,
            &loc(world, key, &[]),
            UiAction::new(move |world| {
                let mut menu = menu_for(world, console);
                menu.tab = tab;
                menu.focus = None;
                redraw(world);
            }),
        );
        if menu.tab == tab {
            commands
                .entity(tab_button)
                .insert(BackgroundColor(SELECTED));
        }
    }
    match menu.tab {
        CargoTab::Orders => orders_tab(commands, content, world, style, console, &state, &menu),
        CargoTab::Funds => funds_tab(commands, content, world, style, console, &state, &menu),
    }
}

fn orders_tab(
    commands: &mut Commands,
    content: Entity,
    world: &GameWorld,
    style: &UiStyle,
    console: GameEntity,
    state: &CargoConsoleInterfaceState,
    menu: &CargoMenu,
) {
    let products: Vec<CargoProduct> = state
        .products
        .iter()
        .filter_map(|id| cargo_product(world, id))
        .collect();
    let body = row(commands, content);
    let left = column(commands, body);
    input(
        commands,
        left,
        style,
        menu,
        console,
        CargoField::Search,
        &loc(world, "cargo-console-menu-search-bar-placeholder", &[]),
        320.0,
    );
    let names = categories(world, &products);
    let tabs = row(commands, left);
    for (index, name) in names.iter().enumerate() {
        let category = (index > 0).then(|| name.clone());
        let chosen = menu.category == category;
        let button = spawn_button(
            commands,
            tabs,
            style,
            name,
            UiAction::new(move |world| {
                menu_for(world, console).category = category.clone();
                redraw(world);
            }),
        );
        if chosen {
            commands.entity(button).insert(BackgroundColor(SELECTED));
        }
    }
    let list = commands
        .spawn((
            ChildOf(left),
            Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(2.0),
                max_height: Val::Px(320.0),
                overflow: Overflow::scroll_y(),
                ..default()
            },
        ))
        .id();
    for product in shown_products(world, &products, menu.category.as_deref(), &menu.search) {
        let cost = text(
            world,
            "cargo-console-menu-points-amount",
            &[("amount", LocArg::from(product.cost.to_string()))],
        );
        let id = product.id.clone();
        let button = spawn_button(
            commands,
            list,
            style,
            &format!("{}  {cost}", product.name),
            UiAction::new(move |world| {
                let requester = world
                    .get_resource::<ClientNet>()
                    .and_then(|n| n.attached)
                    .and_then(|user| crate::access::identity_short_info(world, user))
                    .unwrap_or_else(|| loc(world, "cargo-console-paper-approver-default", &[]));
                let mut menu = menu_for(world, console);
                menu.product = Some(id.clone());
                menu.requester = requester;
                menu.reason.clear();
                menu.amount = "1".into();
                menu.focus = None;
                redraw(world);
            }),
        );
        if let Some(icon) = &product.icon {
            spawn_icon(commands, button, icon.ui_texture(), true);
        }
        if menu.product.as_deref() == Some(product.id.as_str()) {
            commands.entity(button).insert(BackgroundColor(SELECTED));
        }
    }
    if let Some(product) = menu
        .product
        .as_deref()
        .and_then(|id| cargo_product(world, id))
    {
        order_form(commands, left, world, style, console, state, menu, &product);
    }
    if state.mode != CargoOrderConsoleMode::PrintSlip {
        requests(commands, body, world, style, console, state);
    }
}

/// Форма заказа (`CargoConsoleOrderMenu`).
#[allow(clippy::too_many_arguments)]
fn order_form(
    commands: &mut Commands,
    parent: Entity,
    world: &GameWorld,
    style: &UiStyle,
    console: GameEntity,
    state: &CargoConsoleInterfaceState,
    menu: &CargoMenu,
    product: &CargoProduct,
) {
    let form = column(commands, parent);
    spawn_label(
        commands,
        form,
        style,
        &loc(world, "cargo-console-order-menu-title", &[]),
    );
    labeled(
        commands,
        form,
        style,
        &loc(world, "cargo-console-order-menu-product-label", &[]),
        &product.name,
    );
    labeled(
        commands,
        form,
        style,
        &loc(world, "cargo-console-order-menu-description-label", &[]),
        &product.description,
    );
    labeled(
        commands,
        form,
        style,
        &loc(world, "cargo-console-order-menu-cost-label", &[]),
        &text(
            world,
            "cargo-console-menu-points-amount",
            &[("amount", LocArg::from(product.cost.to_string()))],
        ),
    );
    for (field, key, width) in [
        (
            CargoField::Requester,
            "cargo-console-order-menu-requester-label",
            240.0,
        ),
        (
            CargoField::Reason,
            "cargo-console-order-menu-reason-label",
            240.0,
        ),
        (
            CargoField::Amount,
            "cargo-console-order-menu-amount-label",
            60.0,
        ),
    ] {
        let line = row(commands, form);
        spawn_label(commands, line, style, &loc(world, key, &[]));
        input(commands, line, style, menu, console, field, "", width);
    }
    let amount = menu.amount.parse::<i32>().unwrap_or(0);
    let message = CargoConsoleAddOrder {
        requester: menu.requester.clone(),
        reason: menu.reason.clone(),
        cargo_product_id: product.id.clone(),
        amount,
    };
    button(
        commands,
        form,
        style,
        &loc(world, "cargo-console-order-menu-submit-button", &[]),
        amount_allowed(amount, state.capacity),
        UiAction::new(move |world| {
            world.send_ui_message(console, ORDERS_UI_KEY, &message);
            let mut menu = menu_for(world, console);
            menu.product = None;
            menu.focus = None;
            redraw(world);
        }),
    );
}

/// Заявки (`PopulateOrders`): одобренные не показываются.
fn requests(
    commands: &mut Commands,
    parent: Entity,
    world: &GameWorld,
    style: &UiStyle,
    console: GameEntity,
    state: &CargoConsoleInterfaceState,
) {
    let right = column(commands, parent);
    spawn_label(
        commands,
        right,
        style,
        &loc(world, "cargo-console-menu-requests-label", &[]),
    );
    let list = commands
        .spawn((
            ChildOf(right),
            Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(6.0),
                max_height: Val::Px(360.0),
                min_width: Val::Px(260.0),
                overflow: Overflow::scroll_y(),
                ..default()
            },
        ))
        .id();
    for order in state.orders.iter().filter(|o| !o.approved) {
        let Some(product) = cargo_product(world, &order.product) else {
            continue;
        };
        let entry = column(commands, list);
        spawn_label(
            commands,
            entry,
            style,
            &loc(
                world,
                "cargo-console-menu-order-row-title",
                &[
                    ("productName", LocArg::from(product.name.clone())),
                    ("orderAmount", LocArg::from(i64::from(order.order_quantity))),
                    ("orderPrice", LocArg::from(i64::from(product.cost))),
                ],
            ),
        );
        let color = crate::cargo::cargo_account(world, &order.account)
            .and_then(|a| a.color)
            .unwrap_or(astrocore_math::Color::WHITE);
        commands.spawn((
            ChildOf(entry),
            Node {
                height: Val::Px(2.0),
                ..default()
            },
            BackgroundColor(Color::srgba(color.r, color.g, color.b, color.a)),
        ));
        let info = row(commands, entry);
        spawn_icon(
            commands,
            info,
            UiTexture::prototype(&product.product),
            false,
        );
        let entry = column(commands, info);
        let requester = if order.requester.is_empty() {
            loc(
                world,
                "cargo-console-menu-order-row-alerts-requester-unknown",
                &[],
            )
        } else {
            order.requester.clone()
        };
        let account_color = crate::cargo::cargo_account(world, &order.account)
            .and_then(|a| a.color)
            .unwrap_or(astrocore_math::Color::WHITE);
        rich_label(
            commands,
            entry,
            &loc(
                world,
                "cargo-console-menu-populate-orders-cargo-order-row-product-name-text",
                &[
                    ("orderRequester", LocArg::from(requester)),
                    ("accountColor", LocArg::from(account_color.to_hex())),
                    ("account", LocArg::from(account_code(world, &order.account))),
                ],
            ),
        );
        let reason = if order.reason.is_empty() {
            loc(
                world,
                "cargo-console-menu-order-row-alerts-reason-absent",
                &[],
            )
        } else {
            order.reason.clone()
        };
        spawn_label(
            commands,
            entry,
            style,
            &loc(
                world,
                "cargo-console-menu-order-row-product-description",
                &[("orderReason", LocArg::from(reason))],
            ),
        );
        let buttons = row(commands, entry);
        let id = order.order_id;
        if state.mode != CargoOrderConsoleMode::SendToPrimary {
            let full = state.count >= state.capacity;
            spawn_button(
                commands,
                buttons,
                style,
                &loc(world, "cargo-console-menu-order-row-button-approve", &[]),
                UiAction::new(move |world| {
                    // Как в SS14: при полной вместимости клиент не шлёт одобрение.
                    if !full {
                        world.send_ui_message(
                            console,
                            ORDERS_UI_KEY,
                            &CargoConsoleApproveOrder { order_id: id },
                        );
                    }
                }),
            );
        }
        spawn_button(
            commands,
            buttons,
            style,
            &loc(world, "cargo-console-menu-order-row-button-cancel", &[]),
            UiAction::new(move |world| {
                world.send_ui_message(
                    console,
                    ORDERS_UI_KEY,
                    &CargoConsoleRemoveOrder { order_id: id },
                );
            }),
        );
    }
}

/// Вкладка переводов.
fn funds_tab(
    commands: &mut Commands,
    content: Entity,
    world: &GameWorld,
    style: &UiStyle,
    console: GameEntity,
    state: &CargoConsoleInterfaceState,
    menu: &CargoMenu,
) {
    let limit = row(commands, content);
    spawn_label(
        commands,
        limit,
        style,
        &text(
            world,
            "cargo-console-menu-account-action-transfer-limit",
            &[("limit", LocArg::from(i64::from(transfer_limit(state))))],
        ),
    );
    if state.transfer_unbounded {
        rich_label(
            commands,
            limit,
            &loc(
                world,
                "cargo-console-menu-account-action-transfer-limit-unlimited-notifier",
                &[],
            ),
        );
    }
    spawn_label(
        commands,
        content,
        style,
        &text(world, "cargo-console-menu-account-action-select", &[]),
    );
    let options = row(commands, content);
    let mut choices = vec![(
        None,
        loc(
            world,
            "cargo-console-menu-account-action-option-withdraw",
            &[],
        ),
    )];
    choices.extend(state.other_accounts.iter().map(|account| {
        let label = loc(
            world,
            "cargo-console-menu-account-action-option-transfer",
            &[("code", LocArg::from(account_code(world, account)))],
        );
        (Some(account.clone()), label)
    }));
    for (target, label) in choices {
        let chosen = menu.transfer_to == target;
        let option = spawn_button(
            commands,
            options,
            style,
            &label,
            UiAction::new(move |world| {
                menu_for(world, console).transfer_to = target.clone();
                redraw(world);
            }),
        );
        if chosen {
            commands.entity(option).insert(BackgroundColor(SELECTED));
        }
    }
    let line = row(commands, content);
    spawn_label(
        commands,
        line,
        style,
        &text(world, "cargo-console-menu-account-action-amount", &[]),
    );
    input(
        commands,
        line,
        style,
        menu,
        console,
        CargoField::Transfer,
        "0",
        80.0,
    );
    let amount = menu.transfer.parse::<i32>().unwrap_or(0);
    let message = CargoConsoleWithdrawFunds {
        account: menu.transfer_to.clone(),
        amount,
    };
    let buttons = row(commands, content);
    button(
        commands,
        buttons,
        style,
        &loc(world, "cargo-console-menu-account-action-button", &[]),
        transfer_allowed(state, amount, client_seconds(world)),
        UiAction::new(move |world| {
            world.send_ui_message(console, ORDERS_UI_KEY, &message);
        }),
    );
    spawn_button(
        commands,
        buttons,
        style,
        &loc(world, "cargo-console-menu-toggle-account-lock-button", &[]),
        UiAction::new(move |world| {
            world.send_ui_message(console, ORDERS_UI_KEY, &CargoConsoleToggleLimit);
        }),
    );
}

/// Окно продажи (`CargoPalletMenu`): до первой оценки — «нет товаров».
fn sale_window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let console = ui.entity;
    let state = ui.state::<CargoPalletConsoleInterfaceState>();
    let none = loc(world, "cargo-pallet-menu-no-goods-text", &[]);
    let (appraisal, count) = match state {
        Some(s) => (
            text(
                world,
                "cargo-console-menu-points-amount",
                &[("amount", LocArg::from(s.appraisal.to_string()))],
            ),
            s.count.to_string(),
        ),
        None => (none.clone(), none),
    };
    labeled(
        commands,
        content,
        style,
        &loc(world, "cargo-pallet-menu-appraisal-label", &[]),
        &appraisal,
    );
    labeled(
        commands,
        content,
        style,
        &loc(world, "cargo-pallet-menu-count-label", &[]),
        &count,
    );
    let enabled = state.is_none_or(|s| s.enabled);
    let buttons = row(commands, content);
    button(
        commands,
        buttons,
        style,
        &loc(world, "cargo-pallet-appraise-button", &[]),
        enabled,
        UiAction::new(move |world| {
            world.send_ui_message(console, SALE_UI_KEY, &CargoPalletAppraise);
        }),
    );
    button(
        commands,
        buttons,
        style,
        &loc(world, "cargo-pallet-sell-button", &[]),
        enabled,
        UiAction::new(move |world| {
            world.send_ui_message(console, SALE_UI_KEY, &CargoPalletSell);
        }),
    );
}

/// Вкладка окна наград: `false` — задания, `true` — история. Ресурс мира клиента.
#[derive(bevy_ecs::resource::Resource, Debug, Clone, Copy, Default)]
pub struct BountyHistoryTab(pub bool);

/// Что собрать (`bounty-console-manifest-label`): строки через запятую.
pub fn manifest(world: &GameWorld, bounty: &CargoBounty) -> String {
    let items: Vec<String> = bounty
        .entries
        .iter()
        .map(|entry| {
            loc(
                world,
                "bounty-console-manifest-entry",
                &[
                    ("amount", LocArg::from(i64::from(entry.amount))),
                    ("item", LocArg::from(loc(world, &entry.name, &[]))),
                ],
            )
        })
        .collect();
    loc(
        world,
        "bounty-console-manifest-label",
        &[("item", LocArg::from(items.join(", ")))],
    )
}

/// Надпись кнопки пропуска (`UpdateSkipButton`): отсчёт «мм:сс» или «пропустить».
pub fn skip_label(world: &GameWorld, next_skip_time: f64) -> Option<String> {
    let left = next_skip_time - client_seconds(world);
    if left > 0.0 {
        let seconds = left as u64;
        return Some(format!("{:02}:{:02}", seconds / 60 % 60, seconds % 60));
    }
    None
}

/// Время записи истории (`hh:mm:ss`).
pub fn timestamp(seconds: f64) -> String {
    let seconds = seconds.max(0.0) as u64;
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600 % 24,
        seconds / 60 % 60,
        seconds % 60
    )
}

fn bounty_window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let console = ui.entity;
    let state = ui.state::<CargoBountyConsoleState>().unwrap_or_default();
    let history_tab = world
        .get_resource::<BountyHistoryTab>()
        .is_some_and(|t| t.0);
    let tabs = row(commands, content);
    for (history, key) in [
        (false, "bounty-console-tab-available-label"),
        (true, "bounty-console-tab-history-label"),
    ] {
        let tab = spawn_button(
            commands,
            tabs,
            style,
            &loc(world, key, &[]),
            UiAction::new(move |world| {
                world.insert_resource(BountyHistoryTab(history));
                redraw(world);
            }),
        );
        if history == history_tab {
            commands.entity(tab).insert(BackgroundColor(SELECTED));
        }
    }
    let list = commands
        .spawn((
            ChildOf(content),
            Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(8.0),
                max_height: Val::Px(420.0),
                min_width: Val::Px(420.0),
                overflow: Overflow::scroll_y(),
                ..default()
            },
        ))
        .id();
    if history_tab {
        if state.history.is_empty() {
            spawn_label(
                commands,
                list,
                style,
                &loc(world, "bounty-console-history-empty-label", &[]),
            );
        }
        // Новые сверху.
        for record in state.history.iter().rev() {
            let Some(bounty) = cargo_bounty(world, &record.bounty) else {
                continue;
            };
            let entry = column(commands, list);
            rich_label(commands, entry, &manifest(world, &bounty));
            rich_label(
                commands,
                entry,
                &loc(
                    world,
                    "bounty-console-reward-label",
                    &[("reward", LocArg::from(i64::from(bounty.reward)))],
                ),
            );
            rich_label(
                commands,
                entry,
                &loc(
                    world,
                    "bounty-console-id-label",
                    &[("id", LocArg::from(record.id.clone()))],
                ),
            );
            spawn_label(commands, entry, style, &timestamp(record.timestamp));
            let notice = match record.result {
                BountyResult::Completed => {
                    loc(world, "bounty-console-history-notice-completed-label", &[])
                }
                BountyResult::Skipped => loc(
                    world,
                    "bounty-console-history-notice-skipped-label",
                    &[(
                        "id",
                        LocArg::from(record.actor_name.clone().unwrap_or_default()),
                    )],
                ),
            };
            rich_label(commands, entry, &notice);
        }
        return;
    }
    let skip = skip_label(world, state.next_skip_time);
    for data in &state.bounties {
        let Some(bounty) = cargo_bounty(world, &data.bounty) else {
            continue;
        };
        let entry = column(commands, list);
        rich_label(commands, entry, &manifest(world, &bounty));
        rich_label(
            commands,
            entry,
            &loc(
                world,
                "bounty-console-reward-label",
                &[("reward", LocArg::from(i64::from(bounty.reward)))],
            ),
        );
        rich_label(
            commands,
            entry,
            &loc(
                world,
                "bounty-console-description-label",
                &[(
                    "description",
                    LocArg::from(loc(world, &bounty.description, &[])),
                )],
            ),
        );
        rich_label(
            commands,
            entry,
            &loc(
                world,
                "bounty-console-id-label",
                &[("id", LocArg::from(data.id.clone()))],
            ),
        );
        let buttons = row(commands, entry);
        let print = BountyPrintLabel {
            bounty_id: data.id.clone(),
        };
        spawn_button(
            commands,
            buttons,
            style,
            &loc(world, "bounty-console-label-button-text", &[]),
            UiAction::new(move |world| world.send_ui_message(console, BOUNTY_UI_KEY, &print)),
        );
        let message = BountySkip {
            bounty_id: data.id.clone(),
        };
        button(
            commands,
            buttons,
            style,
            &skip
                .clone()
                .unwrap_or_else(|| loc(world, "bounty-console-skip-button-text", &[])),
            skip.is_none(),
            UiAction::new(move |world| world.send_ui_message(console, BOUNTY_UI_KEY, &message)),
        );
    }
}

fn bounty_open(world: &GameWorld) -> bool {
    world
        .get_resource::<OpenUis>()
        .is_some_and(|o| o.list.iter().any(|u| u.kind == BOUNTY_KIND))
}

fn orders_open(world: &GameWorld, console: Option<GameEntity>) -> bool {
    world.get_resource::<OpenUis>().is_some_and(|o| {
        o.list
            .iter()
            .any(|u| u.kind == ORDERS_KIND && (console.is_none() || Some(u.entity) == console))
    })
}

/// Набор в поле: Backspace, Escape и Enter — конец набора; в числах — только цифры.
fn keys(
    mut events: MessageReader<KeyboardInput>,
    mut game: ResMut<Game>,
    mut focus: ResMut<KeyboardFocus>,
) {
    let world = &mut game.0;
    let console = world.get_resource::<CargoMenu>().and_then(|m| m.console);
    let field = world.get_resource::<CargoMenu>().and_then(|m| m.focus);
    let Some(field) = field.filter(|_| console.is_some() && orders_open(world, console)) else {
        if field.is_some() {
            world.resource_mut::<CargoMenu>().focus = None;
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
        let mut menu = world.resource_mut::<CargoMenu>();
        match &event.logical_key {
            Key::Escape | Key::Enter => menu.focus = None,
            Key::Backspace => {
                menu.field_mut(field).pop();
            }
            Key::Space if !field.digits_only() => menu.field_mut(field).push(' '),
            Key::Character(typed) => {
                let value = menu.field_mut(field);
                value.extend(
                    typed.chars().filter(|c| {
                        !c.is_control() && (!field.digits_only() || c.is_ascii_digit())
                    }),
                );
                if field.digits_only() {
                    // Не больше, чем влезает в число.
                    value.truncate(9);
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
        .get_resource::<CargoMenu>()
        .is_some_and(|m| m.focus.is_some());
}

/// Пауза перевода и отсчёт пропуска награды: окна перерисовываются раз в секунду.
fn tick_clock(mut game: ResMut<Game>, mut shown: Local<u64>) {
    let world = &mut game.0;
    if !orders_open(world, None) && !bounty_open(world) {
        return;
    }
    let second = client_seconds(world) as u64;
    if *shown != second {
        *shown = second;
        redraw(world);
    }
}

/// Окна консолей карго.
pub struct CargoUiPlugin;

impl Plugin for CargoUiPlugin {
    fn build(&self, app: &mut App) {
        let mut kinds = app.world_mut().resource_mut::<WindowKinds>();
        kinds.register(ORDERS_KIND, orders_window);
        kinds.register(SALE_KIND, sale_window);
        kinds.register(BOUNTY_KIND, bounty_window);
        app.add_systems(PreUpdate, keys.after(bevy::input::InputSystems));
        app.add_systems(Update, tick_clock);
    }
}

#[cfg(test)]
mod tests;
