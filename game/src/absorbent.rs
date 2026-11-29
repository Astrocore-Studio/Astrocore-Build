//! Швабры, тряпки и пылесосы: щелчок по луже меняет впитывающее (воду) из своего раствора на
//! грязь из лужи (или просто втягивает лужу, если впитывающее не нужно); щелчок по ёмкости
//! сливает грязь и набирает воду; пауза использования и выпад к цели. Образец —
//! `AbsorbentComponent`, `SharedAbsorbentSystem`, `AbsorbentSystem` SS14 @ 2f4a2aad.
//!
//! Как в SS14: при обмене с лужей растворы делятся напрямую, а пылесос (без впитывающего)
//! втягивает из лужи, не обновляя её вид, пока лужа не опустеет. Нет пока: полосы состава в
//! строке предмета на клиенте (`Progress`).

use astrocore_audio::{AudioParams, AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{EventWorldExt, LifecycleWorldExt, RegistryWorldExt};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::{MapWorldExt, SpawnWorldExt, TransformWorldExt};
use astrocore_math::Angle;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::examine::loc;
use crate::fixed_point::FixedPoint2;
use crate::interaction::{AfterInteract, UserActivateInWorld};
use crate::popups::{PopupType, PopupWorldExt};
use crate::puddle::{Puddle, absorbent_reagents};
use crate::solution::Solution;
use crate::solution_container::{self as containers, SolutionComponent};
use crate::use_delay::{DEFAULT_ID, is_delayed, try_reset_delay};

fn absorbed() -> String {
    "absorbed".into()
}

fn pickup_amount() -> FixedPoint2 {
    FixedPoint2::new(120)
}

fn mopped_effect() -> String {
    "PuddleSparkle".into()
}

fn pickup_sound() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Effects/Fluids/watersplash.ogg").with_params(AudioParams {
        variation: Some(0.05),
        ..AudioParams::default()
    })
}

/// Звук переливания по умолчанию (`AbsorbentComponent.DefaultTransferSound`).
pub fn default_transfer_sound() -> SoundSpecifier {
    transfer_sound()
}

fn transfer_sound() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Effects/Fluids/slosh.ogg").with_params(AudioParams {
        variation: Some(0.05),
        volume: -3.0,
        ..AudioParams::default()
    })
}

fn yes() -> bool {
    true
}

/// Впитывающее (`AbsorbentComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Absorbent {
    #[serde(default = "absorbed")]
    pub solution_name: String,
    /// Сколько за раз.
    #[serde(default = "pickup_amount")]
    pub pickup_amount: FixedPoint2,
    #[serde(default = "mopped_effect")]
    pub mopped_effect: String,
    #[serde(default = "pickup_sound")]
    pub pickup_sound: SoundSpecifier,
    #[serde(default = "transfer_sound")]
    pub transfer_sound: SoundSpecifier,
    /// Менять впитывающее на грязь; иначе просто втягивать.
    #[serde(default = "yes")]
    pub use_absorber_solution: bool,
}

/// Изменить раствор без проведения (как прямые операции над `Solution` в SS14).
fn raw<R>(world: &mut World, soln: Entity, change: impl FnOnce(&mut Solution) -> R) -> Option<R> {
    let mut component = world.get_mut::<SolutionComponent>(soln)?;
    Some(change(&mut component.solution))
}

fn solution_of(world: &World, soln: Entity) -> Solution {
    containers::solution(world, soln)
        .cloned()
        .unwrap_or_default()
}

fn absorbent_ids(world: &mut World, solution: &Solution) -> Vec<String> {
    let catalog = crate::solution::reagents(world);
    absorbent_reagents(&catalog, solution)
}

fn total(solution: &Solution, ids: &[String]) -> FixedPoint2 {
    ids.iter().fold(FixedPoint2::ZERO, |sum, id| {
        sum + solution.prototype_quantity(id)
    })
}

fn refs(ids: &[String]) -> Vec<&str> {
    ids.iter().map(String::as_str).collect()
}

fn popup(world: &mut World, key: &str, arg: (&str, Entity), on: Entity, user: Entity) {
    let name = world.entity_arg(arg.1);
    let text = loc(world, key, &[(arg.0, LocArg::from(name))]);
    world.popup_entity_for(&text, on, user, PopupType::Small);
}

/// Вымыть цель (`Mop`).
pub fn mop(world: &mut World, absorber: Entity, user: Entity, target: Entity) {
    let Some(component) = world.get::<Absorbent>(absorber).cloned() else {
        return;
    };
    let Some(absorber_soln) =
        containers::try_get_solution(world, absorber, &component.solution_name)
    else {
        return;
    };
    if world.get::<crate::use_delay::UseDelay>(absorber).is_some()
        && is_delayed(world, absorber, DEFAULT_ID)
    {
        return;
    }
    // Лужа; без впитывающего доливать нечего.
    if try_puddle_interact(world, absorber, &component, absorber_soln, user, target)
        || !component.use_absorber_solution
    {
        return;
    }
    try_refillable_interact(world, absorber, &component, absorber_soln, user, target);
}

/// С ёмкостью (`TryRefillableInteract`).
fn try_refillable_interact(
    world: &mut World,
    absorber: Entity,
    component: &Absorbent,
    absorber_soln: Entity,
    user: Entity,
    target: Entity,
) -> bool {
    if world
        .get::<containers::RefillableSolution>(target)
        .is_none()
    {
        return false;
    }
    let Some(refillable_soln) = containers::refillable_solution(world, target) else {
        return false;
    };
    let done = if solution_of(world, refillable_soln).volume <= FixedPoint2::ZERO {
        // Пустая ёмкость: только слить в неё.
        transfer_to_refillable(
            world,
            absorber,
            component,
            absorber_soln,
            refillable_soln,
            user,
            target,
        )
    } else {
        two_way_transfer(
            world,
            absorber,
            component,
            absorber_soln,
            refillable_soln,
            user,
            target,
        )
    };
    if !done {
        return false;
    }
    world.play_entity(&component.transfer_sound, target, None);
    try_reset_delay(world, absorber, false, DEFAULT_ID);
    true
}

/// Слить в пустую ёмкость (`TryTransferFromAbsorbentToRefillable`).
fn transfer_to_refillable(
    world: &mut World,
    absorber: Entity,
    component: &Absorbent,
    absorber_soln: Entity,
    refillable_soln: Entity,
    user: Entity,
    target: Entity,
) -> bool {
    let absorber_solution = solution_of(world, absorber_soln);
    if absorber_solution.volume <= FixedPoint2::ZERO {
        popup(
            world,
            "mopping-system-target-container-empty",
            ("target", target),
            user,
            user,
        );
        return false;
    }
    let available = solution_of(world, refillable_soln).available_volume();
    let amount = if component.pickup_amount < available {
        component.pickup_amount
    } else {
        available
    };
    if amount <= FixedPoint2::ZERO {
        popup(
            world,
            "mopping-system-full",
            ("used", absorber),
            absorber,
            user,
        );
        return false;
    }
    // Сначала грязь.
    let ids = absorbent_ids(world, &absorber_solution);
    let contaminants =
        containers::split_solution_without(world, absorber_soln, amount, &refs(&ids));
    let added = if contaminants.volume > FixedPoint2::ZERO {
        contaminants
    } else {
        containers::split_solution(world, absorber_soln, amount)
    };
    containers::try_add_solution(world, refillable_soln, &added);
    true
}

/// Грязь — в ёмкость, вода — из неё (`TryTwoWayAbsorbentRefillableTransfer`).
fn two_way_transfer(
    world: &mut World,
    absorber: Entity,
    component: &Absorbent,
    absorber_soln: Entity,
    refillable_soln: Entity,
    user: Entity,
    target: Entity,
) -> bool {
    let ids = absorbent_ids(world, &solution_of(world, absorber_soln));
    let mut contaminants = containers::split_solution_without(
        world,
        absorber_soln,
        component.pickup_amount,
        &refs(&ids),
    );
    let absorber_available = solution_of(world, absorber_soln).available_volume();
    if contaminants.volume == FixedPoint2::ZERO && absorber_available == FixedPoint2::ZERO {
        // Нечего отдать и некуда взять.
        popup(
            world,
            "mopping-system-puddle-space",
            ("used", absorber),
            user,
            user,
        );
        return false;
    }
    let water_pulled = if component.pickup_amount < absorber_available {
        component.pickup_amount
    } else {
        absorber_available
    };
    let refill_ids = absorbent_ids(world, &solution_of(world, refillable_soln));
    let water = raw(world, refillable_soln, |s| {
        s.split_with_only(water_pulled, &refs(&refill_ids))
    })
    .unwrap_or_default();
    containers::update_chemicals(world, refillable_soln, true);
    if water.volume == FixedPoint2::ZERO && contaminants.volume == FixedPoint2::ZERO {
        popup(
            world,
            "mopping-system-target-container-empty-water",
            ("target", target),
            user,
            user,
        );
        return false;
    }
    let mut any = false;
    if water.volume > FixedPoint2::ZERO {
        containers::try_add_solution(world, absorber_soln, &water);
        any = true;
    }
    if contaminants.volume <= FixedPoint2::ZERO {
        return any;
    }
    let refill_available = solution_of(world, refillable_soln).available_volume();
    if refill_available <= FixedPoint2::ZERO {
        popup(world, "mopping-system-full", ("used", target), user, user);
    } else {
        let fitting = contaminants.split(refill_available);
        containers::try_add_solution(world, refillable_soln, &fitting);
        any = true;
    }
    // Что не влезло — обратно в швабру.
    containers::try_add_solution(world, absorber_soln, &contaminants);
    any
}

/// С лужей (`TryPuddleInteract`).
fn try_puddle_interact(
    world: &mut World,
    absorber: Entity,
    component: &Absorbent,
    absorber_soln: Entity,
    user: Entity,
    target: Entity,
) -> bool {
    let Some(puddle_name) = world.get::<Puddle>(target).map(|p| p.solution_name.clone()) else {
        return false;
    };
    let Some(puddle_soln) = containers::try_get_solution(world, target, &puddle_name) else {
        return false;
    };
    let puddle_solution = solution_of(world, puddle_soln);
    if puddle_solution.volume <= FixedPoint2::ZERO {
        return false;
    }
    let mut removed = false;
    let puddle_split = if component.use_absorber_solution {
        // Испаряемое впитывающее шваброй с впитывающим не моют.
        let puddle_ids = absorbent_ids(world, &puddle_solution);
        if total(&puddle_solution, &puddle_ids) == puddle_solution.volume {
            popup(
                world,
                "mopping-system-puddle-already-mopped",
                ("target", target),
                target,
                user,
            );
            return true;
        }
        let absorber_solution = solution_of(world, absorber_soln);
        let absorber_ids = absorbent_ids(world, &absorber_solution);
        let available = total(&absorber_solution, &absorber_ids);
        if available == FixedPoint2::ZERO {
            popup(
                world,
                "mopping-system-no-water",
                ("used", absorber),
                absorber,
                user,
            );
            return true;
        }
        let amount = if available > component.pickup_amount {
            component.pickup_amount
        } else {
            available
        };
        let puddle_split = raw(world, puddle_soln, |s| {
            s.split_without(amount, &refs(&puddle_ids))
        })
        .unwrap_or_default();
        let mut absorber_split = raw(world, absorber_soln, |s| {
            s.split_with_only(puddle_split.volume, &refs(&absorber_ids))
        })
        .unwrap_or_default();
        // Сначала реакции на тайле.
        if let Some(at) = world.map_coordinates(target)
            && let Some(tile) = world.tile_at(at)
        {
            crate::tile_reactions::do_tile_reactions(world, tile, &mut absorber_split);
        }
        containers::add_solution(world, puddle_soln, &absorber_split);
        puddle_split
    } else {
        let available = solution_of(world, absorber_soln).available_volume();
        let amount = available.min(component.pickup_amount);
        if amount <= FixedPoint2::ZERO {
            popup(
                world,
                "mopping-system-full",
                ("used", absorber),
                absorber,
                user,
            );
            return true;
        }
        let split = raw(world, puddle_soln, |s| s.split(amount)).unwrap_or_default();
        // Лужа кончилась: блёстки.
        if solution_of(world, puddle_soln).volume == FixedPoint2::ZERO {
            if let Some(at) = world.coordinates(target) {
                let _ = world.spawn_attached(&component.mopped_effect, at);
            }
            world.queue_delete(target);
            removed = true;
        }
        split
    };
    containers::add_solution(world, absorber_soln, &puddle_split);
    let sound_at = if removed { absorber } else { target };
    world.play_entity(&component.pickup_sound, sound_at, None);
    try_reset_delay(world, absorber, false, DEFAULT_ID);
    if let Some(at) = world.map_coordinates(target) {
        crate::melee::do_lunge_animation(world, user, absorber, Angle(0.0), at, f32::MAX, "");
    }
    true
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Absorbent>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<Absorbent, UserActivateInWorld>(|world, entity, event| {
        if event.handled {
            return;
        }
        mop(world, entity, event.user, event.target);
        event.handled = true;
    });
    world.subscribe::<Absorbent, AfterInteract>(|world, entity, event| {
        let Some(target) = event.target else {
            return;
        };
        if !event.can_reach || event.handled {
            return;
        }
        mop(world, entity, event.user, target);
        event.handled = true;
    });
}

#[cfg(test)]
mod tests;
