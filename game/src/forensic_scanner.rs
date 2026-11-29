//! Сканер криминалиста и тампон. Сканер: щелчок или глагол — снятие следов с задержкой (без
//! касания), в окне — имя и списки отпечатков, волокон, ДНК (у помеченных — и из растворов),
//! следов средств; «очистить», «распечатать» (с перерывом); тампон, поднесённый к сканеру,
//! сверяется с волокнами и отпечатками последнего снятия. Тампон: проба отпечатков с рук (у
//! другого — с задержкой и сообщениями обоим, свои — сразу) или волокон с перчаток, этикетка с
//! именем, проба при осмотре. Образец — `SharedForensicScannerSystem`, `ForensicPadSystem`,
//! `ForensicScannerComponent`, `ForensicPadComponent`, `ForensicScannerMenu`,
//! `ForensicScannerBoundUserInterface` SS14 @ 2f4a2aad.
//!
//! Имена — имена сущностей (`Identity` нет).

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{EventWorldExt, GameTime, RegistryWorldExt};
use astrocore_map::{SpawnWorldExt, TransformWorldExt};
use astrocore_ui::{BoundUiMessage, BoundUiOpened, UiWorldExt, UserInterface};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::do_after::{DoAfterArgs, DoAfterDone, DoAfterWorldExt};
use crate::examine::{Examined, loc};
use crate::forensics::{self, Fiber, Fingerprint, Forensics};
use crate::hands::HandsWorldExt;
use crate::interaction::{AfterInteract, AfterInteractUsing};
use crate::popups::{PopupType, PopupWorldExt};
use crate::tag::TagWorldExt;
use crate::verbs::{GetVerbs, Verb, VerbKind};

/// Окно сканера (`ForensicScannerUiKey.Key`).
pub const FORENSIC_SCANNER_UI_KEY: &str = "enum.ForensicScannerUiKey.Key";
/// Растворы тоже сканируются на ДНК (`DNASolutionScannableTag`).
pub const DNA_SOLUTION_SCANNABLE: &str = "DNASolutionScannable";

fn three() -> f64 {
    3.0
}
fn five() -> f64 {
    5.0
}
fn sound_match() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Machines/Nuke/angry_beep.ogg")
}
fn sound_no_match() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Machines/airlock_deny.ogg")
}
fn sound_print() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Machines/short_print_and_rip.ogg")
}
fn report_paper() -> String {
    "ForensicReportPaper".into()
}

/// Сканер (`ForensicScannerComponent`). Время — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForensicScanner {
    #[serde(default)]
    pub fingerprints: Vec<String>,
    #[serde(default)]
    pub fibers: Vec<String>,
    #[serde(default, rename = "dNAs", alias = "dnas", alias = "DNAs")]
    pub dnas: Vec<String>,
    #[serde(default)]
    pub residues: Vec<String>,
    #[serde(default)]
    pub last_scanned_name: String,
    #[serde(skip)]
    pub print_ready_at: f64,
    #[serde(default = "three")]
    pub scan_delay: f64,
    #[serde(default = "five", deserialize_with = "crate::signal_timer::seconds")]
    pub print_cooldown: f64,
    #[serde(default = "sound_match")]
    pub sound_match: SoundSpecifier,
    #[serde(default = "sound_no_match")]
    pub sound_no_match: SoundSpecifier,
    #[serde(default = "sound_print")]
    pub sound_print: SoundSpecifier,
    #[serde(default = "report_paper", rename = "paperPrototypeID")]
    pub paper_prototype_id: String,
}

/// Тампон (`ForensicPadComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForensicPad {
    #[serde(default = "three", deserialize_with = "crate::signal_timer::seconds")]
    pub scan_delay: f64,
    #[serde(skip)]
    pub used: bool,
    #[serde(skip)]
    pub sample: String,
}

/// Состояние окна: в SS14 окно читает компонент сканера.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ForensicScannerState {
    pub fingerprints: Vec<String>,
    pub fibers: Vec<String>,
    pub dnas: Vec<String>,
    pub residues: Vec<String>,
    pub last_scanned_name: String,
    /// Когда можно печатать, с по часам сервера.
    pub print_ready_at: f64,
}

/// Действия в окне (`ForensicScannerPrintMessage`, `ForensicScannerClearMessage`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ForensicScannerMessage {
    Print,
    Clear,
}

/// Снятие закончилось (`ForensicScannerDoAfterEvent`).
#[derive(Debug, Clone, Copy, Default)]
pub struct ForensicScannerDoAfter;

/// Проба взята (`ForensicPadDoAfterEvent`).
#[derive(Debug, Clone, Default)]
pub struct ForensicPadDoAfter {
    pub sample: String,
}

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

fn name(world: &World, entity: Entity) -> String {
    astrocore_loc::EntityNameWorldExt::entity_name(world, entity)
}

/// Текст списков (`ForensicScannerMenu.Update`, отчёт `OnPrint`).
pub fn report_text(world: &World, state: &ForensicScannerState) -> String {
    let mut text = String::new();
    let sections = [
        (
            "forensic-scanner-interface-fingerprints",
            &state.fingerprints,
        ),
        ("forensic-scanner-interface-fibers", &state.fibers),
        ("forensic-scanner-interface-dnas", &state.dnas),
        ("forensic-scanner-interface-residues", &state.residues),
    ];
    for (index, (key, lines)) in sections.into_iter().enumerate() {
        if index > 0 {
            text.push('\n');
        }
        text.push_str(&loc(world, key, &[]));
        text.push('\n');
        for line in lines {
            text.push_str(line);
            text.push('\n');
        }
    }
    text
}

fn update_ui(world: &mut World, scanner: Entity) {
    let open = world
        .get::<UserInterface>(scanner)
        .is_some_and(|ui| !ui.actors(FORENSIC_SCANNER_UI_KEY).is_empty());
    let Some(component) = world.get::<ForensicScanner>(scanner).cloned() else {
        return;
    };
    if !open {
        return;
    }
    let state = ForensicScannerState {
        fingerprints: component.fingerprints,
        fibers: component.fibers,
        dnas: component.dnas,
        residues: component.residues,
        last_scanned_name: component.last_scanned_name,
        print_ready_at: component.print_ready_at,
    };
    world.set_ui_state(scanner, FORENSIC_SCANNER_UI_KEY, &state);
}

/// Начать снятие (`StartScan`).
pub fn start_scan(world: &mut World, scanner: Entity, user: Entity, target: Entity) {
    let delay = world
        .get::<ForensicScanner>(scanner)
        .map_or(3.0, |s| s.scan_delay);
    let mut args = DoAfterArgs::new(user, delay, Some(target), Some(scanner), Some(scanner));
    args.break_on_move = true;
    args.need_hand = true;
    world.try_start_do_after(args, ForensicScannerDoAfter);
}

fn on_scan_done(
    world: &mut World,
    scanner: Entity,
    event: &mut DoAfterDone<ForensicScannerDoAfter>,
) {
    if event.handled || event.cancelled {
        return;
    }
    let user = event.user;
    if let Some(target) = event.target {
        let traces = world.get::<Forensics>(target).cloned().unwrap_or_default();
        let mut dnas: Vec<String> = traces.dnas.into_iter().collect();
        if world.has_tag(target, DNA_SOLUTION_SCANNABLE) {
            dnas.extend(solutions_dna(world, target));
        }
        let scanned = name(world, target);
        if let Some(mut component) = world.get_mut::<ForensicScanner>(scanner) {
            component.fingerprints = traces.fingerprints.into_iter().collect();
            component.fibers = traces.fibers.into_iter().collect();
            component.dnas = dnas;
            component.residues = traces.residues.into_iter().collect();
            component.last_scanned_name = scanned;
        }
    }
    world.open_ui(scanner, FORENSIC_SCANNER_UI_KEY, user);
    update_ui(world, scanner);
}

/// ДНК всех растворов сущности (`GetSolutionsDNA(uid)`).
fn solutions_dna(world: &mut World, entity: Entity) -> Vec<String> {
    crate::solution_container::enumerate_solutions(world, entity)
        .into_iter()
        .filter_map(|(_, soln)| crate::solution_container::solution(world, soln).cloned())
        .flat_map(|solution| forensics::solution_dna(&solution))
        .collect()
}

/// Тампон к сканеру: совпадение с волокнами, затем с отпечатками (`OnAfterInteractUsing`).
fn compare_pad(world: &mut World, scanner: Entity, user: Entity, pad: Entity) {
    let Some(sample) = world.get::<ForensicPad>(pad).map(|p| p.sample.clone()) else {
        return;
    };
    let Some(component) = world.get::<ForensicScanner>(scanner).cloned() else {
        return;
    };
    let (key, sound) = if component.fibers.contains(&sample) {
        ("forensic-scanner-match-fiber", component.sound_match)
    } else if component.fingerprints.contains(&sample) {
        ("forensic-scanner-match-fingerprint", component.sound_match)
    } else {
        ("forensic-scanner-match-none", component.sound_no_match)
    };
    world.play_entity(&sound, scanner, None);
    let text = loc(world, key, &[]);
    world.popup_entity_for(&text, scanner, user, PopupType::Small);
}

fn print(world: &mut World, scanner: Entity, user: Entity) {
    let Some(component) = world.get::<ForensicScanner>(scanner).cloned() else {
        return;
    };
    if now(world) < component.print_ready_at {
        let text = loc(world, "forensic-scanner-printer-not-ready", &[]);
        world.popup_entity_for(&text, scanner, user, PopupType::Small);
        return;
    }
    let Some(at) = world.coordinates(scanner) else {
        return;
    };
    let Ok(printed) = world.spawn_attached(&component.paper_prototype_id, at) else {
        return;
    };
    world.pickup_or_drop(Some(user), printed);
    let title = loc(
        world,
        "forensic-scanner-report-title",
        &[("entity", component.last_scanned_name.clone().into())],
    );
    if let Some(mut meta) = world.get_mut::<astrocore_ecs::MetaData>(printed) {
        meta.name = Some(title);
    }
    let state = ForensicScannerState {
        fingerprints: component.fingerprints.clone(),
        fibers: component.fibers.clone(),
        dnas: component.dnas.clone(),
        residues: component.residues.clone(),
        last_scanned_name: component.last_scanned_name.clone(),
        print_ready_at: component.print_ready_at,
    };
    let report = report_text(world, &state);
    crate::paper::set_content(world, printed, &report);
    // Разброс 0,25, громче на 3, быстрое затухание, не дальше 4,5.
    let mut params = component.sound_print.params();
    params.variation = Some(0.25);
    params.volume += 3.0;
    params.rolloff_factor = 2.8;
    params.max_distance = 4.5;
    world.play_entity(
        &component.sound_print.clone().with_params(params),
        scanner,
        None,
    );
    let ready = now(world) + component.print_cooldown;
    if let Some(mut stored) = world.get_mut::<ForensicScanner>(scanner) {
        stored.print_ready_at = ready;
    }
    update_ui(world, scanner);
}

/// Как в SS14: «очистить» не трогает следы средств.
fn clear(world: &mut World, scanner: Entity) {
    if let Some(mut component) = world.get_mut::<ForensicScanner>(scanner) {
        component.fingerprints.clear();
        component.fibers.clear();
        component.dnas.clear();
        component.last_scanned_name.clear();
    }
    update_ui(world, scanner);
}

// Тампон (`ForensicPadSystem`).

fn pad_start_scan(
    world: &mut World,
    pad: Entity,
    user: Entity,
    target: Entity,
    sample: String,
    skip_delay: bool,
) {
    let delay = if skip_delay {
        0.0
    } else {
        world.get::<ForensicPad>(pad).map_or(3.0, |p| p.scan_delay)
    };
    let mut args = DoAfterArgs::new(user, delay, Some(target), Some(pad), Some(pad));
    args.need_hand = true;
    args.break_on_move = true;
    world.try_start_do_after(args, ForensicPadDoAfter { sample });
}

fn pad_after_interact(world: &mut World, pad: Entity, event: &mut AfterInteract) {
    let Some(target) = event.target else {
        return;
    };
    if !event.can_reach || world.get::<ForensicScanner>(target).is_some() {
        return;
    }
    event.handled = true;
    let user = event.user;
    if world.get::<ForensicPad>(pad).is_some_and(|p| p.used) {
        let text = loc(world, "forensic-pad-already-used", &[]);
        world.popup_entity_for(&text, target, user, PopupType::Small);
        return;
    }
    let (access, blocker) = forensics::can_access_fingerprint(world, target);
    if !access {
        let text = match blocker {
            Some(item) => loc(
                world,
                "forensic-pad-no-access-due",
                &[("entity", name(world, item).into())],
            ),
            None => loc(world, "forensic-pad-no-access", &[]),
        };
        world.popup_entity_for(&text, target, user, PopupType::Small);
        return;
    }
    if let Some(print) = world
        .get::<Fingerprint>(target)
        .and_then(|f| f.fingerprint.clone())
    {
        let mut skip_delay = true;
        if user != target {
            let user_text = loc(
                world,
                "forensic-pad-start-scan-user",
                &[("target", name(world, target).into())],
            );
            let target_text = loc(
                world,
                "forensic-pad-start-scan-target",
                &[("user", name(world, user).into())],
            );
            skip_delay = false;
            world.popup_entity_for(&user_text, target, user, PopupType::Small);
            world.popup_entity_for(&target_text, target, target, PopupType::Small);
        }
        pad_start_scan(world, pad, user, target, print, skip_delay);
        return;
    }
    if let Some(fiber) = world.get::<Fiber>(target).cloned() {
        let material = loc(world, &fiber.fiber_material, &[]);
        let sample = match fiber.fiber_color.as_deref().filter(|c| !c.is_empty()) {
            Some(color) => loc(
                world,
                "forensic-fibers-colored",
                &[
                    ("color", color.to_owned().into()),
                    ("material", material.into()),
                ],
            ),
            None => loc(world, "forensic-fibers", &[("material", material.into())]),
        };
        pad_start_scan(world, pad, user, target, sample, true);
    }
}

fn pad_done(world: &mut World, pad: Entity, event: &mut DoAfterDone<ForensicPadDoAfter>) {
    if event.handled || event.cancelled {
        return;
    }
    if let Some(target) = event.target {
        let label = name(world, target);
        crate::labels::label(world, pad, Some(&label));
    }
    let sample = event.event.sample.clone();
    if let Some(mut component) = world.get_mut::<ForensicPad>(pad) {
        component.sample = sample;
        component.used = true;
    }
    event.handled = true;
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<ForensicScanner>();
    world.register_data_component::<ForensicPad>();
    world.subscribe::<ForensicPad, Examined>(|world, pad, event| {
        if !event.is_in_details_range {
            return;
        }
        let Some(component) = world.get::<ForensicPad>(pad).cloned() else {
            return;
        };
        let text = if component.used {
            loc(
                world,
                "forensic-pad-sample",
                &[("sample", component.sample.into())],
            )
        } else {
            loc(world, "forensic-pad-unused", &[])
        };
        event.push_markup(text, 0);
    });
    if !side.is_server() {
        return;
    }
    world.register_ui_message::<ForensicScannerMessage>();
    world.subscribe::<ForensicScanner, DoAfterDone<ForensicScannerDoAfter>>(on_scan_done);
    world.subscribe::<ForensicScanner, GetVerbs>(|world, scanner, event| {
        if event.kind != VerbKind::Utility || !event.can_interact || !event.can_access {
            return;
        }
        let (user, target) = (event.user, event.target);
        let mut verb = Verb::new(
            VerbKind::Utility,
            loc(world, "forensic-scanner-verb-text", &[]),
            move |world| start_scan(world, scanner, user, target),
        );
        verb.message = Some(loc(world, "forensic-scanner-verb-message", &[]));
        // Иначе снятие считалось бы касанием.
        verb.do_contact_interaction = Some(false);
        event.verbs.push(verb);
    });
    // Как в SS14: щелчок по цели начинает снятие, не помечая щелчок обработанным.
    world.subscribe::<ForensicScanner, AfterInteract>(|world, scanner, event| {
        let Some(target) = event.target.filter(|_| event.can_reach) else {
            return;
        };
        start_scan(world, scanner, event.user, target);
    });
    world.subscribe::<ForensicScanner, AfterInteractUsing>(|world, scanner, event| {
        if event.handled || !event.can_reach || world.get::<ForensicPad>(event.used).is_none() {
            return;
        }
        compare_pad(world, scanner, event.user, event.used);
    });
    world
        .subscribe::<ForensicScanner, BoundUiOpened>(|world, scanner, _| update_ui(world, scanner));
    world.subscribe::<ForensicScanner, BoundUiMessage<ForensicScannerMessage>>(
        |world, scanner, event| match event.message {
            ForensicScannerMessage::Print => print(world, scanner, event.actor),
            ForensicScannerMessage::Clear => clear(world, scanner),
        },
    );
    world.subscribe::<ForensicPad, AfterInteract>(pad_after_interact);
    world.subscribe::<ForensicPad, DoAfterDone<ForensicPadDoAfter>>(pad_done);
}

#[cfg(test)]
mod tests;
