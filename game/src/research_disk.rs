//! Диски исследований. Диск очков: щелчок по серверу исследований добавляет очки (диск
//! «всё изучить» — сумму цен всех технологий), диск исчезает. Диск технологии: при появлении
//! выбирает уровень (по весам `TechDiskTierWeights`, если не задан) и случайный рецепт из
//! технологий этого уровня (и дисциплины, если задана); имя дополняется названием рецепта,
//! вид — цвет дисциплины и метки уровня; щелчок по серверу открывает рецепт в его базе;
//! осмотр показывает уровень, дисциплину и рецепт; цена — по уровню. Консоль дисков печатает
//! диск технологии за очки сервера (1000) через секунду. Образец — `ResearchDiskSystem`,
//! `ResearchDiskComponent`, `TechnologyDiskSystem`, `TechnologyDiskComponent`,
//! `DiskConsoleSystem`, `DiskConsoleComponent`, `DiskConsolePrintingComponent`,
//! `SharedDiskConsole` SS14 @ 2f4a2aad.
//!
//! Как в SS14: диск технологии кладёт рецепт в базу сервера, даже если машины его не
//! используют, и открывает его без технологии. Отличие: рецепт выбирается из множества,
//! упорядоченного по названию (в SS14 — из множества без порядка).

use std::collections::{BTreeMap, BTreeSet};

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{
    EventWorldExt, GameTime, GameWorldExt, LifecycleWorldExt, MapInit, RegistryWorldExt, Update,
};
use astrocore_loc::LocArg;
use astrocore_map::{SpawnWorldExt, TransformWorldExt};
use astrocore_net::AppearanceWorldExt;
use astrocore_ui::{BoundUiMessage, UiWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::activatable_ui::BeforeActivatableUiOpen;
use crate::examine::{Examined, loc};
use crate::interaction::AfterInteract;
use crate::name_modifier::RefreshNameModifiers;
use crate::popups::{PopupType, PopupWorldExt};
use crate::pricing::PriceCalculation;
use crate::research::{
    ResearchRegistrationChanged, ResearchServer, ResearchServerPointsChanged, TechnologyDatabase,
    add_lathe_recipe, client_server, modify_server_points, research_prototypes,
    research_prototypes_of,
};

/// Ключ окна консоли дисков (`DiskConsoleUiKey.Key`).
pub const DISK_CONSOLE_UI_KEY: &str = "enum.DiskConsoleUiKey.Key";
/// Вид диска: уровень (`TechDiskVisuals.Tier`).
pub const TIER_VISUALS: &str = "enum.TechDiskVisuals.Tier";
/// Вид диска: дисциплина (`TechDiskVisuals.Discipline`).
pub const DISCIPLINE_VISUALS: &str = "enum.TechDiskVisuals.Discipline";

fn thousand() -> i32 {
    1000
}
fn tier_weights() -> String {
    "TechDiskTierWeights".into()
}
fn disk_prices() -> BTreeMap<i32, i32> {
    BTreeMap::from([(1, 50), (2, 135), (3, 1000)])
}
fn disk_prototype() -> String {
    "TechnologyDisk".into()
}
fn one_second() -> f64 {
    1.0
}
fn print_sound() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Machines/printer.ogg")
}

/// Диск очков (`ResearchDiskComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResearchDisk {
    #[serde(default = "thousand")]
    pub points: i32,
    #[serde(default)]
    pub unlock_all_tech: bool,
}

/// Диск технологии (`TechnologyDiskComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TechnologyDisk {
    #[serde(default)]
    pub discipline: Option<String>,
    #[serde(default)]
    pub tier: Option<i32>,
    #[serde(default)]
    pub recipes: Option<Vec<String>>,
    #[serde(default = "tier_weights")]
    pub tier_weight_prototype: String,
    #[serde(default = "disk_prices")]
    pub disk_price_per_tier: BTreeMap<i32, i32>,
}

/// Консоль печати дисков (`DiskConsoleComponent`). Время — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskConsole {
    #[serde(default = "thousand")]
    pub price_per_disk: i32,
    #[serde(default = "disk_prototype")]
    pub disk_prototype: String,
    #[serde(
        default = "one_second",
        deserialize_with = "crate::signal_timer::seconds"
    )]
    pub print_duration: f64,
    #[serde(default = "print_sound")]
    pub print_sound: SoundSpecifier,
}

/// Идёт печать диска (`DiskConsolePrintingComponent`). Секунды.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct DiskConsolePrinting {
    pub finish_time: f64,
}

/// Состояние окна консоли дисков (`DiskConsoleBoundUserInterfaceState`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskConsoleState {
    pub can_print: bool,
    pub point_cost: i32,
    pub server_points: i32,
}

/// Напечатать диск (`DiskConsolePrintDiskMessage`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DiskConsolePrintDisk;

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

// Диск очков.

fn on_research_disk_interact(world: &mut World, disk: Entity, event: &mut AfterInteract) {
    if !event.can_reach {
        return;
    }
    let Some(target) = event
        .target
        .filter(|t| world.get::<ResearchServer>(*t).is_some())
    else {
        return;
    };
    let Some(points) = world.get::<ResearchDisk>(disk).map(|d| d.points) else {
        return;
    };
    modify_server_points(world, target, points);
    let text = loc(
        world,
        "research-disk-inserted",
        &[("points", LocArg::from(points))],
    );
    world.popup_entity_for(&text, target, event.user, PopupType::Small);
    world.queue_delete(disk);
    event.handled = true;
}

// Диск технологии.

/// Выбрать уровень и рецепт (`TryPickAndSetRecipe`).
fn try_pick_and_set_recipe(world: &mut World, disk: Entity) {
    let Some(component) = world.get::<TechnologyDisk>(disk).cloned() else {
        return;
    };
    if component.recipes.is_some() {
        return;
    }
    let tier = match component.tier {
        Some(tier) => tier,
        None => {
            let weights =
                crate::salvage_magnet::weighted_random(world, &component.tier_weight_prototype);
            let values: Vec<f32> = weights.iter().map(|(_, w)| *w).collect();
            let Some(tier) = crate::random::random(world)
                .pick_weighted(&values)
                .and_then(|i| weights[i].0.parse().ok())
            else {
                return;
            };
            if let Some(mut c) = world.get_mut::<TechnologyDisk>(disk) {
                c.tier = Some(tier);
            }
            tier
        }
    };
    // Все рецепты технологий этого уровня (и дисциплины).
    let mut bundles: BTreeSet<(String, String)> = BTreeSet::new();
    for tech in &research_prototypes(world).technologies {
        if tech.tier != tier
            || component
                .discipline
                .as_ref()
                .is_some_and(|d| *d != tech.discipline)
        {
            continue;
        }
        for recipe in &tech.recipe_unlocks {
            bundles.insert((recipe.clone(), tech.discipline.clone()));
        }
    }
    if bundles.is_empty() {
        eprintln!("диск технологии: для уровня {tier} нет подходящих рецептов");
        return;
    }
    let bundles: Vec<(String, String)> = bundles.into_iter().collect();
    let index = crate::random::random(world).range(0, bundles.len() as i32) as usize;
    let (recipe, discipline) = bundles[index].clone();
    if let Some(mut c) = world.get_mut::<TechnologyDisk>(disk) {
        c.discipline = Some(discipline);
        c.recipes = Some(vec![recipe]);
    }
    crate::name_modifier::refresh_name_modifiers(world, disk);
}

/// Вид диска (`TrySetVisuals`).
fn try_set_visuals(world: &mut World, disk: Entity) {
    let Some(component) = world.get::<TechnologyDisk>(disk).cloned() else {
        return;
    };
    if let Some(tier) = component.tier {
        world.set_appearance(disk, TIER_VISUALS, tier);
    }
    if let Some(discipline) = component
        .discipline
        .filter(|d| research_prototypes(world).disciplines.contains_key(d))
    {
        world.set_appearance(disk, DISCIPLINE_VISUALS, discipline);
    }
}

fn on_technology_disk_interact(world: &mut World, disk: Entity, event: &mut AfterInteract) {
    if event.handled || !event.can_reach {
        return;
    }
    let Some(target) = event.target else {
        return;
    };
    if world.get::<ResearchServer>(target).is_none()
        || world.get::<TechnologyDatabase>(target).is_none()
    {
        return;
    }
    let recipes = world
        .get::<TechnologyDisk>(disk)
        .and_then(|d| d.recipes.clone())
        .unwrap_or_default();
    for recipe in recipes {
        add_lathe_recipe(world, target, &recipe);
    }
    let text = loc(world, "tech-disk-inserted", &[]);
    world.popup_entity_for(&text, target, event.user, PopupType::Small);
    world.queue_delete(disk);
    event.handled = true;
}

/// Осмотр диска технологии (`OnExamine`).
pub fn technology_disk_examine(world: &World, disk: &TechnologyDisk) -> Vec<String> {
    let protos = research_prototypes_of(world);
    let mut lines = Vec::new();
    match (
        disk.tier,
        disk.discipline
            .as_ref()
            .and_then(|d| protos.disciplines.get(d)),
    ) {
        (Some(tier), Some(discipline)) => lines.push(loc(
            world,
            "tech-disk-examine-desc",
            &[
                ("tier", LocArg::from(tier)),
                ("branch", LocArg::from(loc(world, &discipline.name, &[]))),
            ],
        )),
        _ => lines.push(loc(world, "tech-disk-examine-desc-unknown", &[])),
    }
    let mut message = loc(world, "tech-disk-examine-none", &[]);
    if let Some(recipes) = disk.recipes.as_ref().filter(|r| !r.is_empty()) {
        let all = crate::lathe::lathe_recipes_of(world);
        let name = all.recipes.get(&recipes[0]).map_or_else(
            || recipes[0].clone(),
            |r| crate::lathe::recipe_name(world, r),
        );
        message = loc(
            world,
            "tech-disk-examine",
            &[("result", LocArg::from(name))],
        );
        if recipes.len() > 1 {
            message += " ";
            message += &loc(world, "tech-disk-examine-more", &[]);
        }
    }
    lines.push(message);
    lines
}

// Консоль дисков.

/// Обновить окно консоли дисков (`UpdateUserInterface`).
pub fn update_disk_console_interface(world: &mut World, console: Entity) {
    let Some(component) = world.get::<DiskConsole>(console).cloned() else {
        return;
    };
    let total = client_server(world, console)
        .and_then(|s| world.get::<ResearchServer>(s))
        .map_or(0, |s| s.points);
    let current = now(world);
    let printing = world
        .get::<DiskConsolePrinting>(console)
        .is_some_and(|p| p.finish_time >= current);
    let state = DiskConsoleState {
        can_print: !printing && total >= component.price_per_disk,
        point_cost: component.price_per_disk,
        server_points: total,
    };
    world.set_ui_state(console, DISK_CONSOLE_UI_KEY, &state);
}

/// Напечатать диск за очки (`OnPrintDisk`).
pub fn print_disk(world: &mut World, console: Entity) {
    let Some(component) = world.get::<DiskConsole>(console).cloned() else {
        return;
    };
    if world.get::<DiskConsolePrinting>(console).is_some() {
        return;
    }
    let Some(server) = client_server(world, console) else {
        return;
    };
    if world
        .get::<ResearchServer>(server)
        .is_none_or(|s| s.points < component.price_per_disk)
    {
        return;
    }
    modify_server_points(world, server, -component.price_per_disk);
    world.play_entity(&component.print_sound, console, None);
    let finish_time = now(world) + component.print_duration;
    world
        .entity_mut(console)
        .insert(DiskConsolePrinting { finish_time });
    update_disk_console_interface(world, console);
}

fn update(world: &mut World) {
    let current = now(world);
    let done: Vec<(Entity, String)> = world
        .query::<(Entity, &DiskConsolePrinting, &DiskConsole)>()
        .iter(world)
        .filter(|(_, p, _)| p.finish_time <= current)
        .map(|(e, _, c)| (e, c.disk_prototype.clone()))
        .collect();
    for (console, prototype) in done {
        world.entity_mut(console).remove::<DiskConsolePrinting>();
        // Окно — как при снятии компонента печати (`OnShutdown`).
        update_disk_console_interface(world, console);
        if let Some(at) = world.coordinates(console) {
            let _ = world.spawn_attached(&prototype, at);
        }
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<ResearchDisk>();
    world.register_data_component::<TechnologyDisk>();
    world.register_data_component::<DiskConsole>();
    world.register_ui_message::<DiskConsolePrintDisk>();
    world.subscribe::<TechnologyDisk, Examined>(|world, disk, event| {
        let Some(component) = world.get::<TechnologyDisk>(disk).cloned() else {
            return;
        };
        for line in technology_disk_examine(world, &component) {
            event.push_markup(line, 0);
        }
    });
    if !side.is_server() {
        return;
    }
    world.subscribe::<ResearchDisk, AfterInteract>(on_research_disk_interact);
    world.subscribe::<ResearchDisk, MapInit>(|world, disk, _| {
        if !world
            .get::<ResearchDisk>(disk)
            .is_some_and(|d| d.unlock_all_tech)
        {
            return;
        }
        let total = research_prototypes(world)
            .technologies
            .iter()
            .map(|t| t.cost)
            .sum();
        if let Some(mut component) = world.get_mut::<ResearchDisk>(disk) {
            component.points = total;
        }
    });
    world.subscribe::<TechnologyDisk, MapInit>(|world, disk, _| {
        try_pick_and_set_recipe(world, disk);
        try_set_visuals(world, disk);
    });
    world.subscribe::<TechnologyDisk, AfterInteract>(on_technology_disk_interact);
    world.subscribe::<TechnologyDisk, PriceCalculation>(|world, disk, event| {
        let Some(component) = world.get::<TechnologyDisk>(disk) else {
            return;
        };
        let Some(price) = component
            .tier
            .and_then(|t| component.disk_price_per_tier.get(&t))
        else {
            return;
        };
        event.price = f64::from(*price);
        event.handled = true;
    });
    world.subscribe::<TechnologyDisk, RefreshNameModifiers>(|world, disk, event| {
        let recipes = world
            .get::<TechnologyDisk>(disk)
            .and_then(|d| d.recipes.clone())
            .unwrap_or_default();
        for id in recipes {
            let name = crate::lathe::recipe(world, &id)
                .map_or_else(|| id.clone(), |r| crate::lathe::recipe_name(world, &r));
            event.add_modifier(
                "tech-disk-name-format",
                0,
                vec![("technology".into(), LocArg::from(name))],
            );
        }
    });
    world.subscribe::<DiskConsole, BoundUiMessage<DiskConsolePrintDisk>>(|world, console, _| {
        print_disk(world, console)
    });
    world.subscribe::<DiskConsole, ResearchServerPointsChanged>(|world, console, _| {
        update_disk_console_interface(world, console)
    });
    world.subscribe::<DiskConsole, ResearchRegistrationChanged>(|world, console, _| {
        update_disk_console_interface(world, console)
    });
    world.subscribe::<DiskConsole, BeforeActivatableUiOpen>(|world, console, _| {
        update_disk_console_interface(world, console)
    });
    world.add_game_systems(Update, update);
}

#[cfg(test)]
mod tests;
