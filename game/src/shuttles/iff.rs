//! Опознавание гридов на радаре (IFF): у грида — флаги «скрыть метку» и «скрыть совсем» и
//! цвет; свой грид рисуется своим цветом и всегда с именем, чужой — цветом IFF, без метки
//! при «скрыть метку» или «скрыть совсем», лёгкий незакреплённый грид (меньше 20 тайлов
//! массы) не рисуется. Консоль IFF скрывает или показывает свой грид в пределах
//! разрешённых флагов, при появлении может сразу скрыть; окно получает разрешённые и
//! нынешние флаги. Образец — `SharedShuttleSystem.IFF` (`GetIFFColor`, `GetIFFLabel`,
//! `HasIFFFlag`, `SetIFFColor`, `AddIFFFlag`, `RemoveIFFFlag`), `CanDraw`,
//! `ShuttleSystem.IFF` (`OnIFFShow`, `OnInitIFFConsole`, `OnIFFConsoleAnchor`,
//! `UpdateIFFInterfaces`, `AddAllSupportedIFFFlags`), `IFFComponent`, `IFFFlags`,
//! `IFFConsoleComponent`, `IFFConsoleBoundUserInterfaceState`, `IFFShowIFFMessage`
//! SS14 @ 2f4a2aad.
//!
//! Как в SS14: `HasIFFFlag` сравнивает флаги целиком, а не проверяет бит; у негрида
//! «есть» только пустой флаг.
//! Отколовшийся грид массой не больше `shuttle.hide_split_grids_under` прячет метку
//! (`OnGridSplit`); при отрицательном пороге — нет.
//! Как в SS14: порог сравнивается с массой (тайл весит 800), так что метку прячет только
//! грид без тайлов.

use astrocore_console::{CVarDef, CVarFlags, ConfigWorldExt};
use astrocore_ecs::{EventWorldExt, MapInit, RegistryWorldExt};
use astrocore_loc::EntityNameWorldExt;
use astrocore_map::{AnchorStateChanged, MapGrid, Transform};
use astrocore_net::NetRegistryWorldExt;
use astrocore_physics::{BodyType, Physics};
use astrocore_ui::{BoundUiMessage, UiWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use super::shuttle::TILE_DENSITY_MULTIPLIER;
use crate::examine::loc;

/// Флаги IFF (`IFFFlags`).
pub mod flags {
    pub const NONE: u8 = 0;
    pub const HIDE_LABEL: u8 = 1;
    pub const HIDE: u8 = 2;
}

/// Цвет своего грида (`SelfColor`, `MediumSpringGreen`).
pub const SELF_COLOR: &str = "#00fa9a";
/// Цвет чужого грида по умолчанию (`IFFColor`, `Gold`).
pub const IFF_COLOR: &str = "#ffd700";

/// Окно консоли IFF.
pub const IFF_CONSOLE_UI_KEY: &str = "enum.IFFConsoleUiKey.Key";
pub const IFF_CONSOLE_UI_KIND: &str = "IFFConsoleBoundUserInterface";

/// Наибольшая масса отколовшегося грида, метка которого прячется (`HideSplitGridsUnder`).
pub const HIDE_SPLIT_GRIDS_UNDER: CVarDef<i32> = CVarDef::new(
    "shuttle.hide_split_grids_under",
    30,
    CVarFlags::SERVERONLY,
    "Отколовшиеся гриды не тяжелее этого прячут метку на радаре; меньше нуля — не прячут.",
);

/// Флаги из данных: список имён (`HideLabel`, `Hide`).
pub fn flags_from_names(names: &[String]) -> u8 {
    names.iter().fold(flags::NONE, |bits, name| {
        bits | match name.as_str() {
            "HideLabel" => flags::HIDE_LABEL,
            "Hide" => flags::HIDE,
            _ => flags::NONE,
        }
    })
}

fn iff_color() -> String {
    IFF_COLOR.into()
}

/// Опознавание грида (`IFFComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Iff {
    #[serde(rename = "flags", with = "flag_names")]
    pub flags: u8,
    #[serde(default = "iff_color")]
    pub color: String,
}

impl Default for Iff {
    fn default() -> Self {
        Self {
            flags: flags::NONE,
            color: iff_color(),
        }
    }
}

/// Флаги в данных — списком имён.
mod flag_names {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bits: &u8, serializer: S) -> Result<S::Ok, S::Error> {
        let mut names = Vec::new();
        if bits & super::flags::HIDE_LABEL != 0 {
            names.push("HideLabel");
        }
        if bits & super::flags::HIDE != 0 {
            names.push("Hide");
        }
        serializer.collect_seq(names)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u8, D::Error> {
        let names = Vec::<String>::deserialize(deserializer)?;
        Ok(super::flags_from_names(&names))
    }
}

fn hide_label() -> Vec<String> {
    vec!["HideLabel".into()]
}

/// Консоль IFF (`IFFConsoleComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct IffConsole {
    #[serde(default = "hide_label")]
    pub allowed_flags: Vec<String>,
    pub hide_on_init: bool,
}

impl Default for IffConsole {
    fn default() -> Self {
        Self {
            allowed_flags: hide_label(),
            hide_on_init: false,
        }
    }
}

impl IffConsole {
    pub fn allowed(&self) -> u8 {
        flags_from_names(&self.allowed_flags)
    }
}

/// Окно консоли IFF (`IFFConsoleBoundUserInterfaceState`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct IffConsoleUiState {
    pub allowed_flags: u8,
    pub flags: u8,
}

/// Показать или скрыть свой грид (`IFFShowIFFMessage`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct IffShowIff {
    pub show: bool,
}

/// Цвет грида на радаре (`GetIFFColor`).
pub fn get_iff_color(world: &World, grid: Entity, own: bool) -> String {
    if own {
        return SELF_COLOR.into();
    }
    world
        .get::<Iff>(grid)
        .map_or_else(iff_color, |iff| iff.color.clone())
}

/// Метка грида на радаре (`GetIFFLabel`): `None` — скрыта.
pub fn get_iff_label(world: &World, grid: Entity, own: bool) -> Option<String> {
    let name = world.entity_name(grid);
    if own {
        return Some(name);
    }
    if world
        .get::<Iff>(grid)
        .is_some_and(|iff| iff.flags & (flags::HIDE_LABEL | flags::HIDE) != 0)
    {
        return None;
    }
    Some(if name.is_empty() {
        loc(world, "shuttle-console-unknown", &[])
    } else {
        name
    })
}

/// Рисовать ли грид на радаре (`CanDraw`): не лёгкий незакреплённый и не скрытый совсем.
pub fn can_draw(world: &World, grid: Entity) -> bool {
    if let Some(body) = world.get::<Physics>(grid)
        && body.body_type != BodyType::Static
        && body.mass < 20.0 * TILE_DENSITY_MULTIPLIER
    {
        return false;
    }
    world
        .get::<Iff>(grid)
        .is_none_or(|iff| iff.flags & flags::HIDE == 0)
}

/// Есть ли у грида ровно эти флаги (`HasIFFFlag`).
pub fn has_iff_flag(world: &mut World, grid: Entity, required: u8) -> bool {
    if world.get::<MapGrid>(grid).is_none() {
        return required == flags::NONE;
    }
    ensure_iff(world, grid).flags == required
}

fn ensure_iff(world: &mut World, grid: Entity) -> Iff {
    if let Some(iff) = world.get::<Iff>(grid) {
        return iff.clone();
    }
    world.entity_mut(grid).insert(Iff::default());
    Iff::default()
}

/// Цвет грида (`SetIFFColor`).
pub fn set_iff_color(world: &mut World, grid: Entity, color: &str) {
    if ensure_iff(world, grid).color == color {
        return;
    }
    if let Some(mut iff) = world.get_mut::<Iff>(grid) {
        iff.color = color.to_owned();
    }
    update_iff_interfaces(world, grid);
}

/// Добавить флаги (`AddIFFFlag`).
pub fn add_iff_flag(world: &mut World, grid: Entity, bits: u8) {
    if ensure_iff(world, grid).flags & bits == bits {
        return;
    }
    if let Some(mut iff) = world.get_mut::<Iff>(grid) {
        iff.flags |= bits;
    }
    update_iff_interfaces(world, grid);
}

/// Снять флаги (`RemoveIFFFlag`).
pub fn remove_iff_flag(world: &mut World, grid: Entity, bits: u8) {
    let Some(mut iff) = world.get_mut::<Iff>(grid) else {
        return;
    };
    if iff.flags & bits == 0 {
        return;
    }
    iff.flags &= !bits;
    update_iff_interfaces(world, grid);
}

fn grid_of(world: &World, entity: Entity) -> Option<Entity> {
    world.get::<Transform>(entity).and_then(Transform::grid)
}

/// Окна консолей IFF на гриде (`UpdateIFFInterfaces`).
fn update_iff_interfaces(world: &mut World, grid: Entity) {
    let flags = world.get::<Iff>(grid).map_or(flags::NONE, |iff| iff.flags);
    let mut consoles: Vec<(Entity, u8)> = world
        .query::<(Entity, &IffConsole, &Transform)>()
        .iter(world)
        .filter(|(_, _, transform)| transform.grid() == Some(grid))
        .map(|(entity, console, _)| (entity, console.allowed()))
        .collect();
    consoles.sort_by_key(|(entity, _)| *entity);
    for (console, allowed_flags) in consoles {
        let state = IffConsoleUiState {
            allowed_flags,
            flags,
        };
        world.set_ui_state(console, IFF_CONSOLE_UI_KEY, &state);
    }
}

/// Скрыть свой грид всеми разрешёнными флагами (`AddAllSupportedIFFFlags`).
fn add_all_supported_flags(world: &mut World, console: Entity) {
    let Some(grid) = grid_of(world, console) else {
        return;
    };
    let allowed = world
        .get::<IffConsole>(console)
        .map_or(0, IffConsole::allowed);
    if allowed & flags::HIDE_LABEL != 0 {
        add_iff_flag(world, grid, flags::HIDE_LABEL);
    }
    if allowed & flags::HIDE != 0 {
        add_iff_flag(world, grid, flags::HIDE);
    }
}

/// Показать или скрыть (`OnIFFShow`).
fn on_show(world: &mut World, console: Entity, show: bool) {
    let Some(grid) = grid_of(world, console) else {
        return;
    };
    if show {
        remove_iff_flag(world, grid, flags::HIDE_LABEL);
        remove_iff_flag(world, grid, flags::HIDE);
    } else {
        add_all_supported_flags(world, console);
    }
}

/// Закрепили — окно с нынешними флагами (`OnIFFConsoleAnchor`).
fn on_anchor(world: &mut World, console: Entity, anchored: bool) {
    let allowed_flags = world
        .get::<IffConsole>(console)
        .map_or(0, IffConsole::allowed);
    let flags = grid_of(world, console)
        .and_then(|grid| world.get::<Iff>(grid))
        .filter(|_| anchored)
        .map_or(flags::NONE, |iff| iff.flags);
    let state = IffConsoleUiState {
        allowed_flags,
        flags,
    };
    world.set_ui_state(console, IFF_CONSOLE_UI_KEY, &state);
}

/// Лёгкие отколовшиеся гриды прячут метку (`OnGridSplit`).
fn on_grid_split(world: &mut World, event: &astrocore_physics::GridSplit) {
    let split_mass = world.cvar(&HIDE_SPLIT_GRIDS_UNDER);
    if split_mass < 0 {
        return;
    }
    for grid in event.new_grids.clone() {
        if world
            .get::<Physics>(grid)
            .is_none_or(|body| body.mass > split_mass as f32)
        {
            continue;
        }
        add_iff_flag(world, grid, flags::HIDE_LABEL);
    }
}

pub(super) fn register(world: &mut World) {
    world.register_cvar(&HIDE_SPLIT_GRIDS_UNDER);
    world.register_data_component_as::<Iff>("IFF");
    world.register_net_serde::<Iff>();
    world.register_data_component_as::<IffConsole>("IFFConsole");
    world.register_ui_message::<IffShowIff>();
}

pub(super) fn install(world: &mut World) {
    world.subscribe_broadcast::<astrocore_physics::GridSplit>(|world, event| {
        let event = event.clone();
        on_grid_split(world, &event);
    });
    world.subscribe::<IffConsole, BoundUiMessage<IffShowIff>>(|world, console, event| {
        on_show(world, console, event.message.show);
    });
    world.subscribe::<IffConsole, MapInit>(|world, console, _| {
        if grid_of(world, console).is_none() {
            return;
        }
        if world
            .get::<IffConsole>(console)
            .is_some_and(|c| c.hide_on_init)
        {
            add_all_supported_flags(world, console);
        }
    });
    world.subscribe::<IffConsole, AnchorStateChanged>(|world, console, event| {
        on_anchor(world, console, event.anchored);
    });
}
