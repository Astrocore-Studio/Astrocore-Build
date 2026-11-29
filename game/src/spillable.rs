//! Разливаемые ёмкости: глагол «вылить» в руках (сразу или с задержкой), брызги на цели удара
//! ёмкостью, разлив брызгами при приземлении после броска; одежда с раствором выливает его на
//! надевшего и закрывает раствор, пока надета. Образец — `SpillableComponent`,
//! `SharedPuddleSystem.Spillable`, `PuddleSystem.Spillable`, `SpillWhenWornComponent`,
//! `SpillWhenWornSystem` SS14 @ 2f4a2aad.
//!
//! Как в SS14: событие переполнения поднимается на сущности раствора, а не на ёмкости, так что
//! разлива при переполнении нет; конец задержки выливает раствор слива (`drainable`), а не
//! раствор разлива. Нет пока: запрета бросать пацифистам (пацифизма ещё нет).

use std::fmt::Write as _;

use astrocore_ecs::{EventWorldExt, RegistryWorldExt};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::TransformWorldExt;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::combat::{MeleeHit, MeleeWeapon};
use crate::do_after::{DoAfterArgs, DoAfterDone, DoAfterWorldExt};
use crate::examine::{Examined, loc};
use crate::fixed_point::FixedPoint2;
use crate::inventory::{Equipped, Unequipped};
use crate::popups::{PopupType, PopupWorldExt};
use crate::reactive::{ReactionMethod, Reactive};
use crate::solution::Solution;
use crate::solution_container::{self as containers, SolutionAccessAttempt};
use crate::throwing::Land;
use crate::verbs::{GetVerbs, Verb, VerbKind};

/// Доля вместимости, выплёскиваемая ударом (`MeleeHitTransferProportion`).
pub const MELEE_HIT_TRANSFER_PROPORTION: FixedPoint2 = FixedPoint2::from_cents(25);

fn puddle_solution() -> String {
    "puddle".into()
}

fn yes() -> bool {
    true
}

fn max_melee_spill() -> FixedPoint2 {
    FixedPoint2::new(20)
}

fn default_solution() -> String {
    "default".into()
}

/// Разливаемое (`SpillableComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Spillable {
    #[serde(default = "puddle_solution", rename = "solution")]
    pub solution_name: String,
    /// Задержка глагола, с; без неё — сразу.
    #[serde(default)]
    pub spill_delay: Option<f32>,
    #[serde(default = "yes")]
    pub can_spill_from_hand: bool,
    #[serde(default = "max_melee_spill")]
    pub max_melee_spill_amount: FixedPoint2,
    #[serde(default = "yes")]
    pub spill_when_thrown: bool,
    /// Перелитое ударом отменяет сам удар.
    #[serde(default = "yes")]
    pub prevent_melee: bool,
}

/// Выливается на надевшего (`SpillWhenWornComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpillWhenWorn {
    #[serde(default = "default_solution")]
    pub solution: String,
    #[serde(default)]
    pub is_worn: bool,
}

/// Конец задержки «вылить» (`SpillDoAfterEvent`).
#[derive(Debug, Clone, Copy)]
pub struct SpillDoAfter;

/// Раствор для журнала (`ToPrettyString(Solution)`).
pub fn pretty(solution: &Solution) -> String {
    let mut text = String::from("[");
    for (index, (id, quantity)) in solution.contents.iter().enumerate() {
        if index > 0 {
            text.push_str(", ");
        }
        let _ = write!(text, "{}: {}u", id.prototype, quantity);
    }
    text.push(']');
    text
}

/// Вылить весь раствор у ёмкости.
fn spill_all(world: &mut World, entity: Entity, soln: Entity) {
    let volume = containers::solution(world, soln).map_or(FixedPoint2::ZERO, |s| s.volume);
    let spilled = containers::split_solution(world, soln, volume);
    let Some(at) = world.map_coordinates(entity) else {
        return;
    };
    crate::puddle::try_spill_at(world, at, &spilled, true);
}

/// Шприц без забора переключается на забор после выливания.
fn switch_injector_to_draw(world: &mut World, entity: Entity, user: Entity) {
    use crate::injector::{Injector, InjectorBehavior};
    let Some(active) = crate::injector::active_mode(world, entity) else {
        return;
    };
    if matches!(
        active.behavior,
        InjectorBehavior::Draw | InjectorBehavior::Dynamic
    ) {
        return;
    }
    let allowed = world
        .get::<Injector>(entity)
        .map(|i| i.allowed_modes.clone())
        .unwrap_or_default();
    for id in allowed {
        let Some(mode) = crate::injector::mode(world, &id) else {
            continue;
        };
        if matches!(
            mode.behavior,
            InjectorBehavior::Draw | InjectorBehavior::Dynamic
        ) {
            crate::injector::set_mode(world, entity, user, &id, true);
            break;
        }
    }
}

fn add_spill_verb(world: &mut World, entity: Entity, event: &mut GetVerbs) {
    if event.kind != VerbKind::Other
        || !event.can_access
        || !event.can_interact
        || world.get::<crate::hands::Hands>(event.user).is_none()
    {
        return;
    }
    let Some(spillable) = world.get::<Spillable>(entity).cloned() else {
        return;
    };
    if !spillable.can_spill_from_hand {
        return;
    }
    let Some((soln, solution)) =
        containers::solution_named(world, event.target, &spillable.solution_name)
    else {
        return;
    };
    if crate::openable::closed(world, event.target) {
        return;
    }
    if solution.volume == FixedPoint2::ZERO {
        return;
    }
    let text = loc(world, "spill-target-verb-get-data-text", &[]);
    let target = event.target;
    let user = event.user;
    let mut verb = match spillable.spill_delay {
        None => Verb::new(VerbKind::Other, text, move |world| {
            spill_all(world, target, soln);
            switch_injector_to_draw(world, entity, user);
        }),
        Some(delay) => Verb::new(VerbKind::Other, text, move |world| {
            let mut args =
                DoAfterArgs::new(user, f64::from(delay), Some(entity), None, Some(entity));
            args.break_on_damage = true;
            args.break_on_move = true;
            args.need_hand = true;
            world.try_start_do_after(args, SpillDoAfter);
        }),
    };
    verb.do_contact_interaction = Some(true);
    event.verbs.push(verb);
}

fn splash_on_melee_hit(world: &mut World, entity: Entity, event: &mut MeleeHit) {
    if event.handled {
        return;
    }
    let Some(spillable) = world.get::<Spillable>(entity).cloned() else {
        return;
    };
    let Some(soln) = containers::drainable_solution(world, entity) else {
        return;
    };
    let Some(solution) = containers::solution(world, soln).cloned() else {
        return;
    };
    let mut total_split =
        (solution.max_volume * MELEE_HIT_TRANSFER_PROPORTION).min(solution.volume);
    if let Some(transfer) = world.get::<crate::solution_transfer::SolutionTransfer>(entity) {
        total_split = transfer.transfer_amount.min(solution.volume);
    }
    // Чтобы не выливать на человека сразу сотню единиц.
    total_split = total_split.min(spillable.max_melee_spill_amount);
    if total_split == FixedPoint2::ZERO {
        return;
    }
    event.handled = spillable.prevent_melee;
    let reactive: Vec<Entity> = event
        .hit_entities
        .iter()
        .copied()
        .filter(|hit| world.get::<Reactive>(*hit).is_some())
        .collect();
    let hit_count = reactive.len() as i32;
    let user = event.user;
    for hit in reactive {
        let amount = total_split / FixedPoint2::new(hit_count);
        let split = containers::split_solution(world, soln, amount);
        let text = format!(
            "{} splashed {} from {} onto {}",
            world.entity_name(user),
            pretty(&split),
            world.entity_name(entity),
            world.entity_name(hit)
        );
        add_admin_log(world, LogType::MeleeHit, LogImpact::Medium, &text, &[], &[]);
        crate::reactive::do_entity_reaction(world, hit, &split, ReactionMethod::Touch);
        let spillable_name = world.entity_arg(entity);
        let target_name = world.entity_arg(hit);
        let attacker_name = world.entity_arg(user);
        let to_attacker = loc(
            world,
            "spill-melee-hit-attacker",
            &[
                ("amount", LocArg::from(amount.to_string())),
                ("spillable", LocArg::from(spillable_name.clone())),
                ("target", LocArg::from(target_name.clone())),
            ],
        );
        world.popup_entity_for(&to_attacker, hit, user, PopupType::Small);
        let to_others = loc(
            world,
            "spill-melee-hit-others",
            &[
                ("attacker", LocArg::from(attacker_name)),
                ("spillable", LocArg::from(spillable_name)),
                ("target", LocArg::from(target_name)),
            ],
        );
        world.popup_entity_split("", &to_others, hit, user, PopupType::SmallCaution);
    }
}

fn spill_on_land(world: &mut World, entity: Entity, event: &mut Land) {
    let Some(spillable) = world.get::<Spillable>(entity).cloned() else {
        return;
    };
    if !spillable.spill_when_thrown || crate::openable::closed(world, entity) {
        return;
    }
    let Some(soln) = containers::try_get_solution(world, entity, &spillable.solution_name) else {
        return;
    };
    let Some(at) = world.map_coordinates(entity) else {
        return;
    };
    let Some(mut solution) = containers::solution(world, soln).cloned() else {
        return;
    };
    if solution.volume == FixedPoint2::ZERO {
        return;
    }
    let volume = solution.volume;
    containers::split_solution(world, soln, volume);
    let spilled =
        crate::puddle::try_splash_spill_at(world, entity, at, &mut solution, true, event.user)
            .is_some();
    if spilled && event.user.is_some() {
        // Как в SS14: в журнал попадает уже опустевший раствор.
        let text = format!(
            "{} spilled a solution {} on landing",
            world.entity_name(entity),
            pretty(&solution)
        );
        add_admin_log(world, LogType::Landed, LogImpact::Low, &text, &[], &[]);
    }
}

fn on_do_after(world: &mut World, entity: Entity, event: &mut DoAfterDone<SpillDoAfter>) {
    if event.cancelled || event.target.is_none() {
        return;
    }
    // Раствор мог уйти раньше.
    let Some(soln) = containers::drainable_solution(world, entity) else {
        return;
    };
    if containers::solution(world, soln).is_none_or(|s| s.volume == FixedPoint2::ZERO) {
        return;
    }
    spill_all(world, entity, soln);
}

fn on_got_equipped(world: &mut World, entity: Entity, event: &mut Equipped) {
    let Some(name) = world
        .get::<SpillWhenWorn>(entity)
        .map(|s| s.solution.clone())
    else {
        return;
    };
    if let Some((soln, solution)) = containers::solution_named(world, entity, &name)
        && solution.volume > FixedPoint2::ZERO
        && let Some(at) = world.map_coordinates(event.wearer)
    {
        // Всё — на надевшего.
        let mut drained = containers::split_solution(world, soln, solution.volume);
        crate::puddle::try_splash_spill_at(world, entity, at, &mut drained, true, None);
    }
    // После слива, иначе он закрыл бы сам себя.
    if let Some(mut worn) = world.get_mut::<SpillWhenWorn>(entity) {
        worn.is_worn = true;
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Spillable>();
    world.register_data_component::<SpillWhenWorn>();
    world.subscribe::<SpillWhenWorn, SolutionAccessAttempt>(|world, entity, event| {
        let Some(worn) = world.get::<SpillWhenWorn>(entity) else {
            return;
        };
        if worn.is_worn && worn.solution == event.solution_name {
            event.cancelled = true;
        }
    });
    if !side.is_server() {
        return;
    }
    world.subscribe::<Spillable, Examined>(|world, entity, event| {
        let text = loc(world, "spill-examine-is-spillable", &[]);
        event.push_markup(text, 0);
        if world.get::<MeleeWeapon>(entity).is_some() {
            let text = loc(world, "spill-examine-spillable-weapon", &[]);
            event.push_markup(text, 0);
        }
    });
    world.subscribe::<Spillable, GetVerbs>(add_spill_verb);
    // После закрытых ёмкостей: закрытым не брызгают.
    world.subscribe::<Spillable, MeleeHit>(splash_on_melee_hit);
    world.subscribe::<Spillable, Land>(spill_on_land);
    world.subscribe::<Spillable, DoAfterDone<SpillDoAfter>>(on_do_after);
    world.subscribe::<SpillWhenWorn, Equipped>(on_got_equipped);
    world.subscribe::<SpillWhenWorn, Unequipped>(|world, entity, _| {
        if let Some(mut worn) = world.get_mut::<SpillWhenWorn>(entity) {
            worn.is_worn = false;
        }
    });
}

#[cfg(test)]
mod tests;
