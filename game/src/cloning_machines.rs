//! Машины клонирования. Сканер тел — кабина для тела (вид по состоянию лежащего). Консоль
//! клонирования связана портами со сканером и капсулой (не дальше 4 м) и клонирует мёртвое
//! тело из сканера, чей игрок в сети. Капсула тратит биомассу по массе тела (70 % в лёгком
//! режиме), при клеточном уроне может не получиться (кровь, аммиак и часть биомассы обратно),
//! иначе создаёт клон, ждёт разум и через 30 с выпускает тело. Игроку приходит окно
//! «Вас клонируют — вселиться?»; согласие переносит разум в клон. Образец —
//! `CloningPodSystem`, `CloningConsoleSystem`, `MedicalScannerSystem`, `AcceptCloningEui`,
//! `CloningPodComponent`, `CloningConsoleComponent`, `MedicalScannerComponent`,
//! `BeingClonedComponent`, `ActiveCloningPodComponent`, `CloningConsoleBoundUserInterfaceState`,
//! `ClonerStatus`, `CloningPodStatus`, `MedicalScannerStatus` SS14 @ 2f4a2aad.
//!
//! Как в SS14: у разума один ждущий клон — пока он жив и не занят, второго не сделать;
//! капсула работает только под питанием; неудача тратит биомассу и выдаёт назад случайную
//! долю (от 1 до массы / 2,5); глагол «вставить» сканера пытается вставить сам сканер
//! (`args.Target`) и ничего не делает; консоль без питания закрывает окна; из-за раннего
//! выхода при далёком сканере консоль не обновляет сведения о капсуле. Взломать
//! электромагнитом можно только запитанную капсулу; неудачное клонирование во взломанной
//! (любым видом) капсуле выпускает мерзость (`MobAbomination`) с криком и не возвращает
//! биомассу. Нет пока: залезания на сканер при выходе (`ForciblySetClimbing`).

use std::collections::HashMap;

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_console::{CVarDef, CVarFlags, ConfigWorldExt};
use astrocore_ecs::{
    ComponentStartup, EventWorldExt, GameTime, GameWorldExt, LifecycleWorldExt, MapInit,
    RegistryWorldExt, Update,
};
use astrocore_loc::EntityNameWorldExt;
use astrocore_map::{
    AnchorStateChanged, ContainerKind, ContainerWorldExt, SpawnWorldExt, Transform,
    TransformWorldExt,
};
use astrocore_net::{AppearanceWorldExt, NetEventWorldExt, NetTarget, PlayerDisconnected};
use astrocore_physics::Fixtures;
use astrocore_ui::{BoundUiMessage, BoundUiOpened, UiWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::chat::{ChatTransmitRange, InGameIcChatType, try_send_in_game_ic_message};
use crate::device_linking::{
    DeviceLinkSource, NewLink, SinkPortDisconnected, SourcePortDisconnected, ensure_sink_ports,
    ensure_source_ports,
};
use crate::drag_drop::{CanDropTarget, DragDropTarget};
use crate::emag::{Emagged, GotEmagged, interaction_applies};
use crate::examine::{Examined, loc};
use crate::mind::{Mind, MindAdded};
use crate::mobs::{MobState, MobStateComponent, MobStateWorldExt};
use crate::popups::{PopupType, PopupWorldExt};
use crate::power::PowerChanged;
use crate::solution::{ReagentId, Solution};
use crate::verbs::{GetVerbs, Verb, VerbKind};

/// Ключ окна консоли (`CloningConsoleUiKey.Key`).
pub const CONSOLE_UI_KEY: &str = "enum.CloningConsoleUiKey.Key";
/// Порт консоли к сканеру (`CloningConsoleComponent.ScannerPort`).
pub const CONSOLE_SCANNER_PORT: &str = "MedicalScannerSender";
/// Порт консоли к капсуле (`CloningConsoleComponent.PodPort`).
pub const CONSOLE_POD_PORT: &str = "CloningPodSender";
/// Порт сканера (`MedicalScannerComponent.ScannerPort`).
pub const SCANNER_PORT: &str = "MedicalScannerReceiver";
/// Контейнер капсулы.
pub const POD_CONTAINER: &str = "clonepod-bodyContainer";
/// Контейнер сканера.
pub const SCANNER_CONTAINER: &str = "scanner-bodyContainer";
/// Вид капсулы (`CloningPodVisuals.Status`).
pub const POD_VISUALS: &str = "enum.CloningPodVisuals.Status";
/// Вид сканера (`MedicalScannerVisuals.Status`).
pub const SCANNER_VISUALS: &str = "enum.MedicalScannerVisuals.Status";
/// Настройки клонирования капсулы (`SettingsId`).
pub const POD_SETTINGS: &str = "CloningPod";
/// Доля стоимости в лёгком режиме (`EasyModeCloningCost`).
pub const EASY_MODE_COST: f32 = 0.7;

/// Лёгкий режим биомассы (`CCVars.BiomassEasyMode`).
pub const BIOMASS_EASY_MODE: CVarDef<bool> = CVarDef::new(
    "biomass.easy_mode",
    true,
    CVarFlags::SERVERONLY,
    "Клонирование тратит 70 % биомассы.",
);

fn pod_port() -> String {
    "CloningPodReceiver".into()
}
fn biomass() -> String {
    "Biomass".into()
}
fn thirty() -> f32 {
    30.0
}
fn abomination() -> String {
    "MobAbomination".into()
}
fn scream() -> SoundSpecifier {
    SoundSpecifier::collection("ZombieScreams")
}
fn four() -> f32 {
    4.0
}
fn one() -> f32 {
    1.0
}

/// Состояние капсулы (`CloningPodStatus`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CloningPodStatus {
    #[default]
    Idle,
    Cloning,
    Gore,
    NoMind,
}

impl CloningPodStatus {
    pub fn name(self) -> &'static str {
        match self {
            Self::Idle => "Idle",
            Self::Cloning => "Cloning",
            Self::Gore => "Gore",
            Self::NoMind => "NoMind",
        }
    }
}

/// Капсула (`CloningPodComponent`). Время — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloningPod {
    #[serde(default = "pod_port")]
    pub pod_port: String,
    #[serde(skip)]
    pub cloning_progress: f32,
    #[serde(skip)]
    pub used_biomass: i32,
    #[serde(skip)]
    pub failed_clone: bool,
    #[serde(default = "biomass")]
    pub required_material: String,
    #[serde(default = "thirty")]
    pub cloning_time: f32,
    #[serde(default = "abomination")]
    pub mob_spawn_id: String,
    #[serde(default = "scream")]
    pub scream_sound: SoundSpecifier,
    #[serde(skip)]
    pub status: CloningPodStatus,
    #[serde(skip)]
    pub connected_console: Option<Entity>,
}

/// Капсула занята (`ActiveCloningPodComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq)]
pub struct ActiveCloningPod;

/// Клон ждёт разум (`BeingClonedComponent`).
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct BeingCloned {
    pub mind: Entity,
    pub parent: Entity,
}

/// Консоль (`CloningConsoleComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloningConsole {
    #[serde(skip)]
    pub genetic_scanner: Option<Entity>,
    #[serde(skip)]
    pub cloning_pod: Option<Entity>,
    #[serde(default = "four")]
    pub max_distance: f32,
    #[serde(skip, default = "yes")]
    pub genetic_scanner_in_range: bool,
    #[serde(skip, default = "yes")]
    pub cloning_pod_in_range: bool,
}

fn yes() -> bool {
    true
}

/// Сканер тел (`MedicalScannerComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MedicalScanner {
    #[serde(skip)]
    pub connected_console: Option<Entity>,
    #[serde(default = "one")]
    pub cloning_fail_chance_multiplier: f32,
}

/// Состояние сканера (`MedicalScannerStatus`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MedicalScannerStatus {
    Off,
    Open,
    Red,
    Death,
    Green,
    Yellow,
}

impl MedicalScannerStatus {
    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Open => "Open",
            Self::Red => "Red",
            Self::Death => "Death",
            Self::Green => "Green",
            Self::Yellow => "Yellow",
        }
    }
}

/// Состояние для окна (`ClonerStatus`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClonerStatus {
    Ready,
    ScannerEmpty,
    ScannerOccupantAlive,
    OccupantMetaphyiscal,
    ClonerOccupied,
    NoClonerDetected,
    NoMindDetected,
}

/// Окно консоли (`CloningConsoleBoundUserInterfaceState`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CloningConsoleState {
    pub scanner_body_info: Option<String>,
    pub cloner_body_info: Option<String>,
    pub mind_present: bool,
    pub cloning_status: ClonerStatus,
    pub scanner_connected: bool,
    pub scanner_in_range: bool,
    pub cloner_connected: bool,
    pub cloner_in_range: bool,
}

/// Кнопка окна (`UiButton`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CloningConsoleButton {
    Clone,
    Eject,
}

/// Нажата кнопка (`UiButtonPressedMessage`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloningConsoleButtonPressed(pub CloningConsoleButton);

/// Открыть окно согласия. Сервер → клиент.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcceptCloningOpen;

/// Ответ игрока (`AcceptCloningChoiceMessage`). Клиент → сервер.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcceptCloningChoice {
    pub accept: bool,
}

/// Окно открыто у клиента. Ресурс клиента.
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ClientAcceptCloning {
    pub open: bool,
}

/// Клоны, ждущие разум (`ClonesWaitingForMind`), и открытые окна согласия: сессия →
/// разум. Ресурс сервера.
#[derive(Resource, Debug, Default)]
pub struct CloningState {
    pub clones_waiting_for_mind: HashMap<Entity, Entity>,
    pub offers: HashMap<Entity, Entity>,
}

fn contained(world: &World, owner: Entity, id: &str) -> Option<Entity> {
    world
        .container(owner, id)
        .and_then(|c| c.entities().first().copied())
}

fn is_dead(world: &World, entity: Entity) -> bool {
    world.mob_state(entity) == Some(MobState::Dead)
}

fn anchored(world: &World, entity: Entity) -> bool {
    world
        .get::<Transform>(entity)
        .is_some_and(Transform::anchored)
}

fn speak(world: &mut World, console: Entity, text: &str) {
    try_send_in_game_ic_message(
        world,
        console,
        text,
        InGameIcChatType::Speak,
        ChatTransmitRange::Normal,
        false,
        None,
        None,
        false,
        false,
    );
}

// Капсула.

/// Сменить состояние капсулы (`UpdateStatus`).
pub fn update_status(world: &mut World, pod: Entity, status: CloningPodStatus) {
    if let Some(mut c) = world.get_mut::<CloningPod>(pod) {
        c.status = status;
    }
    world.set_appearance(pod, POD_VISUALS, status.name());
}

/// Перенести разум в ждущий клон (`TransferMindToClone`).
pub fn transfer_mind_to_clone(world: &mut World, mind: Entity) {
    let Some(clone) = world
        .get_resource::<CloningState>()
        .and_then(|s| s.clones_waiting_for_mind.get(&mind).copied())
    else {
        return;
    };
    if world.get_entity(clone).is_err()
        || world
            .get::<crate::mind::MindContainer>(clone)
            .is_none_or(|c| c.mind.is_some())
    {
        return;
    }
    crate::mind::transfer_to(world, mind, Some(clone), true, false);
    crate::mind::unvisit(world, mind);
    if let Some(mut state) = world.get_resource_mut::<CloningState>() {
        state.clones_waiting_for_mind.remove(&mind);
    }
}

/// Клонировать тело (`CloningPodSystem.TryCloning`).
pub fn try_cloning(
    world: &mut World,
    pod: Entity,
    body: Entity,
    mind: Entity,
    fail_chance_modifier: f32,
) -> bool {
    let Some(c) = world.get::<CloningPod>(pod).cloned() else {
        return false;
    };
    if world.get::<ActiveCloningPod>(pod).is_some() {
        return false;
    }
    if let Some(clone) = world
        .get_resource::<CloningState>()
        .and_then(|s| s.clones_waiting_for_mind.get(&mind).copied())
    {
        let alive_free = world.get_entity(clone).is_ok()
            && !is_dead(world, clone)
            && world
                .get::<crate::mind::MindContainer>(clone)
                .is_some_and(|m| m.mind.is_none() || m.mind == Some(mind));
        if alive_free {
            return false;
        }
        if let Some(mut state) = world.get_resource_mut::<CloningState>() {
            state.clones_waiting_for_mind.remove(&mind);
        }
    }
    let Some(state) = world.get::<Mind>(mind).cloned() else {
        return false;
    };
    if state
        .owned_entity
        .is_some_and(|owned| !is_dead(world, owned))
    {
        return false;
    }
    let Some(session) = state
        .user_id
        .and_then(|user| crate::mind::session_of_user(world, user))
    else {
        return false;
    };
    let Some(mass) = world.get::<Fixtures>(body).map(Fixtures::mass) else {
        return false;
    };
    let mut cost = mass.round() as i32;
    if world.cvar(&BIOMASS_EASY_MODE) {
        cost = (cost as f32 * EASY_MODE_COST).round() as i32;
    }
    let biomass = crate::materials::material_amount(world, pod, &c.required_material, false);
    if biomass < cost {
        if let Some(console) = c.connected_console {
            let text = loc(
                world,
                "cloning-console-chat-error",
                &[("units", astrocore_loc::LocArg::from(cost))],
            );
            speak(world, console, &text);
        }
        return false;
    }
    // Клеточный урон — шанс неудачи.
    let cellular = world
        .get::<crate::damage::Damageable>(body)
        .and_then(|d| d.damage.types.get("Cellular").copied());
    if let Some(cellular) = cellular {
        let chance = (cellular.float() / 100.0).clamp(0.0, 1.0) * fail_chance_modifier;
        if cellular > crate::fixed_point::FixedPoint2::ZERO
            && let Some(console) = c.connected_console
        {
            let percent = (100.0 - chance * 100.0).round();
            let text = loc(
                world,
                "cloning-console-cellular-warning",
                &[("percent", astrocore_loc::LocArg::from(percent))],
            );
            speak(world, console, &text);
        }
        if crate::random::random(world).prob(chance) {
            if let Some(mut c) = world.get_mut::<CloningPod>(pod) {
                c.failed_clone = true;
                c.used_biomass = cost;
            }
            update_status(world, pod, CloningPodStatus::Gore);
            world.entity_mut(pod).insert(ActiveCloningPod);
            crate::materials::try_change_material_amount(
                world,
                pod,
                &c.required_material,
                -cost,
                false,
            );
            return true;
        }
    }
    let at = world.map_coordinates(body);
    let Some(clone) = crate::cloning::try_cloning(world, body, at, POD_SETTINGS) else {
        if let Some(console) = c.connected_console {
            let text = loc(world, "cloning-console-uncloneable-trait-error", &[]);
            speak(world, console, &text);
        }
        return false;
    };
    world
        .entity_mut(clone)
        .insert(BeingCloned { mind, parent: pod });
    world.ensure_container(pod, POD_CONTAINER, ContainerKind::Slot);
    let _ = world.insert_into_container(clone, pod, POD_CONTAINER);
    if let Some(mut state) = world.get_resource_mut::<CloningState>() {
        state.clones_waiting_for_mind.insert(mind, clone);
        state.offers.insert(session, mind);
    }
    world.send_net_event(NetTarget::Session(session), &AcceptCloningOpen);
    update_status(world, pod, CloningPodStatus::NoMind);
    world.entity_mut(pod).insert(ActiveCloningPod);
    crate::materials::try_change_material_amount(world, pod, &c.required_material, -cost, false);
    if let Some(mut c) = world.get_mut::<CloningPod>(pod) {
        c.used_biomass = cost;
    }
    true
}

/// Выпустить клон (`Eject`).
pub fn eject(world: &mut World, pod: Entity) {
    let Some(c) = world.get::<CloningPod>(pod).cloned() else {
        return;
    };
    let Some(body) = contained(world, pod, POD_CONTAINER) else {
        return;
    };
    if c.cloning_progress < c.cloning_time {
        return;
    }
    world.remove_comp::<BeingCloned>(body);
    let _ = world.remove_from_container(body, None);
    if let Some(mut c) = world.get_mut::<CloningPod>(pod) {
        c.cloning_progress = 0.0;
        c.used_biomass = 0;
    }
    update_status(world, pod, CloningPodStatus::Idle);
    world.remove_comp::<ActiveCloningPod>(pod);
}

/// Неудачное клонирование (`EndFailedCloning`): кровь, аммиак, часть биомассы.
fn end_failed_cloning(world: &mut World, pod: Entity) {
    let Some(c) = world.get::<CloningPod>(pod).cloned() else {
        return;
    };
    if let Some(mut c) = world.get_mut::<CloningPod>(pod) {
        c.failed_clone = false;
        c.cloning_progress = 0.0;
    }
    update_status(world, pod, CloningPodStatus::Idle);
    // Взломанная капсула выпускает мерзость вместо клона.
    let emagged = world.get::<Emagged>(pod).is_some();
    if emagged {
        world.play_entity(&c.scream_sound, pod, None);
        if let Some(at) = world.coordinates(pod) {
            let _ = world.spawn_attached(&c.mob_spawn_id, at);
        }
    }
    let tile = crate::spreader::entity_tile(world, pod);
    let mut blood = Solution::default();
    loop {
        if let Some((grid, cell)) = tile {
            crate::atmos::modify_tile_mixture(world, grid, cell, true, |air| {
                air.adjust_moles(crate::atmos::gas::AMMONIA, 6.0);
            });
        }
        blood.add_reagent(
            ReagentId::new("Blood"),
            crate::fixed_point::FixedPoint2::new(50),
        );
        if crate::random::random(world).prob(0.2) {
            break;
        }
    }
    crate::puddle::try_spill_at_entity(world, pod, &blood, true);
    let max = (c.used_biomass as f32 / 2.5) as i32;
    if !emagged
        && max > 1
        && let Some(at) = world.coordinates(pod)
    {
        let amount = crate::random::random(world).range(1, max);
        crate::materials::spawn_multiple_from_material(world, amount, &c.required_material, at);
    }
    if let Some(mut c) = world.get_mut::<CloningPod>(pod) {
        c.used_biomass = 0;
    }
    world.remove_comp::<ActiveCloningPod>(pod);
}

// Консоль.

/// Данные окна (`GetUserInterfaceState`).
pub fn console_state(world: &mut World, console: Entity) -> Option<CloningConsoleState> {
    let c = world.get::<CloningConsole>(console)?.clone();
    let mut status = ClonerStatus::Ready;
    let mut scanner_body_info = loc(world, "generic-unknown", &[]);
    let mut scanner_connected = false;
    if let Some(scanner) = c
        .genetic_scanner
        .filter(|s| world.get::<MedicalScanner>(*s).is_some())
    {
        scanner_connected = true;
        match contained(world, scanner, SCANNER_CONTAINER) {
            Some(body) if world.get::<MobStateComponent>(body).is_some() => {
                scanner_body_info = world.entity_name(body);
                if !is_dead(world, body) {
                    status = ClonerStatus::ScannerOccupantAlive;
                } else {
                    let online = crate::mind::mind_of(world, body)
                        .and_then(|m| world.get::<Mind>(m)?.user_id)
                        .and_then(|user| crate::mind::session_of_user(world, user))
                        .is_some();
                    if !online {
                        status = ClonerStatus::NoMindDetected;
                    }
                }
            }
            _ => status = ClonerStatus::ScannerEmpty,
        }
    }
    let mut cloner_body_info = loc(world, "generic-unknown", &[]);
    let mut cloner_connected = false;
    let mut mind_present = false;
    match c
        .cloning_pod
        .filter(|p| world.get::<CloningPod>(*p).is_some() && anchored(world, *p))
    {
        Some(pod) => {
            cloner_connected = true;
            mind_present = world
                .get::<CloningPod>(pod)
                .is_some_and(|p| p.status == CloningPodStatus::Cloning);
            if world.get::<ActiveCloningPod>(pod).is_some() {
                if let Some(body) = contained(world, pod, POD_CONTAINER) {
                    cloner_body_info = world.entity_name(body);
                }
                status = ClonerStatus::ClonerOccupied;
            }
        }
        None => status = ClonerStatus::NoClonerDetected,
    }
    Some(CloningConsoleState {
        scanner_body_info: Some(scanner_body_info),
        cloner_body_info: Some(cloner_body_info),
        mind_present,
        cloning_status: status,
        scanner_connected,
        scanner_in_range: c.genetic_scanner_in_range,
        cloner_connected,
        cloner_in_range: c.cloning_pod_in_range,
    })
}

/// Обновить окно (`UpdateUserInterface`): без питания окна закрываются.
pub fn update_console_ui(world: &mut World, console: Entity) {
    if !crate::power::is_powered(world, console) {
        world.close_ui_for_all(console, CONSOLE_UI_KEY);
        return;
    }
    if let Some(state) = console_state(world, console) {
        world.set_ui_state(console, CONSOLE_UI_KEY, &state);
    }
}

/// Проверить расстояния (`RecheckConnections`).
pub fn recheck_connections(world: &mut World, console: Entity) {
    let Some(c) = world.get::<CloningConsole>(console).cloned() else {
        return;
    };
    let distance = |world: &World, other: Entity| match (
        world.map_coordinates(other),
        world.map_coordinates(console),
    ) {
        (Some(a), Some(b)) if a.map == b.map => (a.position - b.position).length(),
        _ => 0.0,
    };
    let scanner_in = c
        .genetic_scanner
        .map(|s| distance(world, s) <= c.max_distance);
    let pod_in = c.cloning_pod.map(|p| distance(world, p) <= c.max_distance);
    if let Some(mut c) = world.get_mut::<CloningConsole>(console) {
        if let Some(v) = scanner_in {
            c.genetic_scanner_in_range = v;
        }
        if let Some(v) = pod_in {
            c.cloning_pod_in_range = v;
        }
    }
    update_console_ui(world, console);
}

/// Клонировать тело из сканера (`TryClone`).
pub fn try_clone(world: &mut World, console: Entity) {
    let Some(c) = world.get::<CloningConsole>(console).cloned() else {
        return;
    };
    let (Some(pod), Some(scanner)) = (c.cloning_pod, c.genetic_scanner) else {
        return;
    };
    let Some(multiplier) = world
        .get::<MedicalScanner>(scanner)
        .map(|s| s.cloning_fail_chance_multiplier)
    else {
        return;
    };
    if world.get::<CloningPod>(pod).is_none() || !anchored(world, pod) || !anchored(world, scanner)
    {
        return;
    }
    if !c.cloning_pod_in_range || !c.genetic_scanner_in_range {
        return;
    }
    let Some(body) = contained(world, scanner, SCANNER_CONTAINER) else {
        return;
    };
    let Some(mind) = crate::mind::mind_of(world, body) else {
        return;
    };
    let online = world
        .get::<Mind>(mind)
        .and_then(|m| m.user_id)
        .and_then(|user| crate::mind::session_of_user(world, user))
        .is_some();
    if !online {
        return;
    }
    if try_cloning(world, pod, body, mind, multiplier) {
        let text = format!(
            "{} successfully cloned {}.",
            world.entity_name(console),
            world.entity_name(body)
        );
        add_admin_log(world, LogType::Action, LogImpact::Medium, &text, &[], &[]);
    }
}

// Сканер.

/// Подходит ли тело (`CanScannerInsert`).
pub fn can_scanner_insert(world: &World, target: Entity) -> bool {
    world.get::<crate::body::Body>(target).is_some()
}

/// Состояние сканера (`GetStatus`).
pub fn scanner_status(world: &World, scanner: Entity) -> MedicalScannerStatus {
    if !crate::power::is_powered(world, scanner) {
        return MedicalScannerStatus::Off;
    }
    let Some(body) = contained(world, scanner, SCANNER_CONTAINER) else {
        return MedicalScannerStatus::Open;
    };
    match world.mob_state(body) {
        None => MedicalScannerStatus::Yellow,
        Some(MobState::Alive) => MedicalScannerStatus::Green,
        Some(MobState::Critical) => MedicalScannerStatus::Red,
        Some(MobState::Dead) => MedicalScannerStatus::Death,
        Some(_) => MedicalScannerStatus::Yellow,
    }
}

fn update_scanner_appearance(world: &mut World, scanner: Entity) {
    let status = scanner_status(world, scanner);
    world.set_appearance(scanner, SCANNER_VISUALS, status.name());
}

/// Положить тело (`InsertBody`).
pub fn insert_body(world: &mut World, scanner: Entity, target: Entity) {
    if contained(world, scanner, SCANNER_CONTAINER).is_some() || !can_scanner_insert(world, target)
    {
        return;
    }
    world.ensure_container(scanner, SCANNER_CONTAINER, ContainerKind::Slot);
    let _ = world.insert_into_container(target, scanner, SCANNER_CONTAINER);
    update_scanner_appearance(world, scanner);
}

/// Вынуть тело (`EjectBody`).
pub fn eject_body(world: &mut World, scanner: Entity) {
    let Some(body) = contained(world, scanner, SCANNER_CONTAINER) else {
        return;
    };
    let _ = world.remove_from_container(body, None);
    update_scanner_appearance(world, scanner);
}

fn update(world: &mut World) {
    let dt = world.resource::<GameTime>().frame_time();
    let pods: Vec<Entity> = world
        .query_filtered::<Entity, bevy_ecs::query::With<ActiveCloningPod>>()
        .iter(world)
        .collect();
    for pod in pods {
        if !crate::power::is_powered(world, pod) {
            continue;
        }
        let Some(c) = world.get::<CloningPod>(pod).cloned() else {
            continue;
        };
        if contained(world, pod, POD_CONTAINER).is_none() && !c.failed_clone {
            continue;
        }
        let progress = c.cloning_progress + dt;
        if let Some(mut c) = world.get_mut::<CloningPod>(pod) {
            c.cloning_progress = progress;
        }
        if progress < c.cloning_time {
            continue;
        }
        if c.failed_clone {
            end_failed_cloning(world, pod);
        } else {
            eject(world, pod);
        }
    }
    // Вид сканеров раз в секунду.
    if world.resource::<GameTime>().tick.0.is_multiple_of(30) {
        let scanners: Vec<Entity> = world
            .query_filtered::<Entity, bevy_ecs::query::With<MedicalScanner>>()
            .iter(world)
            .collect();
        for scanner in scanners {
            update_scanner_appearance(world, scanner);
        }
    }
    // Лежащий в сканере жмёт движение — выйти (`ContainerRelayMovementEntityEvent`).
    let pressing: Vec<(Entity, Entity)> = world
        .query::<(Entity, &astrocore_movement::InputMover)>()
        .iter(world)
        .filter(|(_, m)| m.can_move && m.held.0 & !astrocore_movement::MoveButtons::WALK.0 != 0)
        .filter_map(|(e, _)| {
            let holder = world.containing_container(e)?;
            (&*holder.id == SCANNER_CONTAINER).then_some((e, holder.owner))
        })
        .collect();
    for (entity, scanner) in pressing {
        if crate::action_blocker::ActionBlockerWorldExt::can_interact(world, entity, Some(scanner))
        {
            eject_body(world, scanner);
        }
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<CloningPod>();
    world.register_data_component::<CloningConsole>();
    world.register_data_component::<MedicalScanner>();
    world.register_ui_message::<CloningConsoleButtonPressed>();
    world.register_net_event::<AcceptCloningOpen>();
    world.register_net_event::<AcceptCloningChoice>();
    if !side.is_server() {
        world.init_resource::<ClientAcceptCloning>();
        world.subscribe_net_event::<AcceptCloningOpen>(|world, _| {
            world.insert_resource(ClientAcceptCloning { open: true });
        });
        return;
    }
    world.register_cvar(&BIOMASS_EASY_MODE);
    world.init_resource::<CloningState>();
    world.subscribe_broadcast::<crate::game_ticker::RoundRestartCleanup>(|world, _| {
        if let Some(mut state) = world.get_resource_mut::<CloningState>() {
            state.clones_waiting_for_mind.clear();
        }
    });
    world.subscribe_net_event::<AcceptCloningChoice>(|world, event| {
        let Some(session) = event.session else {
            return;
        };
        let accept = event.event.accept;
        let Some(mind) = world
            .get_resource_mut::<CloningState>()
            .and_then(|mut s| s.offers.remove(&session))
        else {
            return;
        };
        if accept {
            transfer_mind_to_clone(world, mind);
        }
    });
    world.subscribe_broadcast::<PlayerDisconnected>(|world, event| {
        if let Some(mut state) = world.get_resource_mut::<CloningState>() {
            state.offers.remove(&event.session);
        }
    });
    // Капсула.
    world.subscribe::<BeingCloned, MindAdded>(|world, clone, _| {
        let Some(being) = world.get::<BeingCloned>(clone).copied() else {
            return;
        };
        let valid = world.get::<CloningPod>(being.parent).is_some()
            && contained(world, being.parent, POD_CONTAINER) == Some(clone);
        if !valid {
            world.remove_comp::<BeingCloned>(clone);
            return;
        }
        update_status(world, being.parent, CloningPodStatus::Cloning);
    });
    world.subscribe::<CloningPod, GotEmagged>(|world, pod, event| {
        if !interaction_applies(world, pod, event) || !crate::power::is_powered(world, pod) {
            return;
        }
        let text = loc(world, "cloning-pod-component-upgrade-emag-requirement", &[]);
        world.popup_entity(&text, pod, PopupType::Small);
        event.handled = true;
    });
    world.subscribe::<CloningPod, ComponentStartup>(|world, pod, _| {
        world.ensure_container(pod, POD_CONTAINER, ContainerKind::Slot);
        if let Some(port) = world.get::<CloningPod>(pod).map(|c| c.pod_port.clone()) {
            ensure_sink_ports(world, pod, &[port.as_str()]);
        }
    });
    world.subscribe::<CloningPod, SinkPortDisconnected>(|world, pod, event| {
        if let Some(mut c) = world.get_mut::<CloningPod>(pod)
            && c.pod_port == event.port
        {
            c.connected_console = None;
        }
    });
    world.subscribe::<CloningPod, AnchorStateChanged>(|world, pod, event| {
        let Some(console) = world
            .get::<CloningPod>(pod)
            .and_then(|c| c.connected_console)
            .filter(|c| world.get::<CloningConsole>(*c).is_some())
        else {
            return;
        };
        if event.anchored {
            recheck_connections(world, console);
        } else {
            update_console_ui(world, console);
        }
    });
    world.subscribe::<CloningPod, Examined>(|world, pod, event| {
        if !event.is_in_details_range || !crate::power::is_powered(world, pod) {
            return;
        }
        let Some(material) = world
            .get::<CloningPod>(pod)
            .map(|c| c.required_material.clone())
        else {
            return;
        };
        let amount = crate::materials::material_amount(world, pod, &material, false);
        event.push_markup(
            loc(
                world,
                "cloning-pod-biomass",
                &[("number", astrocore_loc::LocArg::from(amount))],
            ),
            0,
        );
    });
    // Консоль.
    world.subscribe::<CloningConsole, ComponentStartup>(|world, console, _| {
        ensure_source_ports(world, console, &[CONSOLE_SCANNER_PORT, CONSOLE_POD_PORT]);
    });
    world.subscribe::<CloningConsole, BoundUiMessage<CloningConsoleButtonPressed>>(
        |world, console, event| {
            if !crate::power::is_powered(world, console) {
                return;
            }
            if event.message.0 == CloningConsoleButton::Clone {
                try_clone(world, console);
            }
            update_console_ui(world, console);
        },
    );
    world.subscribe::<CloningConsole, BoundUiOpened>(|world, console, _| {
        update_console_ui(world, console);
    });
    world.subscribe::<CloningConsole, PowerChanged>(|world, console, _| {
        update_console_ui(world, console);
    });
    world.subscribe::<CloningConsole, MapInit>(|world, console, _| {
        let sinks: Vec<Entity> = world
            .get::<DeviceLinkSource>(console)
            .map(|s| s.outputs.values().flatten().copied().collect())
            .unwrap_or_default();
        for sink in sinks {
            if world.get::<MedicalScanner>(sink).is_some() {
                if let Some(mut c) = world.get_mut::<CloningConsole>(console) {
                    c.genetic_scanner = Some(sink);
                }
                if let Some(mut s) = world.get_mut::<MedicalScanner>(sink) {
                    s.connected_console = Some(console);
                }
            }
            if world.get::<CloningPod>(sink).is_some() {
                if let Some(mut c) = world.get_mut::<CloningConsole>(console) {
                    c.cloning_pod = Some(sink);
                }
                if let Some(mut p) = world.get_mut::<CloningPod>(sink) {
                    p.connected_console = Some(console);
                }
            }
        }
    });
    world.subscribe::<CloningConsole, NewLink>(|world, console, event| {
        let sink = event.sink;
        if event.source_port == CONSOLE_SCANNER_PORT && world.get::<MedicalScanner>(sink).is_some()
        {
            if let Some(mut c) = world.get_mut::<CloningConsole>(console) {
                c.genetic_scanner = Some(sink);
            }
            if let Some(mut s) = world.get_mut::<MedicalScanner>(sink) {
                s.connected_console = Some(console);
            }
        }
        if event.source_port == CONSOLE_POD_PORT && world.get::<CloningPod>(sink).is_some() {
            if let Some(mut c) = world.get_mut::<CloningConsole>(console) {
                c.cloning_pod = Some(sink);
            }
            if let Some(mut p) = world.get_mut::<CloningPod>(sink) {
                p.connected_console = Some(console);
            }
        }
        recheck_connections(world, console);
    });
    world.subscribe::<CloningConsole, SourcePortDisconnected>(|world, console, event| {
        if let Some(mut c) = world.get_mut::<CloningConsole>(console) {
            if event.port == CONSOLE_SCANNER_PORT {
                c.genetic_scanner = None;
            }
            if event.port == CONSOLE_POD_PORT {
                c.cloning_pod = None;
            }
        }
        update_console_ui(world, console);
    });
    world.subscribe::<CloningConsole, AnchorStateChanged>(|world, console, event| {
        if event.anchored {
            recheck_connections(world, console);
        } else {
            update_console_ui(world, console);
        }
    });
    // Сканер.
    world.subscribe::<MedicalScanner, ComponentStartup>(|world, scanner, _| {
        world.ensure_container(scanner, SCANNER_CONTAINER, ContainerKind::Slot);
        ensure_sink_ports(world, scanner, &[SCANNER_PORT]);
    });
    world.subscribe::<MedicalScanner, GetVerbs>(|world, scanner, event| {
        if !event.can_access || !event.can_interact {
            return;
        }
        let occupied = contained(world, scanner, SCANNER_CONTAINER).is_some();
        match event.kind {
            VerbKind::Interaction => {
                // Как в SS14: вставляется цель глагола — сам сканер, то есть ничего.
                let Some(using) = event.using else {
                    return;
                };
                if occupied || !can_scanner_insert(world, using) {
                    return;
                }
                let target = event.target;
                let name = world.entity_name(using);
                let mut verb = Verb::new(VerbKind::Interaction, name, move |world| {
                    insert_body(world, scanner, target);
                });
                verb.category = Some("verb-categories-insert".into());
                event.verbs.push(verb);
            }
            VerbKind::Alternative => {
                let user = event.user;
                if occupied {
                    let text = loc(world, "medical-scanner-verb-noun-occupant", &[]);
                    let mut verb = Verb::new(VerbKind::Alternative, text, move |world| {
                        eject_body(world, scanner);
                    });
                    verb.category = Some("verb-categories-eject".into());
                    verb.priority = 1;
                    event.verbs.push(verb);
                } else if can_scanner_insert(world, user)
                    && world
                        .get::<astrocore_movement::InputMover>(user)
                        .is_some_and(|m| m.can_move)
                {
                    let text = loc(world, "medical-scanner-verb-enter", &[]);
                    event
                        .verbs
                        .push(Verb::new(VerbKind::Alternative, text, move |world| {
                            insert_body(world, scanner, user);
                        }));
                }
            }
            _ => {}
        }
    });
    world.subscribe::<MedicalScanner, crate::destructible::Destroyed>(|world, scanner, _| {
        eject_body(world, scanner);
    });
    world.subscribe::<MedicalScanner, DragDropTarget>(|world, scanner, event| {
        let dragged = event.dragged;
        insert_body(world, scanner, dragged);
    });
    world.subscribe::<MedicalScanner, CanDropTarget>(|world, _, event| {
        event.handled = true;
        let dragged = event.dragged;
        event.can_drop |= can_scanner_insert(world, dragged);
    });
    world.subscribe::<MedicalScanner, SinkPortDisconnected>(|world, scanner, event| {
        if event.port == SCANNER_PORT
            && let Some(mut s) = world.get_mut::<MedicalScanner>(scanner)
        {
            s.connected_console = None;
        }
    });
    world.subscribe::<MedicalScanner, AnchorStateChanged>(|world, scanner, event| {
        let Some(console) = world
            .get::<MedicalScanner>(scanner)
            .and_then(|s| s.connected_console)
            .filter(|c| world.get::<CloningConsole>(*c).is_some())
        else {
            return;
        };
        if event.anchored {
            recheck_connections(world, console);
        } else {
            update_console_ui(world, console);
        }
    });
    world.add_game_systems(Update, update);
}

#[cfg(test)]
mod tests;
