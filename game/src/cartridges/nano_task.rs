//! NanoTask: задачи в КПК — описание, для кого, сделано ли, важность; добавить, изменить,
//! удалить, распечатать на бумагу (не чаще раза в 5 с, лист — в руки или под ноги) и
//! вставить распечатку обратно в КПК. Образец — `NanoTaskCartridgeSystem`,
//! `NanoTaskCartridgeComponent`, `NanoTaskPrintedComponent`, `NanoTaskItem`,
//! `NanoTaskItemAndId`, `NanoTaskUiState`, `NanoTaskUiMessageEvent` SS14 @ 2f4a2aad.
//!
//! Как в SS14: описание и «для кого» длиннее 30 знаков отклоняются; изменение задачи с
//! неизвестным номером ничего не делает; распечатка уходит в задачи с новым номером.
//! Отличие: время следующей печати не сохраняется в данных.

use std::time::Duration;

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{EventWorldExt, GameTime, LifecycleWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::cartridge_loader::{
    CartridgeMessage, CartridgeRelayed, CartridgeUiReady, update_cartridge_ui_state,
};
use crate::examine::loc;
use crate::hands::HandsWorldExt;
use crate::interaction::InteractUsing;
use astrocore_loc::escape_text;

/// Длина описания и «для кого» (`MaximumStringLength`).
pub const MAXIMUM_STRING_LENGTH: usize = 30;

/// Прототип распечатки.
const PRINTED_PROTOTYPE: &str = "PaperNanoTaskItem";

/// Важность задачи (`NanoTaskPriority`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum NanoTaskPriority {
    High,
    #[default]
    Medium,
    Low,
}

/// Задача без номера (`NanoTaskItem`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NanoTaskItem {
    pub description: String,
    pub task_is_for: String,
    pub is_task_done: bool,
    pub priority: NanoTaskPriority,
}

impl NanoTaskItem {
    /// Не длиннее ли поля предела (`Validate`).
    pub fn validate(&self) -> bool {
        self.description.chars().count() <= MAXIMUM_STRING_LENGTH
            && self.task_is_for.chars().count() <= MAXIMUM_STRING_LENGTH
    }
}

/// Задача с номером (`NanoTaskItemAndId`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NanoTaskItemAndId {
    pub id: i32,
    pub data: NanoTaskItem,
}

fn one() -> i32 {
    1
}

fn print_delay() -> f64 {
    5.0
}

/// Программа NanoTask (`NanoTaskCartridgeComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NanoTaskCartridge {
    #[serde(default)]
    pub tasks: Vec<NanoTaskItemAndId>,
    /// Счётчик номеров задач.
    #[serde(default = "one")]
    pub counter: i32,
    #[serde(skip)]
    pub next_print_allowed_after: Duration,
    /// Перерыв между распечатками, секунды.
    #[serde(
        default = "print_delay",
        deserialize_with = "crate::signal_timer::seconds"
    )]
    pub print_delay: f64,
}

impl Default for NanoTaskCartridge {
    fn default() -> Self {
        Self {
            tasks: Vec::new(),
            counter: 1,
            next_print_allowed_after: Duration::ZERO,
            print_delay: print_delay(),
        }
    }
}

/// Распечатанная задача (`NanoTaskPrintedComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NanoTaskPrinted {
    pub task: Option<NanoTaskItem>,
}

/// Сообщение окна (`NanoTaskUiMessageEvent` с `NanoTaskAddTask`, `NanoTaskUpdateTask`,
/// `NanoTaskDeleteTask`, `NanoTaskPrintTask`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum NanoTaskUiMessage {
    AddTask(NanoTaskItem),
    UpdateTask(NanoTaskItemAndId),
    DeleteTask(i32),
    PrintTask(NanoTaskItem),
}

/// Состояние окна (`NanoTaskUiState`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NanoTaskUiState {
    pub tasks: Vec<NanoTaskItemAndId>,
}

fn update_ui_state(world: &mut World, program: Entity, loader: Entity) {
    let Some(tasks) = world
        .get::<NanoTaskCartridge>(program)
        .map(|c| c.tasks.clone())
    else {
        return;
    };
    update_cartridge_ui_state(world, loader, program, &NanoTaskUiState { tasks });
}

/// Добавить задачу с новым номером.
fn push_task(world: &mut World, program: Entity, item: NanoTaskItem) {
    if let Some(mut comp) = world.get_mut::<NanoTaskCartridge>(program) {
        let id = comp.counter;
        comp.counter += 1;
        comp.tasks.push(NanoTaskItemAndId { id, data: item });
    }
}

/// Текст распечатки (`SetupPrintedTask`).
pub fn printed_text(world: &World, item: &NanoTaskItem) -> String {
    use astrocore_loc::LocArg;
    let priority = match item.priority {
        NanoTaskPriority::High => "nano-task-printed-high-priority",
        NanoTaskPriority::Medium => "nano-task-printed-medium-priority",
        NanoTaskPriority::Low => "nano-task-printed-low-priority",
    };
    [
        loc(
            world,
            "nano-task-printed-description",
            &[("description", LocArg::from(escape_text(&item.description)))],
        ),
        loc(
            world,
            "nano-task-printed-requester",
            &[("requester", LocArg::from(escape_text(&item.task_is_for)))],
        ),
        loc(world, priority, &[]),
    ]
    .join("\n")
}

fn print_task(world: &mut World, program: Entity, actor: Entity, item: NanoTaskItem) {
    let now = world
        .get_resource::<GameTime>()
        .map(GameTime::cur_time)
        .unwrap_or_default();
    {
        let Some(mut comp) = world.get_mut::<NanoTaskCartridge>(program) else {
            return;
        };
        if now < comp.next_print_allowed_after {
            return;
        }
        comp.next_print_allowed_after = now + Duration::from_secs_f64(comp.print_delay.max(0.0));
    }
    let Some(printed) = crate::entity_effects::spawn_next_to(world, PRINTED_PROTOTYPE, actor)
    else {
        return;
    };
    world.pickup_or_drop(Some(actor), printed);
    world.play_entity(
        &SoundSpecifier::path("/Audio/Machines/printer.ogg"),
        program,
        None,
    );
    if world.get::<NanoTaskPrinted>(printed).is_none()
        || world.get::<crate::paper::Paper>(printed).is_none()
    {
        return;
    }
    let text = printed_text(world, &item);
    if let Some(mut comp) = world.get_mut::<NanoTaskPrinted>(printed) {
        comp.task = Some(item);
    }
    crate::paper::set_content(world, printed, &text);
}

fn on_message(world: &mut World, program: Entity, event: &CartridgeMessage<NanoTaskUiMessage>) {
    match &event.message {
        NanoTaskUiMessage::AddTask(item) => {
            if !item.validate() {
                return;
            }
            push_task(world, program, item.clone());
        }
        NanoTaskUiMessage::UpdateTask(task) => {
            if !task.data.validate() {
                return;
            }
            if let Some(mut comp) = world.get_mut::<NanoTaskCartridge>(program)
                && let Some(slot) = comp.tasks.iter_mut().find(|t| t.id == task.id)
            {
                *slot = task.clone();
            }
        }
        NanoTaskUiMessage::DeleteTask(id) => {
            if let Some(mut comp) = world.get_mut::<NanoTaskCartridge>(program) {
                comp.tasks.retain(|t| t.id != *id);
            }
        }
        NanoTaskUiMessage::PrintTask(item) => {
            if !item.validate() {
                return;
            }
            print_task(world, program, event.actor, item.clone());
        }
    }
    update_ui_state(world, program, event.loader);
}

/// Вставить распечатку в КПК (`OnInteractUsing`).
fn on_interact_using(world: &mut World, program: Entity, loader: Entity, args: &mut InteractUsing) {
    let Some(item) = world
        .get::<NanoTaskPrinted>(args.used)
        .and_then(|p| p.task.clone())
    else {
        return;
    };
    push_task(world, program, item);
    args.handled = true;
    world.queue_delete(args.used);
    update_ui_state(world, program, loader);
}

pub(super) fn install(world: &mut World) {
    crate::cartridge_loader::register_cartridge_message::<NanoTaskUiMessage>(world);
    world.subscribe::<NanoTaskCartridge, CartridgeUiReady>(|world, program, event| {
        update_ui_state(world, program, event.loader);
    });
    world.subscribe::<NanoTaskCartridge, CartridgeMessage<NanoTaskUiMessage>>(
        |world, program, event| {
            let event = event.clone();
            on_message(world, program, &event);
        },
    );
    world.subscribe::<NanoTaskCartridge, CartridgeRelayed<InteractUsing>>(
        |world, program, event| {
            let loader = event.loader;
            on_interact_using(world, program, loader, &mut event.args);
        },
    );
}
