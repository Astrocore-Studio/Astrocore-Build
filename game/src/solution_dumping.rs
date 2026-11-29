//! Выливание перетаскиванием: ёмкость со сливом (`DrainableSolution`) можно перетащить на то,
//! во что выливают (`DumpableSolution`: раковина, канистра, мусор) — раствор уходит туда
//! целиком или сколько влезет. Тащимое всегда отдаёт. Образец — `SolutionDumpingSystem`,
//! `DrainedTargetEvent` SS14 @ 2f4a2aad.
//!
//! Как в SS14: в бесконечную цель раствор добавляется напрямую, без реакций и перелива;
//! открытость проверяется после сообщений «пусто» и «полно».

use astrocore_ecs::EventWorldExt;
use astrocore_loc::{EntityNameWorldExt, LocArg};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use crate::Side;
use crate::action_blocker::ActionBlockerWorldExt;
use crate::drag_drop::{CanDrag, CanDropDragged, DragDropDragged};
use crate::examine::loc;
use crate::fixed_point::FixedPoint2;
use crate::popups::{PopupType, PopupWorldExt};
use crate::solution::Solution;
use crate::solution_container::{
    self as containers, DrainableSolution, DumpableSolution, SolutionComponent,
};

/// Во что-то слили (`DrainedTargetEvent`). На цели.
#[derive(Debug, Clone)]
pub struct DrainedTarget {
    pub user: Entity,
    pub source: Entity,
    pub source_solution: String,
    pub handled: bool,
}

fn popup(world: &mut World, key: &str, arg: Option<(&str, Entity)>, on: Entity, user: Entity) {
    let args: Vec<(&str, LocArg)> = arg
        .map(|(name, entity)| vec![(name, LocArg::from(world.entity_arg(entity)))])
        .unwrap_or_default();
    let text = loc(world, key, &args);
    world.popup_entity_for(&text, on, user, PopupType::Small);
}

/// Общие проверки (`DragInteractionChecks`): руки, пустой источник, полная цель, открытость.
fn drag_interaction_checks(
    world: &mut World,
    user: Entity,
    source: Entity,
    target: Entity,
    source_solution: &str,
    target_solution: &Solution,
    check_available_volume: bool,
) -> Option<Entity> {
    if !world.can_complex_interact(user) {
        popup(world, "mopping-system-no-hands", None, user, user);
        return None;
    }
    let source_soln = containers::try_get_solution(world, source, source_solution)
        .filter(|s| containers::solution(world, *s).is_some_and(|s| s.volume != FixedPoint2::ZERO));
    let Some(source_soln) = source_soln else {
        popup(
            world,
            "mopping-system-empty",
            Some(("used", source)),
            source,
            user,
        );
        return None;
    };
    if check_available_volume && target_solution.available_volume() == FixedPoint2::ZERO {
        popup(
            world,
            "mopping-system-full",
            Some(("used", target)),
            target,
            user,
        );
        return None;
    }
    // Обе стороны открыты; без крышки — открыто.
    if crate::openable::is_closed(world, source, Some(user))
        || crate::openable::is_closed(world, target, Some(user))
    {
        return None;
    }
    Some(source_soln)
}

fn on_drained_to_dumpable(world: &mut World, target: Entity, event: &mut DrainedTarget) {
    let Some(unlimited) = world.get::<DumpableSolution>(target).map(|d| d.unlimited) else {
        return;
    };
    let Some(target_soln) = containers::dumpable_solution(world, target) else {
        return;
    };
    let Some(target_solution) = containers::solution(world, target_soln).cloned() else {
        return;
    };
    let Some(source_soln) = drag_interaction_checks(
        world,
        event.user,
        event.source,
        target,
        &event.source_solution,
        &target_solution,
        !unlimited,
    ) else {
        return;
    };
    if unlimited {
        // В бесконечный запас — напрямую, без реакций и перелива.
        let volume =
            containers::solution(world, source_soln).map_or(FixedPoint2::ZERO, |s| s.volume);
        let poured = containers::split_solution(world, source_soln, volume);
        let catalog = crate::solution::reagents(world);
        if let Some(mut component) = world.get_mut::<SolutionComponent>(target_soln) {
            component.solution.add_solution(&poured, &catalog);
        }
    } else {
        let poured =
            containers::split_solution(world, source_soln, target_solution.available_volume());
        containers::try_add_solution(world, target_soln, &poured);
    }
    let sound = crate::absorbent::default_transfer_sound();
    astrocore_audio::AudioWorldExt::play_entity(world, &sound, target, None);
}

pub fn install(world: &mut World, side: Side) {
    // Тащить и бросать можно с обеих сторон: клиент спрашивает то же.
    world.subscribe::<DrainableSolution, CanDrag>(|_, _, event| event.handled = true);
    world.subscribe::<DrainableSolution, CanDropDragged>(|world, _, event| {
        // Слив — в то, во что выливают.
        if world.get::<DumpableSolution>(event.target).is_none() {
            return;
        }
        event.can_drop = true;
        event.handled = true;
    });
    if !side.is_server() {
        return;
    }
    world.subscribe::<DrainableSolution, DragDropDragged>(|world, source, event| {
        let Some(name) = world
            .get::<DrainableSolution>(source)
            .map(|d| d.solution.clone())
        else {
            return;
        };
        let mut drained = DrainedTarget {
            user: event.user,
            source,
            source_solution: name,
            handled: false,
        };
        world.raise(event.target, &mut drained);
    });
    world.subscribe::<DumpableSolution, DrainedTarget>(on_drained_to_dumpable);
}

#[cfg(test)]
mod tests;
