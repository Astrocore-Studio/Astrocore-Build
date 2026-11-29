//! Гриндер и соковыжималка: в камеру кладут до шести измельчаемых предметов, в слот — мензурку;
//! кнопка окна или автоматический режим (при каждой вставке) запускает работу, если всё в
//! камере можно измельчить (или выжать). Пока машина дрожит и шумит, ничего не вынуть; по
//! концу каждый предмет отдаёт раствор в мензурку — свой раствор при измельчении, сок при
//! выжимании, — и разрушается; стопка перерабатывается столько штук, сколько влезет.
//! Ступка и ручная соковыжималка делают то же с одним предметом за задержку в руках, лишнее
//! проливается. Образец — `SharedReagentGrinderSystem`, `ReagentGrinderSystem` сервера,
//! `ReagentGrinderComponent`, `ActiveReagentGrinderComponent`, `InsideReagentGrinderComponent`,
//! `ExtractableComponent`, `SharedReagentGrinder` (сообщения окна), `HandheldGrinderSystem`,
//! `HandheldGrinderComponent` SS14 @ 2f4a2aad.
//!
//! Как в SS14: амплитуда дрожи — минус 10; автоматический режим запускает машину и при
//! вставке мензурки. Нет пока: смены нагрузки во время работы (`PowerStateSystem`),
//! промышленного гриндера (`MaterialReclaimer`).

use std::time::Duration;

use astrocore_audio::{AudioParams, AudioWorldExt, SoundSpecifier, SoundStream};
use astrocore_ecs::{
    ComponentInit, EventWorldExt, GameTime, GameWorldExt, RegistryWorldExt, Update,
};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::{
    ContainerIsRemovingAttempt, ContainerKind, ContainerWorldExt, EntInsertedIntoContainer,
    EntRemovedFromContainer,
};
use astrocore_net::{AppearanceWorldExt, NetEntities, NetEntity};
use astrocore_ui::{BoundUiMessage, BoundUiOpened, UiWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::do_after::{DoAfterArgs, DoAfterDone, DoAfterWorldExt};
use crate::examine::loc;
use crate::fixed_point::FixedPoint2;
use crate::interaction::InteractUsing;
use crate::popups::{PopupType, PopupWorldExt};
use crate::power::PowerChanged;
use crate::solution::{ReagentId, Solution};
use crate::solution_container::{self as containers, FitsInDispenser, SolutionChanged};
use crate::stack::{Stack, StackWorldExt};

/// Слот мензурки (`BeakerSlotId`).
pub const BEAKER_SLOT: &str = "beakerSlot";
/// Камера (`InputContainerId`).
pub const INPUT_CONTAINER: &str = "inputContainer";
/// Ключ окна (`ReagentGrinderUiKey.Key`).
pub const UI_KEY: &str = "enum.ReagentGrinderUiKey.Key";
/// Ключ вида (`ReagentGrinderVisualState.BeakerAttached`).
pub const BEAKER_ATTACHED: &str = "enum.ReagentGrinderVisualState.BeakerAttached";

/// Программа (`GrinderProgram`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GrinderProgram {
    Grind,
    Juice,
}

/// Автоматический режим (`GrinderAutoMode`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum GrinderAutoMode {
    #[default]
    Off,
    Grind,
    Juice,
}

fn six() -> usize {
    6
}

fn work_time() -> f32 {
    3.5
}

fn one() -> f32 {
    1.0
}

fn click_sound() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Machines/machine_switch.ogg").with_params(AudioParams {
        volume: -2.0,
        ..AudioParams::default()
    })
}

fn grind_sound() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Machines/blender.ogg")
}

fn juice_sound() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Machines/juicer.ogg")
}

/// Гриндер (`ReagentGrinderComponent`). Время — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReagentGrinder {
    #[serde(default = "six")]
    pub storage_max_entities: usize,
    #[serde(default = "work_time")]
    pub work_time: f32,
    #[serde(default = "one")]
    pub work_time_multiplier: f32,
    #[serde(default = "click_sound")]
    pub click_sound: SoundSpecifier,
    #[serde(default = "grind_sound")]
    pub grind_sound: SoundSpecifier,
    #[serde(default = "juice_sound")]
    pub juice_sound: SoundSpecifier,
    #[serde(default)]
    pub auto_mode: GrinderAutoMode,
    #[serde(skip)]
    pub audio_stream: Option<SoundStream>,
    /// Время сервера конца работы.
    #[serde(skip)]
    pub end_time: Option<Duration>,
    #[serde(skip)]
    pub program: Option<GrinderProgram>,
}

/// Работающий гриндер (`ActiveReagentGrinderComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq)]
pub struct ActiveReagentGrinder;

/// Мензурка в гриндере (`InsideReagentGrinderComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq)]
pub struct InsideReagentGrinder;

/// Измельчаемое (`ExtractableComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Extractable {
    #[serde(default)]
    pub juice_solution: Option<Solution>,
    #[serde(default)]
    pub grindable_solution_name: Option<String>,
}

fn four() -> f32 {
    4.0
}

fn finished_popup() -> String {
    "handheld-grinder-default".into()
}

fn mortar_sound() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Items/Culinary/mortar_grinding.ogg").with_params(AudioParams {
        looped: true,
        ..AudioParams::default()
    })
}

fn grind() -> GrinderProgram {
    GrinderProgram::Grind
}

fn solution_name() -> String {
    "solution".into()
}

/// Ступка или ручная соковыжималка (`HandheldGrinderComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandheldGrinder {
    /// С.
    #[serde(default = "four")]
    pub do_after_duration: f32,
    #[serde(default = "finished_popup")]
    pub finished_popup: String,
    #[serde(default = "mortar_sound")]
    pub sound: SoundSpecifier,
    #[serde(default = "grind")]
    pub program: GrinderProgram,
    #[serde(default = "solution_name")]
    pub solution_name: String,
    #[serde(skip)]
    pub audio_stream: Option<SoundStream>,
}

/// Задержка ступки (`HandheldGrinderDoAfterEvent`).
#[derive(Debug, Clone, Copy)]
pub struct HandheldGrinderDoAfter;

/// Состояние окна (по `GrinderMenu.UpdateUi`, которое SS14 читает из компонентов).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReagentGrinderUiState {
    pub active: bool,
    pub powered: bool,
    pub can_grind: bool,
    pub can_juice: bool,
    pub program: Option<GrinderProgram>,
    pub auto_mode: GrinderAutoMode,
    /// Камера: сущность и имя.
    pub chamber: Vec<(NetEntity, String)>,
    /// Мензурка: её раствор (`None` — мензурки нет).
    pub beaker: Option<Vec<(ReagentId, FixedPoint2)>>,
}

/// Переключить автоматический режим (`ReagentGrinderToggleAutoModeMessage`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ReagentGrinderToggleAutoMode;

/// Запустить (`ReagentGrinderStartMessage`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ReagentGrinderStart {
    pub program: GrinderProgram,
}

/// Выгрузить камеру (`ReagentGrinderEjectChamberAllMessage`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ReagentGrinderEjectChamberAll;

/// Вынуть один предмет (`ReagentGrinderEjectChamberContentMessage`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ReagentGrinderEjectChamberContent {
    pub entity_id: NetEntity,
}

fn now(world: &World) -> Duration {
    world.resource::<GameTime>().cur_time()
}

fn chamber(world: &World, grinder: Entity) -> Vec<Entity> {
    world
        .container(grinder, INPUT_CONTAINER)
        .map(|c| c.entities().to_vec())
        .unwrap_or_default()
}

/// Работает ли (`IsActive`): по времени конца, не по метке.
pub fn is_active(world: &World, grinder: Entity) -> bool {
    world
        .get::<ReagentGrinder>(grinder)
        .is_some_and(|g| g.end_time.is_some())
}

/// Раствор предмета для программы (`GetGrinderSolution`): копия.
pub fn grinder_solution(
    world: &mut World,
    item: Entity,
    program: GrinderProgram,
) -> Option<Solution> {
    let extractable = world.get::<Extractable>(item)?.clone();
    match program {
        GrinderProgram::Grind => {
            let name = extractable.grindable_solution_name?;
            containers::solution_named(world, item, &name).map(|(_, s)| s)
        }
        GrinderProgram::Juice => extractable.juice_solution,
    }
}

/// Можно ли измельчить (`CanGrind`).
pub fn can_grind(world: &mut World, item: Entity) -> bool {
    let Some(name) = world
        .get::<Extractable>(item)
        .and_then(|e| e.grindable_solution_name.clone())
    else {
        return false;
    };
    containers::try_get_solution(world, item, &name).is_some()
}

/// Можно ли выжать (`CanJuice`).
pub fn can_juice(world: &World, item: Entity) -> bool {
    world
        .get::<Extractable>(item)
        .is_some_and(|e| e.juice_solution.is_some())
}

fn can_all(world: &mut World, items: &[Entity], program: GrinderProgram) -> bool {
    items.iter().all(|item| match program {
        GrinderProgram::Grind => can_grind(world, *item),
        GrinderProgram::Juice => can_juice(world, *item),
    })
}

/// Обновить окно (`UpdateUi`).
pub fn update_ui(world: &mut World, grinder: Entity) {
    let Some(component) = world.get::<ReagentGrinder>(grinder).cloned() else {
        return;
    };
    let items = chamber(world, grinder);
    let has_input = !items.is_empty();
    let can_grind = has_input && can_all(world, &items, GrinderProgram::Grind);
    let can_juice = has_input && can_all(world, &items, GrinderProgram::Juice);
    let chamber = items
        .iter()
        .filter_map(|e| Some((*world.get::<NetEntity>(*e)?, world.entity_name(*e))))
        .collect();
    let beaker = crate::item_slots::slot_item(world, grinder, BEAKER_SLOT).map(|beaker| {
        containers::fits_in_dispenser_solution(world, beaker)
            .and_then(|soln| containers::solution(world, soln))
            .map(|s| s.contents.clone())
            .unwrap_or_default()
    });
    let state = ReagentGrinderUiState {
        active: component.end_time.is_some(),
        powered: crate::power::is_powered(world, grinder),
        can_grind,
        can_juice,
        program: component.program,
        auto_mode: component.auto_mode,
        chamber,
        beaker,
    };
    world.set_ui_state(grinder, UI_KEY, &state);
}

/// Запустить (`StartGrinder`): машина шумит и дрожит, растворы — в конце.
pub fn start_grinder(world: &mut World, grinder: Entity, program: GrinderProgram) {
    let Some(component) = world.get::<ReagentGrinder>(grinder).cloned() else {
        return;
    };
    if component.end_time.is_some() || !crate::power::is_powered(world, grinder) {
        return;
    }
    let beaker = crate::item_slots::slot_item(world, grinder, BEAKER_SLOT);
    let items = chamber(world, grinder);
    if items.is_empty() || !beaker.is_some_and(|b| world.get::<FitsInDispenser>(b).is_some()) {
        return;
    }
    if !can_all(world, &items, program) {
        return;
    }
    let sound = match program {
        GrinderProgram::Grind => component.grind_sound.clone(),
        GrinderProgram::Juice => component.juice_sound.clone(),
    };
    world.entity_mut(grinder).insert(ActiveReagentGrinder);
    crate::jittering::add_jitter(world, grinder, -10.0, 100.0);
    let end =
        now(world) + Duration::from_secs_f32(component.work_time * component.work_time_multiplier);
    if let Some(mut component) = world.get_mut::<ReagentGrinder>(grinder) {
        component.program = Some(program);
        component.end_time = Some(end);
    }
    update_ui(world, grinder);
    // Чуть выше, если машина быстрее.
    let params = sound.params();
    let sound = sound.with_params(AudioParams {
        pitch: params.pitch / component.work_time_multiplier,
        ..params
    });
    let stream = world.play_entity_stream(&sound, grinder, None);
    if let Some(mut component) = world.get_mut::<ReagentGrinder>(grinder) {
        component.audio_stream = stream;
    }
}

/// Закончить (`FinishGrinding`): предметы превращаются в растворы мензурки.
pub fn finish_grinding(world: &mut World, grinder: Entity) {
    let (program, stream) = {
        let Some(mut component) = world.get_mut::<ReagentGrinder>(grinder) else {
            return;
        };
        let Some(program) = component.program.take() else {
            return;
        };
        // Сначала снять время: иначе удаление из камеры будет отменено.
        component.end_time = None;
        (program, component.audio_stream.take())
    };
    if let Some(stream) = stream {
        world.stop_net_stream(stream);
    }
    world.entity_mut(grinder).remove::<ActiveReagentGrinder>();
    world
        .entity_mut(grinder)
        .remove::<crate::jittering::Jittering>();
    update_ui(world, grinder);
    let Some(beaker_soln) = crate::item_slots::slot_item(world, grinder, BEAKER_SLOT)
        .and_then(|b| containers::fits_in_dispenser_solution(world, b))
    else {
        return;
    };
    for item in chamber(world, grinder) {
        let Some(mut solution) = grinder_solution(world, item, program) else {
            continue;
        };
        let Some(available) =
            containers::solution(world, beaker_soln).map(Solution::available_volume)
        else {
            return;
        };
        if let Some(count) = world.get::<Stack>(item).map(|s| s.count) {
            let total = solution.volume * count;
            if total <= FixedPoint2::ZERO {
                continue;
            }
            // Сколько штук влезет; с допуском на неточность.
            let share = (available / total + FixedPoint2::from_cents(1)).min(FixedPoint2::new(1));
            let fits = (share * count).int();
            if fits <= 0 {
                continue;
            }
            solution.scale_int(fits);
            world.set_stack_count(item, count - fits);
        } else {
            if solution.volume > available {
                continue;
            }
            crate::destructible::destroy_entity(world, item);
        }
        containers::try_add_solution(world, beaker_soln, &solution);
    }
}

fn update(world: &mut World) {
    let time = now(world);
    let done: Vec<Entity> = world
        .query::<(Entity, &ReagentGrinder, &ActiveReagentGrinder)>()
        .iter(world)
        .filter(|(_, g, _)| g.end_time.is_some_and(|end| end <= time))
        .map(|(e, _, _)| e)
        .collect();
    for grinder in done {
        finish_grinding(world, grinder);
    }
}

fn is_grinder_container(id: &str) -> bool {
    id == BEAKER_SLOT || id == INPUT_CONTAINER
}

fn on_interact_using(world: &mut World, grinder: Entity, event: &mut InteractUsing) {
    let held = event.used;
    if world.get::<Extractable>(held).is_none() {
        if world.get::<FitsInDispenser>(held).is_none() {
            let text = loc(
                world,
                "reagent-grinder-component-cannot-put-entity-message",
                &[],
            );
            world.popup_entity_for(&text, grinder, event.user, PopupType::Small);
        }
        return;
    }
    if event.handled {
        return;
    }
    let Some(max) = world
        .get::<ReagentGrinder>(grinder)
        .map(|g| g.storage_max_entities)
    else {
        return;
    };
    if chamber(world, grinder).len() >= max {
        return;
    }
    if world.containing_container(held).is_some()
        && world.remove_from_container(held, None).is_err()
    {
        return;
    }
    if world
        .insert_into_container(held, grinder, INPUT_CONTAINER)
        .is_err()
    {
        return;
    }
    event.handled = true;
}

fn play_click(world: &mut World, grinder: Entity) {
    if let Some(sound) = world
        .get::<ReagentGrinder>(grinder)
        .map(|g| g.click_sound.clone())
    {
        world.play_entity(&sound, grinder, None);
    }
}

/// Можно ли работать ступкой с предметом (`CanGrinderBeUsed`); иначе — причина.
pub fn can_handheld_be_used(
    world: &mut World,
    grinder: Entity,
    item: Entity,
) -> Result<(), String> {
    let Some(program) = world.get::<HandheldGrinder>(grinder).map(|g| g.program) else {
        return Err(String::new());
    };
    let (ok, key) = match program {
        GrinderProgram::Grind => (can_grind(world, item), "handheld-grinder-cannot-grind"),
        GrinderProgram::Juice => (can_juice(world, item), "handheld-grinder-cannot-juice"),
    };
    if ok {
        return Ok(());
    }
    let item = world.entity_arg(item);
    Err(loc(world, key, &[("item", LocArg::from(item))]))
}

fn stop_handheld_sound(world: &mut World, grinder: Entity) {
    if let Some(stream) = world
        .get_mut::<HandheldGrinder>(grinder)
        .and_then(|mut g| g.audio_stream.take())
    {
        world.stop_net_stream(stream);
    }
}

fn on_handheld_interact_using(world: &mut World, grinder: Entity, event: &mut InteractUsing) {
    if event.handled {
        return;
    }
    event.handled = true;
    let item = event.used;
    let user = event.user;
    if let Err(reason) = can_handheld_be_used(world, grinder, item) {
        world.popup_entity_for(&reason, grinder, user, PopupType::Small);
        return;
    }
    let Some(component) = world.get::<HandheldGrinder>(grinder).cloned() else {
        return;
    };
    if grinder_solution(world, item, component.program).is_none()
        || containers::try_get_solution(world, grinder, &component.solution_name).is_none()
    {
        return;
    }
    stop_handheld_sound(world, grinder);
    let stream = world.play_entity_stream(&component.sound, grinder, None);
    if let Some(mut grinder) = world.get_mut::<HandheldGrinder>(grinder) {
        grinder.audio_stream = stream;
    }
    let mut args = DoAfterArgs::new(
        user,
        f64::from(component.do_after_duration),
        Some(grinder),
        Some(item),
        Some(grinder),
    );
    args.need_hand = true;
    args.break_on_damage = true;
    args.break_on_drop_item = true;
    args.break_on_hand_change = true;
    args.break_on_move = true;
    world.try_start_do_after(args, HandheldGrinderDoAfter);
}

fn on_handheld_done(
    world: &mut World,
    grinder: Entity,
    event: &mut DoAfterDone<HandheldGrinderDoAfter>,
) {
    stop_handheld_sound(world, grinder);
    if event.cancelled {
        return;
    }
    let Some(item) = event.used else {
        return;
    };
    let user = event.user;
    if let Err(reason) = can_handheld_be_used(world, grinder, item) {
        world.popup_entity_for(&reason, grinder, user, PopupType::Small);
        return;
    }
    let Some(component) = world.get::<HandheldGrinder>(grinder).cloned() else {
        return;
    };
    let Some(obtained) = grinder_solution(world, item, component.program) else {
        return;
    };
    let Some(soln) = containers::try_get_solution(world, grinder, &component.solution_name) else {
        return;
    };
    let Some(max) = containers::solution(world, soln).map(|s| s.max_volume) else {
        return;
    };
    if let Some(overflow) = containers::try_mix_and_overflow(world, soln, &obtained, max) {
        crate::puddle::try_spill_at_entity(world, grinder, &overflow, true);
    }
    if world.get::<Stack>(item).is_some() {
        world.reduce_stack(item, 1);
    } else {
        crate::destructible::destroy_entity(world, item);
    }
    let name = world.entity_arg(item);
    let text = loc(
        world,
        &component.finished_popup,
        &[("item", LocArg::from(name))],
    );
    world.popup_entity_for(&text, grinder, user, PopupType::Small);
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<ReagentGrinder>();
    world.register_data_component::<Extractable>();
    world.register_data_component::<HandheldGrinder>();
    world.register_ui_message::<ReagentGrinderToggleAutoMode>();
    world.register_ui_message::<ReagentGrinderStart>();
    world.register_ui_message::<ReagentGrinderEjectChamberAll>();
    world.register_ui_message::<ReagentGrinderEjectChamberContent>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<ReagentGrinder, ComponentInit>(|world, grinder, _| {
        world.ensure_container(grinder, INPUT_CONTAINER, ContainerKind::List);
    });
    // Обновить окно, если раствор мензурки поменялся.
    world.subscribe::<InsideReagentGrinder, SolutionChanged>(|world, beaker, _| {
        if let Some(holder) = world.containing_container(beaker) {
            update_ui(world, holder.owner);
        }
    });
    world.subscribe::<ReagentGrinder, ContainerIsRemovingAttempt>(|world, grinder, event| {
        if is_grinder_container(&event.container) && is_active(world, grinder) {
            event.cancelled = true;
        }
    });
    world.subscribe::<ReagentGrinder, EntRemovedFromContainer>(|world, grinder, event| {
        if !is_grinder_container(&event.container) {
            return;
        }
        update_ui(world, grinder);
        if *event.container == *BEAKER_SLOT {
            world
                .entity_mut(event.entity)
                .remove::<InsideReagentGrinder>();
            world.set_appearance(grinder, BEAKER_ATTACHED, false);
        }
    });
    world.subscribe::<ReagentGrinder, EntInsertedIntoContainer>(|world, grinder, event| {
        if !is_grinder_container(&event.container) {
            return;
        }
        update_ui(world, grinder);
        if *event.container == *BEAKER_SLOT {
            world.entity_mut(event.entity).insert(InsideReagentGrinder);
            world.set_appearance(grinder, BEAKER_ATTACHED, true);
        }
        let mode = world.get::<ReagentGrinder>(grinder).map(|g| g.auto_mode);
        let program = match mode {
            Some(GrinderAutoMode::Grind) => GrinderProgram::Grind,
            Some(GrinderAutoMode::Juice) => GrinderProgram::Juice,
            _ => return,
        };
        start_grinder(world, grinder, program);
    });
    world.subscribe::<ReagentGrinder, PowerChanged>(|world, grinder, _| update_ui(world, grinder));
    world.subscribe::<ReagentGrinder, InteractUsing>(on_interact_using);
    world.subscribe::<ReagentGrinder, BoundUiOpened>(|world, grinder, _| update_ui(world, grinder));
    world.subscribe::<ReagentGrinder, BoundUiMessage<ReagentGrinderStart>>(
        |world, grinder, event| {
            let program = event.message.program;
            start_grinder(world, grinder, program);
        },
    );
    world.subscribe::<ReagentGrinder, BoundUiMessage<ReagentGrinderToggleAutoMode>>(
        |world, grinder, _| {
            if let Some(mut component) = world.get_mut::<ReagentGrinder>(grinder) {
                component.auto_mode = match component.auto_mode {
                    GrinderAutoMode::Off => GrinderAutoMode::Grind,
                    GrinderAutoMode::Grind => GrinderAutoMode::Juice,
                    GrinderAutoMode::Juice => GrinderAutoMode::Off,
                };
            }
            update_ui(world, grinder);
        },
    );
    world.subscribe::<ReagentGrinder, BoundUiMessage<ReagentGrinderEjectChamberAll>>(
        |world, grinder, _| {
            let items = chamber(world, grinder);
            if is_active(world, grinder) || items.is_empty() {
                return;
            }
            play_click(world, grinder);
            for item in items {
                let _ = world.remove_from_container(item, None);
            }
        },
    );
    world.subscribe::<ReagentGrinder, BoundUiMessage<ReagentGrinderEjectChamberContent>>(
        |world, grinder, event| {
            if is_active(world, grinder) {
                return;
            }
            let Some(item) = world
                .get_resource::<NetEntities>()
                .and_then(|n| n.entity(event.message.entity_id))
            else {
                return;
            };
            if !chamber(world, grinder).contains(&item) {
                return;
            }
            if world.remove_from_container(item, None).is_ok() {
                play_click(world, grinder);
            }
        },
    );
    world.subscribe::<HandheldGrinder, InteractUsing>(on_handheld_interact_using);
    world.subscribe::<HandheldGrinder, DoAfterDone<HandheldGrinderDoAfter>>(on_handheld_done);
    world.add_game_systems(Update, update);
}

#[cfg(test)]
mod tests;
