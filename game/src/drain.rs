//! Стоки и раковины: раз в промежуток буфер стока теряет часть содержимого, а лужи в радиусе
//! засасываются поровну, пока буфер не полон; в сток можно вылить ёмкость (лишнее — лужей),
//! полный засорённый сток прочищают вантузом с задержкой и шансом. Образец — `DrainComponent`,
//! `DrainSystem`, `DrainDoAfterEvent` SS14 @ 2f4a2aad.
//!
//! Как в SS14: засосанное добавляется в буфер напрямую и проводится разом в конце шага; доля
//! каждой лужи — от числа луж в радиусе, даже если какие-то из них уже пусты.

use astrocore_audio::{AmbientSound, AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{
    EventWorldExt, GameTime, GameWorldExt, LifecycleWorldExt, MapInit, RegistryWorldExt, Update,
};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::TransformWorldExt;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::do_after::{DoAfterArgs, DoAfterDone, DoAfterWorldExt};
use crate::examine::{Examined, loc};
use crate::fixed_point::FixedPoint2;
use crate::interaction::AfterInteractUsing;
use crate::popups::{PopupType, PopupWorldExt};
use crate::puddle::Puddle;
use crate::solution::Solution;
use crate::solution_container::{self as containers, SolutionComponent};
use crate::spillable::Spillable;
use crate::tag::TagWorldExt;
use crate::verbs::{GetVerbs, Verb, VerbKind};

/// Раствор буфера стока (`DrainComponent.SolutionName`).
pub const SOLUTION_NAME: &str = "drainBuffer";
/// Метка вантуза (`PlungerTag`).
pub const PLUNGER_TAG: &str = "Plunger";

fn yes() -> bool {
    true
}
fn units_per_second() -> f32 {
    6.0
}
fn units_destroyed_per_second() -> f32 {
    3.0
}
fn range() -> f32 {
    2.5
}
fn drain_interval() -> f64 {
    1.0
}
fn unclog_duration() -> f32 {
    1.0
}
fn unclog_probability() -> f32 {
    0.75
}
fn manual_drain_sound() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Effects/Fluids/slosh.ogg")
}
fn plunger_sound() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Items/Janitor/plunger.ogg")
}
fn unclog_sound() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Effects/Fluids/glug.ogg")
}

/// Сток (`DrainComponent`). Времена — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Drain {
    #[serde(default)]
    pub next_update: f64,
    #[serde(default = "yes")]
    pub auto_drain: bool,
    #[serde(default = "units_per_second")]
    pub units_per_second: f32,
    #[serde(default = "units_destroyed_per_second")]
    pub units_destroyed_per_second: f32,
    #[serde(default = "range")]
    pub range: f32,
    #[serde(default = "drain_interval")]
    pub drain_interval: f64,
    #[serde(default = "unclog_duration")]
    pub unclog_duration: f32,
    #[serde(default = "unclog_probability")]
    pub unclog_probability: f32,
    #[serde(default = "manual_drain_sound")]
    pub manual_drain_sound: SoundSpecifier,
    #[serde(default = "plunger_sound")]
    pub plunger_sound: SoundSpecifier,
    #[serde(default = "unclog_sound")]
    pub unclog_sound: SoundSpecifier,
}

/// Конец прочистки (`DrainDoAfterEvent`).
#[derive(Debug, Clone, Copy)]
pub struct DrainDoAfter;

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

fn set_ambience(world: &mut World, entity: Entity, enabled: bool) {
    if let Some(mut ambient) = world.get_mut::<AmbientSound>(entity)
        && ambient.enabled != enabled
    {
        ambient.enabled = enabled;
    }
}

fn buffer(world: &mut World, drain: Entity) -> Option<(Entity, Solution)> {
    containers::solution_named(world, drain, SOLUTION_NAME)
}

fn popup(world: &mut World, key: &str, object: Entity, on: Entity, user: Entity) {
    let name = world.entity_arg(object);
    let text = loc(world, key, &[("object", LocArg::from(name))]);
    world.popup_entity_for(&text, on, user, PopupType::Small);
}

/// Вылить ёмкость в сток (`Empty`): что не влезло — лужей.
pub fn empty(world: &mut World, drain: Entity, user: Entity, container: Entity) {
    let container_soln = containers::drainable_solution(world, container)
        .filter(|s| containers::solution(world, *s).is_some_and(|s| s.volume != FixedPoint2::ZERO));
    let Some(container_soln) = container_soln else {
        popup(
            world,
            "drain-component-empty-verb-using-is-empty-message",
            container,
            drain,
            user,
        );
        return;
    };
    let Some((drain_soln, drain_solution)) = buffer(world, drain) else {
        return;
    };
    let container_volume =
        containers::solution(world, container_soln).map_or(FixedPoint2::ZERO, |s| s.volume);
    let to_drain = drain_solution.available_volume();
    let to_spill = container_volume - drain_solution.available_volume();
    if to_drain > FixedPoint2::ZERO {
        let poured = containers::split_solution(world, container_soln, to_drain);
        containers::try_add_solution(world, drain_soln, &poured);
        let sound = world
            .get::<Drain>(drain)
            .map(|d| d.manual_drain_sound.clone());
        if let Some(sound) = sound {
            world.play_entity(&sound, drain, None);
        }
        set_ambience(world, drain, true);
    }
    if to_spill > FixedPoint2::ZERO {
        let spilled = containers::split_solution(world, container_soln, to_spill);
        if let Some(at) = world.map_coordinates(drain) {
            crate::puddle::try_spill_at(world, at, &spilled, true);
        }
        popup(
            world,
            "drain-component-empty-verb-target-is-full-message",
            drain,
            drain,
            user,
        );
    }
}

fn update(world: &mut World) {
    let time = now(world);
    let due: Vec<(Entity, Drain)> = world
        .query::<(Entity, &Drain)>()
        .iter(world)
        .filter(|(_, d)| time >= d.next_update)
        .map(|(e, d)| (e, d.clone()))
        .collect();
    for (uid, drain) in due {
        if let Some(mut stored) = world.get_mut::<Drain>(uid) {
            stored.next_update += drain.drain_interval;
        }
        let Some((drain_soln, drain_solution)) = buffer(world, uid) else {
            continue;
        };
        if drain_solution.volume <= FixedPoint2::ZERO && !drain.auto_drain {
            set_ambience(world, uid, false);
            continue;
        }
        // Часть буфера уходит.
        let destroyed = FixedPoint2::from_f64(
            f64::from(drain.units_destroyed_per_second) * drain.drain_interval,
        );
        containers::split_solution(world, drain_soln, destroyed);
        let mut amount = f64::from(drain.units_per_second) * drain.drain_interval;
        if drain.auto_drain {
            let puddles: Vec<Entity> = match world.map_coordinates(uid) {
                Some(at) => crate::singularity::entities_in_range_at(world, at, drain.range, None)
                    .into_iter()
                    .filter(|e| world.get::<Puddle>(*e).is_some())
                    .collect(),
                None => Vec::new(),
            };
            let drain_volume =
                containers::solution(world, drain_soln).map_or(FixedPoint2::ZERO, |s| s.volume);
            if puddles.is_empty() && drain_volume <= FixedPoint2::ZERO {
                set_ambience(world, uid, false);
                continue;
            }
            set_ambience(world, uid, true);
            amount /= puddles.len() as f64;
            for puddle in puddles {
                let Some(name) = world.get::<Puddle>(puddle).map(|p| p.solution_name.clone())
                else {
                    continue;
                };
                let Some(puddle_soln) = containers::try_get_solution(world, puddle, &name) else {
                    world.queue_delete(puddle);
                    continue;
                };
                let puddle_volume = containers::solution(world, puddle_soln)
                    .map_or(FixedPoint2::ZERO, |s| s.volume);
                let available = containers::solution(world, drain_soln)
                    .map_or(FixedPoint2::ZERO, Solution::available_volume);
                let take = FixedPoint2::from_f64(amount)
                    .min(puddle_volume)
                    .min(available);
                let transferred = containers::split_solution(world, puddle_soln, take);
                // В буфер — напрямую, проводится в конце.
                let catalog = crate::solution::reagents(world);
                if let Some(mut component) = world.get_mut::<SolutionComponent>(drain_soln) {
                    component.solution.add_solution(&transferred, &catalog);
                }
                if containers::solution(world, puddle_soln)
                    .is_none_or(|s| s.volume <= FixedPoint2::ZERO)
                {
                    world.queue_delete(puddle);
                }
            }
        }
        containers::update_chemicals(world, drain_soln, true);
    }
}

fn add_empty_verb(world: &mut World, entity: Entity, event: &mut GetVerbs) {
    if event.kind != VerbKind::Other || !event.can_access || !event.can_interact {
        return;
    }
    let Some(used) = event.using else {
        return;
    };
    if world.get::<Spillable>(used).is_none() || world.get::<Drain>(event.target).is_none() {
        return;
    }
    let name = world.entity_name(used);
    let text = loc(
        world,
        "drain-component-empty-verb-inhand",
        &[("object", LocArg::from(name))],
    );
    let user = event.user;
    let mut verb = Verb::new(VerbKind::Other, text, move |world| {
        empty(world, entity, user, used);
    });
    verb.icon = Some("/Textures/Interface/VerbIcons/eject.svg.192dpi.png".into());
    event.verbs.push(verb);
}

fn on_interact(world: &mut World, entity: Entity, event: &mut AfterInteractUsing) {
    if !event.can_reach || !world.has_tag(event.used, PLUNGER_TAG) {
        return;
    }
    let target = event.target;
    let Some((_, drain_solution)) = buffer(world, target) else {
        return;
    };
    if drain_solution.available_volume() > FixedPoint2::ZERO {
        popup(
            world,
            "drain-component-unclog-notapplicable",
            target,
            target,
            event.user,
        );
        return;
    }
    let Some(drain) = world.get::<Drain>(entity).cloned() else {
        return;
    };
    world.play_entity(&drain.plunger_sound, entity, None);
    let mut args = DoAfterArgs::new(
        event.user,
        f64::from(drain.unclog_duration),
        Some(target),
        Some(event.used),
        Some(entity),
    );
    args.break_on_damage = true;
    args.break_on_move = true;
    args.break_on_hand_change = true;
    world.try_start_do_after(args, DrainDoAfter);
}

fn on_do_after(world: &mut World, entity: Entity, event: &mut DoAfterDone<DrainDoAfter>) {
    if event.cancelled {
        return;
    }
    let Some(target) = event.target else {
        return;
    };
    let Some(drain) = world.get::<Drain>(entity).cloned() else {
        return;
    };
    if !crate::random::random(world).prob(drain.unclog_probability) {
        popup(
            world,
            "drain-component-unclog-fail",
            target,
            target,
            event.user,
        );
        return;
    }
    let Some((soln, _)) = buffer(world, target) else {
        return;
    };
    containers::remove_all_solution(world, soln);
    world.play_entity(&drain.unclog_sound, target, None);
    popup(
        world,
        "drain-component-unclog-success",
        target,
        target,
        event.user,
    );
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Drain>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<Drain, MapInit>(|world, entity, _| {
        // Чтобы стоки с начала раунда не сливали все разом.
        let start = now(world);
        let interval = world.get::<Drain>(entity).map_or(1.0, |d| d.drain_interval);
        let offset = crate::random::random(world).next_f64() * interval;
        if let Some(mut drain) = world.get_mut::<Drain>(entity) {
            drain.next_update = start + offset;
        }
    });
    world.subscribe::<Drain, GetVerbs>(add_empty_verb);
    world.subscribe::<Drain, Examined>(|world, entity, event| {
        if !event.is_in_details_range {
            return;
        }
        let Some((_, solution)) = buffer(world, entity) else {
            return;
        };
        let available = solution.available_volume();
        let text = if available != FixedPoint2::ZERO {
            loc(
                world,
                "drain-component-examine-volume",
                &[("volume", LocArg::from(available.to_string()))],
            )
        } else {
            loc(world, "drain-component-examine-hint-full", &[])
        };
        event.push_markup(text, 0);
    });
    world.subscribe::<Drain, AfterInteractUsing>(on_interact);
    world.subscribe::<Drain, DoAfterDone<DrainDoAfter>>(on_do_after);
    world.add_game_systems(Update, update);
}

#[cfg(test)]
mod tests;
