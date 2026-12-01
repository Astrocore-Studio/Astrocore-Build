//! LogProbe: щелчок КПК по считывателю доступа снимает его журнал (новые — сверху) и имя
//! устройства; печать журнала на бумагу (не чаще раза в 5 с) с подписью на этикетке, звуком
//! принтера и журналом администратора. Образец — `LogProbeCartridgeSystem`,
//! `LogProbeCartridgeComponent`, `LogProbeUiState`, `PulledAccessLog`,
//! `LogProbePrintMessage` SS14 @ 2f4a2aad.
//!
//! Как в SS14: без снятого журнала печатать нечего; время в распечатке — до секунды.
//! Отличие: время следующей печати не сохраняется в данных; звук печати слышат все рядом,
//! а не только печатающий.

use std::time::Duration;

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{EventWorldExt, GameTime};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::access::AccessReader;
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::cartridge_loader::{
    CartridgeMessage, CartridgeRelayed, CartridgeUiReady, update_cartridge_ui_state,
};
use crate::examine::loc;
use crate::hands::HandsWorldExt;
use crate::interaction::AfterInteract;
use crate::popups::{PopupType, PopupWorldExt};

/// Запись снятого журнала (`PulledAccessLog`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PulledAccessLog {
    pub time: Duration,
    pub accessor: String,
}

fn sound_scan() -> SoundSpecifier {
    let sound = SoundSpecifier::path("/Audio/Machines/scan_finish.ogg");
    let mut params = sound.params();
    params.variation = Some(0.25);
    sound.with_params(params)
}

fn paper_prototype() -> String {
    "PaperAccessLogs".into()
}

fn print_sound() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Machines/diagnoser_printing.ogg")
}

fn print_cooldown() -> f64 {
    5.0
}

/// Программа LogProbe (`LogProbeCartridgeComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogProbeCartridge {
    #[serde(default)]
    pub entity_name: String,
    #[serde(default)]
    pub pulled_access_logs: Vec<PulledAccessLog>,
    #[serde(default = "sound_scan")]
    pub sound_scan: SoundSpecifier,
    #[serde(default = "paper_prototype")]
    pub paper_prototype: String,
    #[serde(default = "print_sound")]
    pub print_sound: SoundSpecifier,
    /// Перерыв между распечатками, секунды.
    #[serde(
        default = "print_cooldown",
        deserialize_with = "crate::signal_timer::seconds"
    )]
    pub print_cooldown: f64,
    #[serde(skip)]
    pub next_print_allowed: Duration,
}

impl Default for LogProbeCartridge {
    fn default() -> Self {
        Self {
            entity_name: String::new(),
            pulled_access_logs: Vec::new(),
            sound_scan: sound_scan(),
            paper_prototype: paper_prototype(),
            print_sound: print_sound(),
            print_cooldown: print_cooldown(),
            next_print_allowed: Duration::ZERO,
        }
    }
}

/// Состояние окна (`LogProbeUiState`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LogProbeUiState {
    pub entity_name: String,
    pub pulled_logs: Vec<PulledAccessLog>,
}

/// Напечатать журнал (`LogProbePrintMessage`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogProbePrintMessage;

/// Время как `TimeSpan.ToString()`: `[д.]чч:мм:сс`.
pub fn time_span_text(time: Duration) -> String {
    let total = time.as_secs();
    let (days, hours) = (total / 86_400, total / 3600 % 24);
    let rest = format!("{hours:02}:{:02}:{:02}", total / 60 % 60, total % 60);
    if days > 0 {
        format!("{days}.{rest}")
    } else {
        rest
    }
}

fn update_ui_state(world: &mut World, program: Entity, loader: Entity) {
    let Some(comp) = world.get::<LogProbeCartridge>(program) else {
        return;
    };
    let state = LogProbeUiState {
        entity_name: comp.entity_name.clone(),
        pulled_logs: comp.pulled_access_logs.clone(),
    };
    update_cartridge_ui_state(world, loader, program, &state);
}

/// Снять журнал считывателя под щелчком (`AfterInteract`).
fn after_interact(world: &mut World, program: Entity, loader: Entity, args: &AfterInteract) {
    if args.handled || !args.can_reach {
        return;
    }
    let Some(target) = args.target else {
        return;
    };
    let Some(log) = world
        .get::<AccessReader>(target)
        .map(|r| r.access_log.clone())
    else {
        return;
    };
    if let Some(sound) = world
        .get::<LogProbeCartridge>(program)
        .map(|c| c.sound_scan.clone())
    {
        world.play_entity(&sound, target, None);
    }
    let name = world.entity_name(target);
    let text = loc(
        world,
        "log-probe-scan",
        &[("device", LocArg::from(name.clone()))],
    );
    world.popup_cursor(&text, args.user, PopupType::Small);
    if let Some(mut comp) = world.get_mut::<LogProbeCartridge>(program) {
        comp.entity_name = name;
        comp.pulled_access_logs = log
            .into_iter()
            .rev()
            .map(|record| PulledAccessLog {
                time: record.access_time,
                accessor: record.accessor,
            })
            .collect();
    }
    update_ui_state(world, program, loader);
}

/// Текст распечатки.
pub fn printout_text(world: &World, entity_name: &str, logs: &[PulledAccessLog]) -> String {
    let mut text = loc(
        world,
        "log-probe-printout-device",
        &[("name", LocArg::from(entity_name.to_owned()))],
    );
    text.push('\n');
    text.push_str(&loc(world, "log-probe-printout-header", &[]));
    text.push('\n');
    for (index, log) in logs.iter().enumerate() {
        let time = time_span_text(Duration::from_secs(log.time.as_secs()));
        text.push_str(&loc(
            world,
            "log-probe-printout-entry",
            &[
                ("number", LocArg::from(index as i64 + 1)),
                ("time", LocArg::from(time)),
                ("accessor", LocArg::from(log.accessor.clone())),
            ],
        ));
        text.push('\n');
    }
    text
}

/// Напечатать журнал (`PrintLogs`).
fn print_logs(world: &mut World, program: Entity, user: Entity) {
    let now = world
        .get_resource::<GameTime>()
        .map(GameTime::cur_time)
        .unwrap_or_default();
    let Some(comp) = world.get::<LogProbeCartridge>(program).cloned() else {
        return;
    };
    if comp.entity_name.is_empty() || now < comp.next_print_allowed {
        return;
    }
    if let Some(mut comp) = world.get_mut::<LogProbeCartridge>(program) {
        comp.next_print_allowed = now + Duration::from_secs_f64(comp.print_cooldown.max(0.0));
    }
    let Some(paper) = crate::entity_effects::spawn_next_to(world, &comp.paper_prototype, user)
    else {
        return;
    };
    crate::labels::label(world, paper, Some(&comp.entity_name));
    world.play_entity(&comp.print_sound, paper, None);
    world.pickup_or_drop(Some(user), paper);
    let text = printout_text(world, &comp.entity_name, &comp.pulled_access_logs);
    crate::paper::set_content(world, paper, &text);
    let log = format!(
        "{} printed out LogProbe logs ({}) of {}",
        world.entity_name(user),
        world.entity_name(paper),
        comp.entity_name
    );
    add_admin_log(world, LogType::EntitySpawn, LogImpact::Low, &log, &[], &[]);
}

pub(super) fn install(world: &mut World) {
    crate::cartridge_loader::register_cartridge_message::<LogProbePrintMessage>(world);
    world.subscribe::<LogProbeCartridge, CartridgeUiReady>(|world, program, event| {
        update_ui_state(world, program, event.loader);
    });
    world.subscribe::<LogProbeCartridge, CartridgeRelayed<AfterInteract>>(
        |world, program, event| {
            let (loader, args) = (event.loader, event.args);
            after_interact(world, program, loader, &args);
        },
    );
    world.subscribe::<LogProbeCartridge, CartridgeMessage<LogProbePrintMessage>>(
        |world, program, event| {
            let actor = event.actor;
            print_logs(world, program, actor);
        },
    );
}
