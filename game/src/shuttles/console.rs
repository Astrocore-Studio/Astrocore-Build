//! Консоль шаттла и пилот: открывший окно консоли (с тегом `CanPilot`, запитанной и
//! закреплённой) садится за неё — получает `Pilot`, значок тревоги, отдалённую камеру и не
//! ходит; клавиши шаттла (свой контекст ввода `shuttle`) зажимают кнопки пилота. Закрыл окно,
//! нажал значок, не может дотянуться до консоли — встаёт. Окно получает дальность радара.
//! Образец — `ShuttleConsoleSystem` (`TryPilot`, `AddPilot`, `RemovePilot`, `ClearPilots`,
//! `UpdateState`, `Update`), `SharedShuttleConsoleSystem`, `PilotComponent`,
//! `ShuttleConsoleComponent`, `RadarConsoleComponent`, `RadarConsoleSystem`,
//! `SharedMoverController.HandleShuttleInput` SS14 @ 2f4a2aad.
//!
//! Как в SS14: повторное открытие той же консоли пилотом ставит его, но не сажает снова.
//! Отличие: ввод без долей такта (`subTick`): кнопка действует целый такт.
//! Экран карты с прыжками — `console_ftl`, экран стыковки — `console_dock`.
//! Консоль дрона работает через найденную консоль шаттла (`drone`): окно получает её
//! дальность и её грид.
//! Отличие: вместо координат и угла консоли (`Coordinates`, `Angle`) окно получает саму
//! консоль, место клиент берёт сам; без консоли клиент рисует вокруг открытой.
//! Нет пока: масштаба видимости (`PvsScale`).

use astrocore_ecs::{ComponentShutdown, EventWorldExt, MapInit, RegistryWorldExt};
use astrocore_input::{BoundKeyState, InputWorldExt};
use astrocore_map::{AnchorStateChanged, EntityCoordinates, Transform, TransformWorldExt};
use astrocore_math::Vec2;
use astrocore_net::{NetEntity, NetRegistryWorldExt};
use astrocore_ui::{BoundUiClosed, UiWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::action_blocker::{ActionBlockerWorldExt, UpdateCanMove};
use crate::activatable_ui::AfterActivatableUiOpen;
use crate::alerts::AlertClicked;
use crate::examine::loc;
use crate::popups::{PopupType, PopupWorldExt};
use crate::power::PowerChanged;
use crate::tag::TagWorldExt;

/// Окно консоли шаттла (`ShuttleConsoleUiKey.Key`).
pub const SHUTTLE_CONSOLE_UI_KEY: &str = "enum.ShuttleConsoleUiKey.Key";
/// Вид окна консоли (`ShuttleConsoleBoundUserInterface`).
pub const SHUTTLE_CONSOLE_UI_KIND: &str = "ShuttleConsoleBoundUserInterface";
/// Окно радара (`RadarConsoleUiKey.Key`).
pub const RADAR_CONSOLE_UI_KEY: &str = "enum.RadarConsoleUiKey.Key";
/// Вид окна радара (`RadarConsoleBoundUserInterface`).
pub const RADAR_CONSOLE_UI_KIND: &str = "RadarConsoleBoundUserInterface";
/// Тег того, кто может пилотировать (`CanPilotTag`).
pub const CAN_PILOT_TAG: &str = "CanPilot";
/// Значок нажат — встать из-за консоли (`StopPilotingAlertEvent`).
pub const STOP_PILOTING_EVENT: &str = "StopPilotingAlertEvent";
/// Дальность радара по умолчанию (`SharedRadarConsoleSystem.DefaultMaxRange`).
pub const DEFAULT_MAX_RANGE: f32 = 256.0;

/// Кнопки пилота (`ShuttleButtons`).
pub mod buttons {
    pub const STRAFE_UP: u8 = 1 << 0;
    pub const STRAFE_DOWN: u8 = 1 << 1;
    pub const STRAFE_LEFT: u8 = 1 << 2;
    pub const STRAFE_RIGHT: u8 = 1 << 3;
    pub const ROTATE_LEFT: u8 = 1 << 4;
    pub const ROTATE_RIGHT: u8 = 1 << 5;
    pub const BRAKE: u8 = 1 << 6;
}

/// Функции ввода шаттла и их кнопки (`ContentKeyFunctions.Shuttle*`).
pub const SHUTTLE_FUNCTIONS: [(&str, u8); 7] = [
    ("ShuttleStrafeUp", buttons::STRAFE_UP),
    ("ShuttleStrafeDown", buttons::STRAFE_DOWN),
    ("ShuttleStrafeLeft", buttons::STRAFE_LEFT),
    ("ShuttleStrafeRight", buttons::STRAFE_RIGHT),
    ("ShuttleRotateLeft", buttons::ROTATE_LEFT),
    ("ShuttleRotateRight", buttons::ROTATE_RIGHT),
    ("ShuttleBrake", buttons::BRAKE),
];

/// Консоль шаттла (`ShuttleConsoleComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShuttleConsole {
    #[serde(skip)]
    pub subscribed_pilots: Vec<Entity>,
    /// Зум камеры пилота.
    #[serde(default = "zoom")]
    pub zoom: Vec2,
}

impl Default for ShuttleConsole {
    fn default() -> Self {
        Self {
            subscribed_pilots: Vec::new(),
            zoom: zoom(),
        }
    }
}

fn zoom() -> Vec2 {
    Vec2::new(1.5, 1.5)
}

/// Радар (`RadarConsoleComponent`).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RadarConsole {
    #[serde(default = "range")]
    pub max_range: f32,
    #[serde(default)]
    pub follow_entity: bool,
}

impl Default for RadarConsole {
    fn default() -> Self {
        Self {
            max_range: DEFAULT_MAX_RANGE,
            follow_entity: false,
        }
    }
}

fn range() -> f32 {
    DEFAULT_MAX_RANGE
}

/// Пилот (`PilotComponent`). Клиент по нему включает контекст ввода `shuttle`.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pilot {
    #[serde(skip)]
    pub console: Option<Entity>,
    #[serde(skip)]
    pub position: Option<EntityCoordinates>,
    /// Зажатые кнопки (`HeldButtons`).
    #[serde(skip)]
    pub held_buttons: u8,
    #[serde(default = "piloting_alert")]
    pub piloting_alert: String,
}

impl Default for Pilot {
    fn default() -> Self {
        Self {
            console: None,
            position: None,
            held_buttons: 0,
            piloting_alert: piloting_alert(),
        }
    }
}

fn piloting_alert() -> String {
    "PilotingShuttle".into()
}

/// Состояние окна навигации (`NavInterfaceState`): дальность, вращать ли с консолью и
/// консоль, вокруг которой радар.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NavUiState {
    pub max_range: f32,
    pub rotate_with_entity: bool,
    pub console: Option<NetEntity>,
}

/// Ввод пилота за такт (`GetPilotVelocityInput`): смещение, поворот, тормоз.
pub fn pilot_velocity_input(pilot: &Pilot) -> (Vec2, f32, f32) {
    let held = pilot.held_buttons;
    let on = |button| held & button != 0;
    let mut strafe = Vec2::ZERO;
    if on(buttons::STRAFE_LEFT) {
        strafe.x -= 1.0;
    }
    if on(buttons::STRAFE_RIGHT) {
        strafe.x += 1.0;
    }
    if on(buttons::STRAFE_UP) {
        strafe.y += 1.0;
    }
    if on(buttons::STRAFE_DOWN) {
        strafe.y -= 1.0;
    }
    let mut rotation = 0.0;
    if on(buttons::ROTATE_LEFT) {
        rotation -= 1.0;
    }
    if on(buttons::ROTATE_RIGHT) {
        rotation += 1.0;
    }
    let brake = if on(buttons::BRAKE) { 1.0 } else { 0.0 };
    (strafe, rotation, brake)
}

/// Кнопка пилота нажата или отпущена (`HandleShuttleInput`).
pub fn handle_shuttle_input(world: &mut World, uid: Entity, button: u8, down: bool) {
    let Some(mut pilot) = world.get_mut::<Pilot>(uid) else {
        return;
    };
    if pilot.console.is_none() {
        return;
    }
    if down {
        pilot.held_buttons |= button;
    } else {
        pilot.held_buttons &= !button;
    }
}

/// Сесть за консоль (`AddPilot`).
pub fn add_pilot(world: &mut World, console: Entity, entity: Entity) {
    let Some(zoom) = world
        .get::<ShuttleConsole>(console)
        .filter(|c| !c.subscribed_pilots.contains(&entity))
        .map(|c| c.zoom)
    else {
        return;
    };
    let Some(alert) = world.get::<Pilot>(entity).map(|p| p.piloting_alert.clone()) else {
        return;
    };
    crate::content_eye::set_zoom(world, entity, zoom, true);
    if let Some(mut c) = world.get_mut::<ShuttleConsole>(console) {
        c.subscribed_pilots.push(entity);
    }
    crate::alerts::show_alert(world, entity, &alert, None);
    let position = world.coordinates(entity);
    if let Some(mut pilot) = world.get_mut::<Pilot>(entity) {
        pilot.console = Some(console);
        pilot.position = position;
    }
    crate::action_blocker::update_can_move(world, entity);
}

/// Встать из-за консоли (`RemovePilot`).
pub fn remove_pilot(world: &mut World, uid: Entity) {
    remove_pilot_inner(world, uid, true);
}

/// `remove_comp` — убрать и компонент пилота (не убирается, когда он сам уходит).
fn remove_pilot_inner(world: &mut World, uid: Entity, remove_comp: bool) {
    let Some(pilot) = world.get::<Pilot>(uid).cloned() else {
        return;
    };
    let Some(console) = pilot
        .console
        .filter(|c| world.get::<ShuttleConsole>(*c).is_some())
    else {
        return;
    };
    if let Some(mut p) = world.get_mut::<Pilot>(uid) {
        p.console = None;
        p.position = None;
    }
    crate::content_eye::set_zoom(world, uid, Vec2::ONE, false);
    let removed = world
        .get_mut::<ShuttleConsole>(console)
        .is_some_and(|mut c| {
            let before = c.subscribed_pilots.len();
            c.subscribed_pilots.retain(|p| *p != uid);
            c.subscribed_pilots.len() != before
        });
    if !removed {
        return;
    }
    crate::alerts::clear_alert(world, uid, &pilot.piloting_alert);
    let text = loc(world, "shuttle-pilot-end", &[]);
    world.popup_entity_for(&text, uid, uid, PopupType::Small);
    if remove_comp && world.get::<Pilot>(uid).is_some() {
        world.entity_mut(uid).remove::<Pilot>();
        crate::action_blocker::update_can_move(world, uid);
    }
}

/// Убрать всех пилотов консоли (`ClearPilots`).
pub fn clear_pilots(world: &mut World, console: Entity) {
    let pilots = world
        .get::<ShuttleConsole>(console)
        .map(|c| c.subscribed_pilots.clone())
        .unwrap_or_default();
    for pilot in pilots {
        remove_pilot(world, pilot);
    }
}

/// Попробовать сесть (`TryPilot`).
pub fn try_pilot(world: &mut World, user: Entity, console: Entity) -> bool {
    if !world.has_tag(user, CAN_PILOT_TAG)
        || world.get::<ShuttleConsole>(console).is_none()
        || !crate::power::is_powered(world, console)
        || !world
            .get::<Transform>(console)
            .is_some_and(Transform::anchored)
        || !world.can_interact(user, Some(console))
    {
        return false;
    }
    if world.get::<Pilot>(user).is_none() {
        world.entity_mut(user).insert(Pilot::default());
    }
    let current = world.get::<Pilot>(user).and_then(|p| p.console);
    if let Some(current) = current {
        remove_pilot(world, user);
        if current == console {
            return false;
        }
        world.entity_mut(user).insert(Pilot::default());
    }
    add_pilot(world, console, user);
    true
}

/// Состояние навигации консоли или радара (`GetNavState`).
pub fn nav_state(world: &World, console: Entity) -> NavUiState {
    let radar = world.get::<RadarConsole>(console).copied();
    NavUiState {
        max_range: radar.map_or(DEFAULT_MAX_RANGE, |r| r.max_range),
        rotate_with_entity: radar.is_none_or(|r| !r.follow_entity),
        console: world.get::<NetEntity>(console).copied(),
    }
}

/// Окно консоли шаттла (`ShuttleBoundUserInterfaceState`): навигация и карта.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ShuttleConsoleUiState {
    pub nav: NavUiState,
    pub map: super::console_ftl::MapUiState,
    pub dock: super::console_dock::DockingUiState,
}

/// Обновить окно консоли (`UpdateState`): данные — консоли, за которую она работает
/// (`ConsoleShuttleEvent`); вне грида — нулевая дальность и карта без прыжка.
pub fn update_state(world: &mut World, console: Entity) {
    let entity = super::drone::get_drone_console(world, console);
    let grid = entity.and_then(|entity| world.get::<Transform>(entity).and_then(Transform::grid));
    let dock = super::console_dock::get_dock_state(world);
    let state = match (grid, entity) {
        (Some(grid), Some(entity)) => ShuttleConsoleUiState {
            nav: nav_state(world, entity),
            map: super::console_ftl::get_map_state(world, grid),
            dock,
        },
        _ => ShuttleConsoleUiState {
            dock,
            ..ShuttleConsoleUiState::default()
        },
    };
    world.set_ui_state(console, SHUTTLE_CONSOLE_UI_KEY, &state);
}

/// Обновить окно радара (`RadarConsoleSystem.UpdateState`).
fn update_radar_state(world: &mut World, radar: Entity) {
    let state = nav_state(world, radar);
    world.set_ui_state(radar, RADAR_CONSOLE_UI_KEY, &state);
}

/// Встают те, кто не может дотянуться до консоли (`Update`).
pub fn update(world: &mut World) {
    let mut pilots: Vec<(Entity, Entity)> = world
        .query::<(Entity, &Pilot)>()
        .iter(world)
        .filter_map(|(e, p)| p.console.map(|c| (e, c)))
        .collect();
    pilots.sort();
    for (pilot, console) in pilots {
        if !world.can_interact(pilot, Some(console)) {
            remove_pilot(world, pilot);
        }
    }
}

pub(super) fn register(world: &mut World) {
    world.register_data_component::<ShuttleConsole>();
    world.register_data_component::<RadarConsole>();
    world.register_data_component::<Pilot>();
    world.register_net_serde::<Pilot>();
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<ShuttleConsole, ComponentShutdown>(|world, console, _| {
        clear_pilots(world, console);
    });
    world.subscribe::<ShuttleConsole, PowerChanged>(|world, console, _| {
        update_state(world, console);
    });
    world.subscribe::<ShuttleConsole, AnchorStateChanged>(|world, console, _| {
        update_state(world, console);
    });
    world.subscribe::<ShuttleConsole, AfterActivatableUiOpen>(|world, console, event| {
        try_pilot(world, event.user, console);
        update_state(world, console);
    });
    world.subscribe::<ShuttleConsole, BoundUiClosed>(|world, _, event| {
        if event.key == SHUTTLE_CONSOLE_UI_KEY {
            remove_pilot(world, event.actor);
        }
    });
    world.subscribe::<RadarConsole, MapInit>(|world, radar, _| update_radar_state(world, radar));
    world.subscribe::<Pilot, ComponentShutdown>(|world, uid, _| {
        remove_pilot_inner(world, uid, false);
    });
    world.subscribe::<Pilot, AlertClicked>(|world, uid, event| {
        if event.event != STOP_PILOTING_EVENT {
            return;
        }
        if world.get::<Pilot>(uid).is_some_and(|p| p.console.is_some()) {
            remove_pilot(world, uid);
        }
        event.handled = true;
    });
    world.subscribe::<Pilot, UpdateCanMove>(|world, uid, event| {
        if world.get::<Pilot>(uid).is_some_and(|p| p.console.is_some()) {
            event.cancelled = true;
        }
    });
    for (function, button) in SHUTTLE_FUNCTIONS {
        world.bind_input(function, move |world, args| {
            let Some(player) = args.player else {
                return false;
            };
            handle_shuttle_input(world, player, button, args.state == BoundKeyState::Down);
            false
        });
    }
}
