//! Криминалистика: отпечатки (16 случайных байт в шестнадцатеричной записи) и ДНК (16 букв
//! ACGT) у тел при появлении, ДНК — и в данных крови; касание руками оставляет на вещи
//! отпечатки (если пальцы не закрыты — перчатки с маской отпечатков) и волокна перчаток;
//! удар тупым, режущим или колющим оружием переносит ДНК цели на оружие; вещи со следами ДНК
//! берут ДНК из своих растворов; чистка (мыло и т. п.) — по щелчку или глаголу, с задержкой:
//! стирает отпечатки, волокна и ДНК (кроме несмываемой), оставляет волокна и следы средства.
//! Образец — `ForensicsSystem`, `FingerprintMaskSystem`, компоненты `Content.Shared/Forensics`
//! (`Forensics`, `Dna`, `Fingerprint`, `Fiber`, `Residue`, `FingerprintMask`,
//! `IgnoresFingerprints`, `CleansForensics`, `DnaSubstanceTrace`) SS14 @ 2f4a2aad.
//!
//! Имена в сообщениях — имена сущностей (`Identity` нет). Нет пока: ДНК на частях тела при разрыве (`GibbedBeforeDeletionEvent`: разрыва тел нет),
//! переноса следов при размачивании (`GotRehydratedEvent`).

use std::collections::BTreeSet;

use astrocore_ecs::{EventWorldExt, LifecycleWorldExt, MapInit, RegistryWorldExt};
use astrocore_net::NetRegistryWorldExt;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::combat::MeleeHit;
use crate::do_after::{DoAfterArgs, DoAfterDone, DoAfterWorldExt};
use crate::examine::loc;
use crate::interaction::{AfterInteract, ContactInteraction};
use crate::inventory::{Inventory, InventoryWorldExt, SlotFlags};
use crate::popups::{PopupType, PopupWorldExt};
use crate::solution::ReagentData;
use crate::solution_container::SolutionChanged;
use crate::verbs::{GetVerbs, Verb, VerbKind};

fn one_and_half() -> f32 {
    1.5
}
fn yes() -> bool {
    true
}
fn twelve() -> f64 {
    12.0
}
fn synthetic() -> String {
    "fibers-synthetic".into()
}
fn unknown_residue() -> String {
    "residue-unknown".into()
}

/// Следы на вещи (`ForensicsComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Forensics {
    #[serde(default)]
    pub fingerprints: BTreeSet<String>,
    #[serde(default)]
    pub fibers: BTreeSet<String>,
    #[serde(default, rename = "dNAs", alias = "dnas", alias = "DNAs")]
    pub dnas: BTreeSet<String>,
    #[serde(default)]
    pub residues: BTreeSet<String>,
    #[serde(default = "one_and_half")]
    pub clean_distance: f32,
    #[serde(default = "yes")]
    pub can_dna_be_cleaned: bool,
}

impl Default for Forensics {
    fn default() -> Self {
        Self {
            fingerprints: BTreeSet::new(),
            fibers: BTreeSet::new(),
            dnas: BTreeSet::new(),
            residues: BTreeSet::new(),
            clean_distance: 1.5,
            can_dna_be_cleaned: true,
        }
    }
}

/// ДНК тела (`DnaComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Dna {
    #[serde(default, rename = "dna", alias = "DNA")]
    pub dna: Option<String>,
}

/// Отпечатки тела (`FingerprintComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Fingerprint {
    #[serde(default)]
    pub fingerprint: Option<String>,
}

/// Волокна вещи (`FiberComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fiber {
    #[serde(default = "synthetic")]
    pub fiber_material: String,
    #[serde(default)]
    pub fiber_color: Option<String>,
}

/// Следы средства чистки (`ResidueComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Residue {
    #[serde(default = "unknown_residue")]
    pub residue_adjective: String,
    #[serde(default)]
    pub residue_color: Option<String>,
}

/// Закрывает отпечатки (перчатки) (`FingerprintMaskComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct FingerprintMask;

/// Отпечатков не берёт (`IgnoresFingerprintsComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct IgnoresFingerprints;

/// Берёт ДНК из своих растворов (`DnaSubstanceTraceComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct DnaSubstanceTrace;

/// Чистит следы (`CleansForensicsComponent`). Время — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleansForensics {
    #[serde(default = "twelve", deserialize_with = "crate::signal_timer::seconds")]
    pub clean_delay: f64,
}

/// ДНК задана (`GenerateDnaEvent`). На теле.
#[derive(Debug, Clone)]
pub struct GenerateDna {
    pub owner: Entity,
    pub dna: String,
}

/// Можно ли оставить отпечатки (`TryAccessFingerprintEvent`). На теле, затем на одежде.
#[derive(Debug, Clone, Copy, Default)]
pub struct TryAccessFingerprint {
    pub cancelled: bool,
    pub blocker: Option<Entity>,
}

/// Чистка закончилась (`CleanForensicsDoAfterEvent`).
#[derive(Debug, Clone, Copy, Default)]
pub struct CleanForensicsDoAfter;

/// Отпечатки тела.
pub fn fingerprint(world: &World, entity: Entity) -> Option<String> {
    world.get::<Fingerprint>(entity)?.fingerprint.clone()
}

/// ДНК тела.
pub fn dna(world: &World, entity: Entity) -> Option<String> {
    world.get::<Dna>(entity)?.dna.clone()
}

/// Случайные отпечатки (`GenerateFingerprint`).
pub fn generate_fingerprint(world: &mut World) -> String {
    let mut random = crate::random::random(world);
    let high = random.next_u64();
    let low = random.next_u64();
    format!("{high:016X}{low:016X}")
}

/// Случайная ДНК (`GenerateDNA`).
pub fn generate_dna(world: &mut World) -> String {
    let mut random = crate::random::random(world);
    (0..16)
        .map(|_| ['A', 'C', 'G', 'T'][(random.next_u64() % 4) as usize])
        .collect()
}

/// Новая ДНК (`RandomizeDNA`).
pub fn randomize_dna(world: &mut World, entity: Entity) {
    if world.get::<Dna>(entity).is_none() {
        return;
    }
    let dna = generate_dna(world);
    if let Some(mut component) = world.get_mut::<Dna>(entity) {
        component.dna = Some(dna.clone());
    }
    world.raise(entity, &mut GenerateDna { owner: entity, dna });
}

/// Новые отпечатки (`RandomizeFingerprint`).
pub fn randomize_fingerprint(world: &mut World, entity: Entity) {
    if world.get::<Fingerprint>(entity).is_none() {
        return;
    }
    let print = generate_fingerprint(world);
    if let Some(mut component) = world.get_mut::<Fingerprint>(entity) {
        component.fingerprint = Some(print);
    }
}

/// ДНК донора на вещь (`TransferDna`).
pub fn transfer_dna(world: &mut World, recipient: Entity, donor: Entity, can_dna_be_cleaned: bool) {
    let Some(dna) = dna(world, donor) else {
        return;
    };
    world.ensure_comp::<Forensics>(recipient);
    if let Some(mut component) = world.get_mut::<Forensics>(recipient) {
        component.dnas.insert(dna);
        component.can_dna_be_cleaned = can_dna_be_cleaned;
    }
}

/// Скопировать следы (`CopyForensicsFrom`).
pub fn copy_forensics_from(world: &mut World, source: Entity, target: Entity) {
    let Some(source) = world.get::<Forensics>(source).cloned() else {
        return;
    };
    world.ensure_comp::<Forensics>(target);
    if let Some(mut component) = world.get_mut::<Forensics>(target) {
        component.dnas.extend(source.dnas);
        component.fibers.extend(source.fibers);
        component.fingerprints.extend(source.fingerprints);
        component.residues.extend(source.residues);
    }
}

/// ДНК в данных реагентов раствора (`GetSolutionsDNA`).
pub fn solution_dna(solution: &crate::solution::Solution) -> Vec<String> {
    solution
        .contents
        .iter()
        .flat_map(|(id, _)| id.data.iter())
        .map(|data| match data {
            ReagentData::Dna { dna } => dna.clone(),
        })
        .collect()
}

/// Не закрыты ли пальцы (`CanAccessFingerprint`): событие на теле, затем на одежде (кроме
/// карманов).
pub fn can_access_fingerprint(world: &mut World, target: Entity) -> (bool, Option<Entity>) {
    let mut event = TryAccessFingerprint::default();
    world.raise(target, &mut event);
    if !event.cancelled && world.get::<Inventory>(target).is_some() {
        let slots: Vec<(String, SlotFlags)> = world
            .get::<Inventory>(target)
            .map(|inventory| {
                inventory
                    .slots
                    .iter()
                    .map(|slot| (slot.name.clone(), slot.slot_flags))
                    .collect()
            })
            .unwrap_or_default();
        for (slot, flags) in slots {
            if !flags.intersects(SlotFlags(!SlotFlags::POCKET.0)) {
                continue;
            }
            if let Some(item) = world.slot_entity(target, &slot) {
                world.raise(item, &mut event);
            }
        }
    }
    (!event.cancelled, event.blocker)
}

/// Строка волокон (`forensic-fibers`, `forensic-fibers-colored`).
fn fiber_text(world: &World, fiber: &Fiber) -> String {
    let material = loc(world, &fiber.fiber_material, &[]);
    match fiber.fiber_color.as_deref().filter(|c| !c.is_empty()) {
        Some(color) => loc(
            world,
            "forensic-fibers-colored",
            &[
                ("color", loc(world, color, &[]).into()),
                ("material", material.into()),
            ],
        ),
        None => loc(world, "forensic-fibers", &[("material", material.into())]),
    }
}

/// Строка следов средства (`forensic-residue`, `forensic-residue-colored`).
fn residue_text(world: &World, residue: &Residue) -> String {
    let adjective = loc(world, &residue.residue_adjective, &[]);
    match residue.residue_color.as_deref().filter(|c| !c.is_empty()) {
        Some(color) => loc(
            world,
            "forensic-residue-colored",
            &[
                ("color", loc(world, color, &[]).into()),
                ("adjective", adjective.into()),
            ],
        ),
        None => loc(
            world,
            "forensic-residue",
            &[("adjective", adjective.into())],
        ),
    }
}

/// Следы касания (`ApplyEvidence`).
fn apply_evidence(world: &mut World, user: Entity, target: Entity) {
    if world.get::<IgnoresFingerprints>(target).is_some() {
        return;
    }
    world.ensure_comp::<Forensics>(target);
    let fiber = world
        .slot_entity(user, "gloves")
        .and_then(|gloves| world.get::<Fiber>(gloves).cloned())
        .filter(|f| !f.fiber_material.is_empty())
        .map(|f| fiber_text(world, &f));
    let print = world
        .get::<Fingerprint>(user)
        .map(|f| f.fingerprint.clone().unwrap_or_default());
    let print = match print {
        Some(print) if can_access_fingerprint(world, user).0 => Some(print),
        _ => None,
    };
    if let Some(mut component) = world.get_mut::<Forensics>(target) {
        if let Some(fiber) = fiber {
            component.fibers.insert(fiber);
        }
        if let Some(print) = print {
            component.fingerprints.insert(print);
        }
    }
}

/// Начать чистку (`TryStartCleaning`).
pub fn try_start_cleaning(
    world: &mut World,
    cleaner: Entity,
    user: Entity,
    target: Entity,
) -> bool {
    let target_name = astrocore_loc::EntityNameWorldExt::entity_name(world, target);
    let cannot = |world: &mut World| {
        let text = loc(
            world,
            "forensics-cleaning-cannot-clean",
            &[("target", target_name.clone().into())],
        );
        world.popup_entity_for(&text, user, user, PopupType::MediumCaution);
        false
    };
    let Some(forensics) = world.get::<Forensics>(target).cloned() else {
        return cannot(world);
    };
    let prints_and_fibers = forensics.fingerprints.len() + forensics.fibers.len();
    let removable_dna = !forensics.dnas.is_empty() && forensics.can_dna_be_cleaned;
    if !removable_dna && prints_and_fibers == 0 {
        return cannot(world);
    }
    let delay = world
        .get::<CleansForensics>(cleaner)
        .map_or(12.0, |c| c.clean_delay);
    let mut args = DoAfterArgs::new(user, delay, Some(target), Some(cleaner), Some(cleaner));
    args.need_hand = true;
    args.break_on_damage = true;
    args.break_on_move = true;
    args.movement_threshold = 0.01;
    args.distance_threshold = Some(forensics.clean_distance);
    world.try_start_do_after(args, CleanForensicsDoAfter);
    let user_name = astrocore_loc::EntityNameWorldExt::entity_name(world, user);
    let user_text = loc(
        world,
        "forensics-cleaning-user",
        &[("target", target_name.clone().into())],
    );
    let others_text = loc(
        world,
        "forensics-cleaning-others",
        &[("user", user_name.into()), ("target", target_name.into())],
    );
    world.popup_entity_split(&user_text, &others_text, user, user, PopupType::Small);
    true
}

/// Чистка закончилась (`OnCleanForensicsDoAfter`): подписка на средстве чистки со следами,
/// как в SS14 (`Entity<ForensicsComponent>`).
fn on_clean_done(world: &mut World, event: &mut DoAfterDone<CleanForensicsDoAfter>) {
    if event.handled || event.cancelled {
        return;
    }
    let Some(target) = event.target else {
        return;
    };
    let used = event.used;
    let fiber = used
        .and_then(|u| world.get::<Fiber>(u).cloned())
        .map(|f| fiber_text(world, &f));
    let residue = used
        .and_then(|u| world.get::<Residue>(u).cloned())
        .map(|r| residue_text(world, &r));
    let Some(mut component) = world.get_mut::<Forensics>(target) else {
        return;
    };
    component.fibers.clear();
    component.fingerprints.clear();
    if component.can_dna_be_cleaned {
        component.dnas.clear();
    }
    // Следы того, что вещь чистили.
    if let Some(fiber) = fiber {
        component.fibers.insert(fiber);
    }
    if let Some(residue) = residue {
        component.residues.insert(residue);
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Forensics>();
    world.register_net_serde::<Forensics>();
    world.register_data_component::<Dna>();
    world.register_net_serde::<Dna>();
    world.register_data_component::<Fingerprint>();
    world.register_net_serde::<Fingerprint>();
    world.register_data_component::<Fiber>();
    world.register_data_component::<Residue>();
    world.register_data_component::<FingerprintMask>();
    world.register_data_component::<IgnoresFingerprints>();
    world.register_data_component::<DnaSubstanceTrace>();
    world.register_data_component::<CleansForensics>();
    if !side.is_server() {
        return;
    }
    // После кровотока: кровь уже налита и получит ДНК событием.
    world.subscribe::<Fingerprint, MapInit>(|world, entity, _| {
        if world
            .get::<Fingerprint>(entity)
            .is_some_and(|f| f.fingerprint.is_none())
        {
            randomize_fingerprint(world, entity);
        }
    });
    world.subscribe::<Dna, MapInit>(|world, entity, _| match dna(world, entity) {
        None => randomize_dna(world, entity),
        // Заданная вручную (клонирование) — сообщить крови.
        Some(dna) => world.raise(entity, &mut GenerateDna { owner: entity, dna }),
    });
    world.subscribe::<crate::hands::Hands, ContactInteraction>(|world, user, event| {
        apply_evidence(world, user, event.other);
    });
    world.subscribe::<FingerprintMask, TryAccessFingerprint>(|_, gloves, event| {
        if event.cancelled {
            return;
        }
        event.blocker = Some(gloves);
        event.cancelled = true;
    });
    world.subscribe::<DnaSubstanceTrace, SolutionChanged>(|world, entity, event| {
        let Some(found) = world
            .get::<crate::solution_container::SolutionComponent>(event.solution)
            .map(|s| solution_dna(&s.solution))
        else {
            return;
        };
        if found.is_empty() {
            return;
        }
        world.ensure_comp::<Forensics>(entity);
        if let Some(mut component) = world.get_mut::<Forensics>(entity) {
            component.dnas.extend(found);
        }
    });
    world.subscribe::<Forensics, MeleeHit>(|world, weapon, event| {
        let positive = |kind: &str| {
            event
                .base_damage
                .types
                .get(kind)
                .is_some_and(|v| *v > crate::fixed_point::FixedPoint2::ZERO)
        };
        if !positive("Blunt") && !positive("Slash") && !positive("Piercing") {
            return;
        }
        let found: Vec<String> = event
            .hit_entities
            .iter()
            .filter_map(|hit| dna(world, *hit))
            .collect();
        if let Some(mut component) = world.get_mut::<Forensics>(weapon) {
            component.dnas.extend(found);
        }
    });
    world.subscribe::<CleansForensics, AfterInteract>(|world, cleaner, event| {
        if event.handled || !event.can_reach {
            return;
        }
        let Some(target) = event.target else {
            return;
        };
        event.handled = try_start_cleaning(world, cleaner, event.user, target);
    });
    world.subscribe::<CleansForensics, GetVerbs>(|world, cleaner, event| {
        if event.kind != VerbKind::Utility || !event.can_interact || !event.can_access {
            return;
        }
        let (user, target) = (event.user, event.target);
        let mut verb = Verb::new(
            VerbKind::Utility,
            loc(world, "forensics-verb-text", &[]),
            move |world| {
                try_start_cleaning(world, cleaner, user, target);
            },
        );
        verb.message = Some(loc(world, "forensics-verb-message", &[]));
        verb.icon = Some("/Textures/Interface/VerbIcons/bubbles.svg.192dpi.png".into());
        // Иначе сама чистка считалась бы касанием.
        verb.do_contact_interaction = Some(false);
        event.verbs.push(verb);
    });
    world.subscribe::<Forensics, DoAfterDone<CleanForensicsDoAfter>>(|world, _, event| {
        on_clean_done(world, event)
    });
}

#[cfg(test)]
mod tests;
