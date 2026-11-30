//! Криокапсула: тело кладут внутрь перетаскиванием (2 с), капсула держит свой воздух (связан
//! с сетью труб через порт), тело дышит им и остывает в 15 раз быстрее; при питании каждые
//! 2 с в кровь вводится по 1 ед. из буфера, а буфер игрок наполняет из колбы кнопками окна
//! (1/5/10/20 ед.). Внутри тело стоит; порог урона от холода снижен (`ContainerTemperature`
//! капсулы). Окно показывает воздух, колбу, буфер и сведения медсканера. Перерезанный
//! провод замка не выпускает пациента — капсулу вскрывают ломом. Образец —
//! `SharedCryoPodSystem`, `CryoPodSystem`, `InsideCryoPodSystem`, `CryoPodComponent`,
//! `CryoPodAirComponent`, `InsideCryoPodComponent`, `CryoPodEjectLockWireAction` SS14
//! @ 2f4a2aad.
//!
//! Как в SS14: при потере питания закрывается окно медсканера капсулы (а не её собственное);
//! тревога температуры тела в капсуле считается по обычным порогам.
//!
//! Взлом электромагнитом запирает капсулу навсегда (`PermaLocked`); взломать можно снова,
//! пока она не заперта так.
//!
//! Нет пока: залезания при выходе (`ForciblySetClimbing`).

use std::time::Duration;

use astrocore_ecs::{
    ComponentInit, EventWorldExt, GameTime, GameWorldExt, MapInit, RegistryWorldExt, Update,
};
use astrocore_loc::EntityNameWorldExt;
use astrocore_map::{
    ContainerKind, ContainerWorldExt, EntGotRemovedFromContainer, EntInsertedIntoContainer,
    EntRemovedFromContainer,
};
use astrocore_net::{AppearanceWorldExt, NetRegistryWorldExt};
use astrocore_ui::{BoundUiMessage, BoundUiOpened, UiWorldExt, UserInterface};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::activatable_ui::ActivatableUiOpenAttempt;
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::atmos::gas::GasMixture;
use crate::atmos_devices::AtmosDeviceUpdate;
use crate::barotrauma::{ExposedAirChanged, ExposedGetAir};
use crate::damage::DamageableWorldExt;
use crate::do_after::{DoAfterArgs, DoAfterDone, DoAfterWorldExt};
use crate::drag_drop::{CanDropTarget, DragDropTarget};
use crate::emag::{EmagType, GotEmagged};
use crate::examine::{Examined, loc};
use crate::fixed_point::FixedPoint2;
use crate::gas_analyzer::{GasAnalyzerScan, GasMixEntry, gas_mix_entry};
use crate::health_analyzer::{HEALTH_ANALYZER_UI_KEY, HealthAnalyzerUiState};
use crate::interaction::InteractUsing;
use crate::mobs::{MobStateComponent, MobStateWorldExt};
use crate::popups::{PopupType, PopupWorldExt};
use crate::power::PowerChanged;
use crate::solution::ReagentId;
use crate::solution_container as containers;
use crate::standing::{DownAttempt, StandingWorldExt};
use crate::temperature::BeforeHeatExchange;
use crate::tools::{ToolWorldExt, register_tool_event};
use crate::verbs::{GetVerbs, Verb, VerbKind};

pub const BODY_CONTAINER: &str = "scanner-body";
pub const INJECTION_BUFFER: &str = "injectionBuffer";
pub const UI_KEY: &str = "enum.CryoPodUiKey.Key";
pub const VISUALS_CONTAINS_ENTITY: &str = "enum.CryoPodVisuals.ContainsEntity";
pub const VISUALS_IS_ON: &str = "enum.CryoPodVisuals.IsOn";
/// Объём своего воздуха капсулы, л (`CryoPodAirComponent.Air`).
pub const AIR_VOLUME: f32 = 2000.0;

fn port_name() -> String {
    "port".to_owned()
}

fn beaker_slot() -> String {
    "beakerSlot".to_owned()
}

fn two() -> f64 {
    2.0
}

fn one() -> f64 {
    1.0
}

fn one_unit() -> FixedPoint2 {
    FixedPoint2::new(1)
}

fn entry_delay() -> f32 {
    2.0
}

fn pry_delay() -> f32 {
    5.0
}

fn prying() -> String {
    "Prying".to_owned()
}

/// Криокапсула (`CryoPodComponent`). Время — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CryoPod {
    #[serde(default = "port_name")]
    pub port_name: String,
    #[serde(default = "beaker_slot")]
    pub solution_container_name: String,
    #[serde(default = "two")]
    pub beaker_transfer_time: f64,
    #[serde(skip)]
    pub next_injection_time: Duration,
    #[serde(default = "one")]
    pub ui_update_interval: f64,
    #[serde(skip)]
    pub next_ui_update_time: Duration,
    #[serde(default = "one_unit")]
    pub beaker_transfer_amount: FixedPoint2,
    #[serde(default = "entry_delay")]
    pub entry_delay: f32,
    #[serde(default = "pry_delay")]
    pub pry_delay: f32,
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub perma_locked: bool,
    #[serde(default = "prying")]
    pub unlock_tool_quality: String,
}

/// Капсула с питанием (`ActiveCryoPodComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq)]
pub struct ActiveCryoPod;

/// Свой воздух капсулы (`CryoPodAirComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CryoPodAir {
    #[serde(skip, default = "pod_air")]
    pub air: GasMixture,
}

fn pod_air() -> GasMixture {
    GasMixture::new(AIR_VOLUME)
}

fn conductance() -> f32 {
    15.0
}

/// Тело в капсуле (`InsideCryoPodComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InsideCryoPod {
    /// Множитель теплообмена с воздухом капсулы.
    #[serde(default = "conductance")]
    pub conductance_mod: f32,
}

/// Тело уложено (`CryoPodDragFinished`).
#[derive(Debug, Clone, Copy)]
pub struct CryoPodDragFinished;

/// Капсула вскрыта ломом (`CryoPodPryFinished`).
#[derive(Debug, Clone, Copy)]
pub struct CryoPodPryFinished;

/// Кнопки «вынуть пациента» и «вынуть колбу» (`CryoPodSimpleUiMessage`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CryoPodSimpleUiMessage {
    EjectPatient,
    EjectBeaker,
}

/// Перелить в буфер (`CryoPodInjectUiMessage`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CryoPodInjectUiMessage {
    pub quantity: FixedPoint2,
}

/// Данные окна (`CryoPodUserMessage`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CryoPodUiState {
    pub gas_mix: GasMixEntry,
    pub health: HealthAnalyzerUiState,
    pub beaker_capacity: Option<FixedPoint2>,
    pub beaker: Option<Vec<(ReagentId, FixedPoint2)>>,
    pub injecting: Option<Vec<(ReagentId, FixedPoint2)>>,
    pub has_damage: bool,
}

fn now(world: &World) -> Duration {
    world.resource::<GameTime>().cur_time()
}

/// Кто лежит в капсуле.
pub fn patient(world: &World, pod: Entity) -> Option<Entity> {
    world
        .container(pod, BODY_CONTAINER)
        .and_then(|c| c.entities().first().copied())
}

fn beaker(world: &World, pod: Entity) -> Option<Entity> {
    let slot = world.get::<CryoPod>(pod)?.solution_container_name.clone();
    crate::item_slots::slot_item(world, pod, &slot)
}

fn log(world: &mut World, text: String) {
    add_admin_log(world, LogType::Action, LogImpact::Medium, &text, &[], &[]);
}

/// Вид, свет (`UpdateAppearance`). Как в SS14, «содержит сущность» — истина, когда капсула
/// пуста: так клиент называет открытую крышку.
fn update_appearance(world: &mut World, pod: Entity) {
    let active = world.get::<ActiveCryoPod>(pod).is_some();
    let occupied = patient(world, pod).is_some();
    if let Some(mut light) = world.get_mut::<astrocore_light::PointLight>(pod) {
        light.enabled = active && occupied;
    }
    world.set_appearance(pod, VISUALS_CONTAINS_ENTITY, !occupied);
    world.set_appearance(pod, VISUALS_IS_ON, active);
}

/// Уложить тело (`InsertBody`): только живое существо (с состоянием), капсула пуста.
pub fn insert_body(world: &mut World, pod: Entity, target: Entity) -> bool {
    if patient(world, pod).is_some() || world.get::<MobStateComponent>(target).is_none() {
        return false;
    }
    if world
        .insert_into_container(target, pod, BODY_CONTAINER)
        .is_err()
    {
        return false;
    }
    if world.get::<InsideCryoPod>(target).is_none() {
        world.entity_mut(target).insert(InsideCryoPod {
            conductance_mod: conductance(),
        });
    }
    // Тело стоит: так спрайт капсулы закрывает его целиком.
    world.stand(target, true);
    update_appearance(world, pod);
    true
}

/// Вынуть тело (`EjectBody`): лежачим выходит сбитый с ног или без сознания.
pub fn eject_body(world: &mut World, pod: Entity) -> Option<Entity> {
    let contained = patient(world, pod)?;
    world.remove_from_container(contained, None).ok()?;
    if world.get::<crate::stun::KnockedDown>(contained).is_some()
        || world.is_incapacitated(contained)
    {
        world.down(contained, true, false);
    } else {
        world.stand(contained, false);
    }
    update_appearance(world, pod);
    Some(contained)
}

/// Вынуть по просьбе игрока (`TryEjectBody`): запертая капсула не открывается.
pub fn try_eject_body(world: &mut World, pod: Entity, user: Entity) {
    if world.get::<CryoPod>(pod).is_some_and(|c| c.locked) {
        let text = loc(world, "cryo-pod-locked", &[]);
        world.popup_entity_for(&text, pod, user, PopupType::Small);
        return;
    }
    if let Some(ejected) = eject_body(world, pod) {
        let text = format!(
            "{} ejected from {} by {}",
            world.entity_name(ejected),
            world.entity_name(pod),
            world.entity_name(user)
        );
        log(world, text);
    }
}

/// Вынуть колбу в руки игроку (`TryEjectBeaker`).
pub fn try_eject_beaker(world: &mut World, pod: Entity, user: Option<Entity>) {
    let Some(slot) = world
        .get::<CryoPod>(pod)
        .map(|c| c.solution_container_name.clone())
    else {
        return;
    };
    crate::item_slots::try_eject_to_hands(world, pod, &slot, user);
}

/// Перелить из колбы в буфер (`TryInject`): только при пациенте и до заполнения буфера.
pub fn try_inject(world: &mut World, pod: Entity, amount: FixedPoint2) {
    if patient(world, pod).is_none() {
        return;
    }
    let Some(beaker) = beaker(world, pod) else {
        return;
    };
    let (Some(from), Some(buffer)) = (
        containers::fits_in_dispenser_solution(world, beaker),
        containers::try_get_solution(world, pod, INJECTION_BUFFER),
    ) else {
        return;
    };
    let Some(available) = containers::solution(world, buffer).map(|s| s.available_volume()) else {
        return;
    };
    if available == FixedPoint2::ZERO {
        return;
    }
    let solution = containers::split_solution(world, from, amount.min(available));
    containers::try_add_solution(world, buffer, &solution);
}

/// Очистить буфер (`ClearInjectionBuffer`).
pub fn clear_injection_buffer(world: &mut World, pod: Entity) {
    if let Some(buffer) = containers::try_get_solution(world, pod, INJECTION_BUFFER) {
        containers::remove_all_solution(world, buffer);
    }
}

/// Колба: вместимость и состав (`GetBeakerInfo`).
fn beaker_info(
    world: &mut World,
    pod: Entity,
) -> (Option<FixedPoint2>, Option<Vec<(ReagentId, FixedPoint2)>>) {
    let Some(soln) =
        beaker(world, pod).and_then(|b| containers::fits_in_dispenser_solution(world, b))
    else {
        return (None, None);
    };
    match containers::solution(world, soln) {
        Some(solution) => (Some(solution.max_volume), Some(solution.contents.clone())),
        None => (None, None),
    }
}

/// Состав буфера (`GetInjectingReagents`).
fn injecting_reagents(world: &mut World, pod: Entity) -> Option<Vec<(ReagentId, FixedPoint2)>> {
    let buffer = containers::try_get_solution(world, pod, INJECTION_BUFFER)?;
    containers::solution(world, buffer).map(|s| s.contents.clone())
}

/// Окно (`UpdateUi`): только если оно у кого-то открыто.
pub fn update_ui(world: &mut World, pod: Entity) {
    let open = world
        .get::<UserInterface>(pod)
        .is_some_and(|ui| !ui.actors(UI_KEY).is_empty());
    let Some(air) = world.get::<CryoPodAir>(pod).map(|a| a.air.clone()) else {
        return;
    };
    if !open {
        return;
    }
    let patient = patient(world, pod);
    let (beaker_capacity, beaker) = beaker_info(world, pod);
    let mut health = crate::health_analyzer::ui_state(world, patient, true);
    health.scan_mode = true;
    let has_damage = patient.is_some_and(|p| world.total_damage(p) > FixedPoint2::ZERO);
    let state = CryoPodUiState {
        gas_mix: gas_mix_entry("Cryo pod".to_owned(), Some(&air)),
        health,
        beaker_capacity,
        beaker,
        injecting: injecting_reagents(world, pod),
        has_damage,
    };
    world.set_ui_state(pod, UI_KEY, &state);
}

/// Ввод из буфера в кровь (`UpdateInjection`).
fn update_injection(world: &mut World, pod: Entity) {
    let Some(patient) = patient(world, pod) else {
        return;
    };
    let Some(buffer) = containers::try_get_solution(world, pod, INJECTION_BUFFER) else {
        return;
    };
    if world
        .get::<crate::bloodstream::Bloodstream>(patient)
        .is_none()
    {
        return;
    }
    let amount = world
        .get::<CryoPod>(pod)
        .map_or(FixedPoint2::ZERO, |c| c.beaker_transfer_amount);
    let solution = containers::split_solution(world, buffer, amount);
    if solution.volume > FixedPoint2::ZERO {
        crate::bloodstream::try_add_to_bloodstream(world, patient, &solution);
        crate::reactive::do_entity_reaction(
            world,
            patient,
            &solution,
            crate::reactive::ReactionMethod::Injection,
        );
    }
}

/// Каждый такт: ввод раз в 2 с и окно раз в секунду у капсул с питанием (`Update`).
pub fn update(world: &mut World) {
    let time = now(world);
    let pods: Vec<Entity> = world
        .query::<(Entity, &CryoPod, &ActiveCryoPod)>()
        .iter(world)
        .map(|(e, _, _)| e)
        .collect();
    for pod in pods {
        let Some(component) = world.get::<CryoPod>(pod).cloned() else {
            continue;
        };
        if time >= component.next_injection_time {
            if let Some(mut c) = world.get_mut::<CryoPod>(pod) {
                c.next_injection_time += Duration::from_secs_f64(component.beaker_transfer_time);
            }
            update_injection(world, pod);
        }
        if time >= component.next_ui_update_time {
            if let Some(mut c) = world.get_mut::<CryoPod>(pod) {
                c.next_ui_update_time += Duration::from_secs_f64(component.ui_update_interval);
            }
            update_ui(world, pod);
        }
    }
}

/// Воздух капсулы и сеть труб порта (`OnCryoPodUpdateAtmosphere`): реакции в своём воздухе,
/// подключённая сеть выравнивается с ним по объёмам.
fn update_atmosphere(world: &mut World, pod: Entity) {
    let Some(port) = world.get::<CryoPod>(pod).map(|c| c.port_name.clone()) else {
        return;
    };
    if world
        .get::<crate::node_container::NodeContainer>(pod)
        .is_none_or(|n| !n.nodes.contains_key(&port))
    {
        return;
    }
    let Some(mut air) = world.get::<CryoPodAir>(pod).map(|a| a.air.clone()) else {
        return;
    };
    let data = crate::atmos::gas_data(world);
    let reactions = crate::atmos::gas_reactions(world);
    let mut exposures = Vec::new();
    crate::atmos::fire::react(&data, &reactions, &mut air, &mut exposures);
    let connected = world
        .get_resource::<crate::node_container::NodeGroups>()
        .and_then(|groups| {
            groups
                .group_of(pod, &port)
                .and_then(|g| groups.groups.get(g))
                .map(|g| g.nodes.len() > 1)
        })
        .unwrap_or(false);
    if connected {
        crate::pipes::with_pipe_air(world, pod, &port, |net| {
            crate::atmos_portables::mix_container_with_pipe_net(&data, &mut air, net)
        });
    }
    if let Some(mut component) = world.get_mut::<CryoPodAir>(pod) {
        component.air = air;
    }
}

/// Наибольшая температура, при которой реагент действует, — наименьшая из условий
/// `TemperatureCondition` его метаболизма (`TryFindMaxTemperatureRequirement` окна).
pub fn max_temperature_requirement(world: &World, reagent: &str) -> Option<f32> {
    use astrocore_data::DataNode;
    let node = world
        .get_resource::<astrocore_prototypes::Prototypes>()?
        .resolved_node("reagent", reagent)?;
    let mut result: Option<f32> = None;
    for (_, stage) in node.get("metabolisms")?.as_map()?.iter() {
        let effects = stage.get("effects").and_then(DataNode::as_seq);
        for effect in effects.into_iter().flatten() {
            let conditions = effect.get("conditions").and_then(DataNode::as_seq);
            for condition in conditions.into_iter().flatten() {
                if condition.type_tag() != Some("TemperatureCondition") {
                    continue;
                }
                let max = crate::entity_effects::number(condition, "max").unwrap_or(f32::INFINITY);
                if max.is_finite() && result.is_none_or(|r| max < r) {
                    result = Some(max);
                }
            }
        }
    }
    result
}

/// Провод замка перерезан или восстановлен (`CryoPodEjectLockWireAction`): вечно запертая
/// капсула не меняется.
pub fn set_wire_lock(world: &mut World, pod: Entity, locked: bool) {
    if let Some(mut component) = world.get_mut::<CryoPod>(pod)
        && !component.perma_locked
    {
        component.locked = locked;
    }
}

fn on_verbs(world: &mut World, pod: Entity, event: &mut GetVerbs) {
    if event.kind != VerbKind::Alternative || !event.can_access || !event.can_interact {
        return;
    }
    if patient(world, pod).is_none() {
        return;
    }
    let user = event.user;
    let text = loc(world, "cryo-pod-verb-noun-occupant", &[]);
    let mut verb = Verb::new(VerbKind::Alternative, text, move |world| {
        try_eject_body(world, pod, user);
    });
    verb.category = Some("verb-categories-eject".into());
    // Наверх, чтобы «вынуть» было действием по Alt-клику.
    verb.priority = 1;
    event.verbs.push(verb);
}

fn on_examined(world: &mut World, pod: Entity, event: &mut Examined) {
    if !event.is_in_details_range {
        return;
    }
    let Some(container) = beaker(world, pod) else {
        return;
    };
    let Some(soln) = containers::fits_in_dispenser_solution(world, container) else {
        return;
    };
    let name = world.entity_name(container);
    event.push_markup(
        loc(world, "cryo-pod-examine", &[("beaker", name.into())]),
        0,
    );
    if containers::solution(world, soln).is_some_and(|s| s.volume == FixedPoint2::ZERO) {
        event.push_markup(loc(world, "cryo-pod-empty-beaker", &[]), 0);
    }
}

fn install_server(world: &mut World) {
    // Взлом запирает капсулу навсегда (`OnEmagged`).
    world.subscribe::<CryoPod, GotEmagged>(|world, pod, event| {
        if !event.kind.contains(EmagType::INTERACTION) {
            return;
        }
        let Some(mut component) = world.get_mut::<CryoPod>(pod) else {
            return;
        };
        if component.perma_locked && component.locked {
            return;
        }
        component.perma_locked = true;
        component.locked = true;
        event.handled = true;
    });
    register_tool_event::<CryoPodPryFinished>(world);
    world.subscribe::<CryoPod, ComponentInit>(|world, pod, _| {
        world.ensure_container(pod, BODY_CONTAINER, ContainerKind::Slot);
    });
    world.subscribe::<CryoPod, MapInit>(|world, pod, _| update_appearance(world, pod));
    world.subscribe::<CryoPod, Examined>(on_examined);
    world.subscribe::<CryoPod, GetVerbs>(on_verbs);
    // Положить тело: 2 с, прерывается движением и уроном.
    world.subscribe::<CryoPod, DragDropTarget>(|world, pod, event| {
        if patient(world, pod).is_some() {
            return;
        }
        let delay = world.get::<CryoPod>(pod).map_or(2.0, |c| c.entry_delay);
        let mut args = DoAfterArgs::new(
            event.user,
            f64::from(delay),
            Some(event.dragged),
            Some(pod),
            Some(pod),
        );
        args.break_on_damage = true;
        args.break_on_move = true;
        args.need_hand = false;
        world.try_start_do_after(args, CryoPodDragFinished);
        event.handled = true;
    });
    world.subscribe::<CryoPod, DoAfterDone<CryoPodDragFinished>>(|world, pod, event| {
        if event.cancelled || event.handled {
            return;
        }
        let Some(target) = event.target else {
            return;
        };
        if insert_body(world, pod, target) {
            let text = format!(
                "{} inserted {} into {}",
                world.entity_name(event.user),
                world.entity_name(target),
                world.entity_name(pod)
            );
            log(world, text);
        }
        event.handled = true;
    });
    // Лежащий внутри своё окно не откроет.
    world.subscribe::<CryoPod, ActivatableUiOpenAttempt>(|world, pod, event| {
        if !event.cancelled && patient(world, pod) == Some(event.user) {
            event.cancelled = true;
        }
    });
    // Запертую капсулу с пациентом вскрывают ломом.
    world.subscribe::<CryoPod, InteractUsing>(|world, pod, event| {
        let Some(component) = world.get::<CryoPod>(pod).cloned() else {
            return;
        };
        if event.handled || !component.locked || patient(world, pod).is_none() {
            return;
        }
        event.handled = world.use_tool(
            event.used,
            event.user,
            Some(pod),
            f64::from(component.pry_delay),
            &[component.unlock_tool_quality.as_str()],
            CryoPodPryFinished,
            0.0,
        );
    });
    world.subscribe::<CryoPod, DoAfterDone<CryoPodPryFinished>>(|world, pod, event| {
        if event.cancelled {
            return;
        }
        if let Some(ejected) = eject_body(world, pod) {
            let text = format!(
                "{} pried out of {} by {}",
                world.entity_name(ejected),
                world.entity_name(pod),
                world.entity_name(event.user)
            );
            log(world, text);
        }
    });
    world.subscribe::<CryoPod, PowerChanged>(|world, pod, event| {
        if event.powered {
            if world.get::<ActiveCryoPod>(pod).is_none() {
                world.entity_mut(pod).insert(ActiveCryoPod);
            }
            let time = now(world);
            if let Some(mut c) = world.get_mut::<CryoPod>(pod) {
                c.next_injection_time = time + Duration::from_secs_f64(c.beaker_transfer_time);
            }
        } else {
            world.entity_mut(pod).remove::<ActiveCryoPod>();
            world.close_ui_for_all(pod, HEALTH_ANALYZER_UI_KEY);
        }
        update_appearance(world, pod);
    });
    world.subscribe::<CryoPod, BoundUiOpened>(|world, pod, _| update_ui(world, pod));
    world.subscribe::<CryoPod, BoundUiMessage<CryoPodSimpleUiMessage>>(|world, pod, event| {
        match event.message {
            CryoPodSimpleUiMessage::EjectPatient => try_eject_body(world, pod, event.actor),
            CryoPodSimpleUiMessage::EjectBeaker => try_eject_beaker(world, pod, Some(event.actor)),
        }
        update_ui(world, pod);
    });
    world.subscribe::<CryoPod, BoundUiMessage<CryoPodInjectUiMessage>>(|world, pod, event| {
        try_inject(world, pod, event.message.quantity);
        update_ui(world, pod);
    });
    world.subscribe::<CryoPod, EntRemovedFromContainer>(|world, pod, event| {
        if &*event.container == BODY_CONTAINER {
            clear_injection_buffer(world, pod);
        }
        update_ui(world, pod);
    });
    world.subscribe::<CryoPod, EntInsertedIntoContainer>(|world, pod, event| {
        if &*event.container == BODY_CONTAINER {
            world.close_ui(pod, UI_KEY, event.entity);
            clear_injection_buffer(world, pod);
        }
        update_ui(world, pod);
    });
    // Воздух капсулы: им дышит и с ним обменивается теплом лежащий внутри.
    world.subscribe::<CryoPodAir, ExposedGetAir>(|world, pod, event| {
        if !event
            .entity
            .is_some_and(|e| world.get::<InsideCryoPod>(e).is_some())
        {
            return;
        }
        event.mixture = world.get::<CryoPodAir>(pod).map(|a| a.air.clone());
        event.handled = true;
    });
    world.subscribe::<CryoPodAir, ExposedAirChanged>(|world, pod, event| {
        if let Some(mut component) = world.get_mut::<CryoPodAir>(pod) {
            component.air = event.mixture.clone();
        }
    });
    world.subscribe::<CryoPod, AtmosDeviceUpdate>(|world, pod, _| update_atmosphere(world, pod));
    // Газоанализатор видит воздух капсулы и долю сети у порта (`OnGasAnalyzed`).
    world.subscribe::<CryoPod, GasAnalyzerScan>(|world, pod, event| {
        let name = world.entity_name(pod);
        event.add(name, world.get::<CryoPodAir>(pod).map(|a| a.air.clone()));
        let Some(port) = world.get::<CryoPod>(pod).map(|c| c.port_name.clone()) else {
            return;
        };
        let volume = crate::pipes::node_volume(world, pod, &port);
        let local = crate::pipes::with_pipe_air(world, pod, &port, |net| net.clone());
        if let Some(mut local) = local.filter(|air| air.volume != 0.0) {
            local.multiply(volume / local.volume);
            local.volume = volume;
            event.add(port, Some(local));
        }
    });
    // Лежащий внутри.
    world.subscribe::<InsideCryoPod, EntGotRemovedFromContainer>(|world, entity, _| {
        world.entity_mut(entity).remove::<InsideCryoPod>();
    });
    world.add_game_systems(Update, update);
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<CryoPod>();
    world.register_data_component::<CryoPodAir>();
    world.register_data_component::<InsideCryoPod>();
    world.register_net_serde::<CryoPod>();
    world.register_net_serde::<InsideCryoPod>();
    world.register_ui_message::<CryoPodSimpleUiMessage>();
    world.register_ui_message::<CryoPodInjectUiMessage>();
    // Класть в капсулу можно только тела (`OnCryoPodCanDropOn`).
    world.subscribe::<CryoPod, CanDropTarget>(|world, _, event| {
        if event.handled {
            return;
        }
        event.can_drop = world.get::<crate::body::Body>(event.dragged).is_some();
        event.handled = true;
    });
    // В капсуле стоят (`HandleDown`) и остывают быстрее (`OnBeforeHeatExchange`).
    world.subscribe::<InsideCryoPod, DownAttempt>(|_, _, event| event.cancelled = true);
    world.subscribe::<InsideCryoPod, BeforeHeatExchange>(|world, entity, event| {
        if let Some(component) = world.get::<InsideCryoPod>(entity) {
            event.heat_transfer_modifier *= component.conductance_mod;
        }
    });
    if side.is_server() {
        install_server(world);
    }
}

#[cfg(test)]
mod tests;
