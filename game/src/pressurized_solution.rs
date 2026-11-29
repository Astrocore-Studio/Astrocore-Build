//! Газировка: встряхивание и падение добавляют «шипучесть» (время до успокоения, не больше
//! предела, по доле шипучих реагентов), открытие или падение может выплеснуть всё брызгами,
//! если шипучесть больше случайного порога; открытое не шипит сильнее. Образец —
//! `PressurizedSolutionSystem`, `PressurizedSolutionComponent`, `AttemptAddFizzinessEvent`,
//! поле реагента `fizziness` SS14 @ 2f4a2aad.

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{EventWorldExt, GameTime, RegistryWorldExt};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::TransformWorldExt;
use astrocore_net::NetRegistryWorldExt;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::examine::loc;
use crate::fixed_point::FixedPoint2;
use crate::hands::HandsWorldExt;
use crate::openable::OpenableOpened;
use crate::popups::{PopupType, PopupWorldExt};
use crate::shakeable::ShakeEvent;
use crate::solution_container::{self as containers, SolutionChanged, SolutionComponent};
use crate::throwing::Land;

fn drink() -> String {
    "drink".into()
}
fn spray_sound() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Items/soda_spray.ogg")
}
fn max_duration() -> f64 {
    120.0
}
fn one() -> f32 {
    1.0
}
fn quarter() -> f32 {
    0.25
}
fn on_opened() -> f32 {
    -0.01
}
fn minus_one() -> f32 {
    -1.0
}
fn holder_self() -> String {
    "pressurized-solution-spray-holder-self".into()
}
fn holder_others() -> String {
    "pressurized-solution-spray-holder-others".into()
}
fn ground() -> String {
    "pressurized-solution-spray-ground".into()
}

/// Газировка под давлением (`PressurizedSolutionComponent`). Времена — секунды времени игры.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PressurizedSolution {
    #[serde(default = "drink")]
    pub solution: String,
    #[serde(default = "spray_sound")]
    pub spray_sound: SoundSpecifier,
    #[serde(default = "max_duration")]
    pub fizziness_max_duration: f64,
    #[serde(default)]
    pub fizzy_settle_time: f64,
    #[serde(default = "one")]
    pub fizziness_added_on_shake: f32,
    #[serde(default = "quarter")]
    pub fizziness_added_on_land: f32,
    /// Ровно столько, чтобы при нулевой шипучести не брызгало.
    #[serde(default = "on_opened")]
    pub spray_chance_mod_on_opened: f32,
    /// Встряхнутое по умолчанию не брызжет.
    #[serde(default = "minus_one")]
    pub spray_chance_mod_on_shake: f32,
    #[serde(default = "quarter")]
    pub spray_chance_mod_on_land: f32,
    #[serde(default)]
    pub spray_fizziness_threshold_roll: f32,
    #[serde(default = "holder_self")]
    pub spray_holder_message_self: String,
    #[serde(default = "holder_others")]
    pub spray_holder_message_others: String,
    #[serde(default = "ground")]
    pub spray_ground_message: String,
}

/// Можно ли добавить шипучести (`AttemptAddFizzinessEvent`). На ёмкости.
#[derive(Debug, Clone, Copy)]
pub struct AttemptAddFizziness {
    pub amount: f32,
    pub cancelled: bool,
}

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

/// Плавный вход и выход кубом (`Easings.InOutCubic`).
pub fn in_out_cubic(x: f32) -> f32 {
    if x < 0.5 {
        4.0 * x * x * x
    } else {
        1.0 - (-2.0 * x + 2.0).powi(3) / 2.0
    }
}

/// Доля шипучих реагентов раствора (`SolutionFizzability`).
fn solution_fizzability(world: &mut World, entity: Entity) -> f32 {
    let Some(name) = world
        .get::<PressurizedSolution>(entity)
        .map(|p| p.solution.clone())
    else {
        return 0.0;
    };
    let Some((_, solution)) = containers::solution_named(world, entity, &name) else {
        return 0.0;
    };
    if solution.volume <= FixedPoint2::ZERO {
        return 0.0;
    }
    let catalog = crate::solution::reagents(world);
    solution
        .contents
        .iter()
        .filter_map(|(id, quantity)| {
            let info = catalog.get(&id.prototype)?;
            Some(info.fizziness * (*quantity / solution.volume).float())
        })
        .sum()
}

/// Шипучесть сейчас, 0..1 (`Fizziness`).
pub fn fizziness(world: &World, entity: Entity) -> f64 {
    let Some(component) = world.get::<PressurizedSolution>(entity) else {
        return 0.0;
    };
    let time = now(world);
    if component.fizzy_settle_time <= time {
        return 0.0;
    }
    let current = component.fizzy_settle_time - time;
    f64::from(in_out_cubic(
        (current / component.fizziness_max_duration).min(1.0) as f32,
    ))
}

fn roll_spray_threshold(world: &mut World, entity: Entity) {
    let roll = crate::random::random(world).next_f32();
    if let Some(mut component) = world.get_mut::<PressurizedSolution>(entity) {
        component.spray_fizziness_threshold_roll = roll;
    }
}

fn add_fizziness(world: &mut World, entity: Entity, amount: f32) {
    let fizzability = solution_fizzability(world, entity);
    // Не шипучее не зашипит.
    if fizzability <= 0.0 {
        return;
    }
    let mut attempt = AttemptAddFizziness {
        amount,
        cancelled: false,
    };
    world.raise(entity, &mut attempt);
    if attempt.cancelled {
        return;
    }
    let Some(component) = world.get::<PressurizedSolution>(entity).cloned() else {
        return;
    };
    let time = now(world);
    let duration = f64::from(amount * fizzability) * component.fizziness_max_duration;
    let start = component.fizzy_settle_time.max(time);
    let settle = (start + duration).min(time + component.fizziness_max_duration);
    if let Some(mut stored) = world.get_mut::<PressurizedSolution>(entity) {
        stored.fizzy_settle_time = settle;
    }
    roll_spray_threshold(world, entity);
}

fn spray_or_add_fizziness(
    world: &mut World,
    entity: Entity,
    chance_mod: f32,
    to_add: f32,
    user: Option<Entity>,
) {
    let roll = world
        .get::<PressurizedSolution>(entity)
        .map_or(1.0, |p| p.spray_fizziness_threshold_roll);
    if fizziness(world, entity) + f64::from(chance_mod) > f64::from(roll) {
        try_spray(world, entity, user);
    } else {
        add_fizziness(world, entity, to_add);
    }
}

/// Может ли выплеснуться (`CanSpray`).
pub fn can_spray(world: &mut World, entity: Entity) -> bool {
    world.get::<PressurizedSolution>(entity).is_some() && solution_fizzability(world, entity) > 0.0
}

/// Выплеснуть всё (`TrySpray`): открывает, брызги рядом, сообщение, звук, шипучесть уходит.
pub fn try_spray(world: &mut World, entity: Entity, target: Option<Entity>) -> bool {
    let Some(component) = world.get::<PressurizedSolution>(entity).cloned() else {
        return false;
    };
    if !can_spray(world, entity) {
        return false;
    }
    let Some((soln, solution)) = containers::solution_named(world, entity, &component.solution)
    else {
        return false;
    };
    crate::openable::set_open(world, entity, true, None);
    let mut sprayed = containers::split_solution(world, soln, solution.volume);
    if let Some(at) = world.map_coordinates(entity) {
        crate::puddle::try_splash_spill_at(world, entity, at, &mut sprayed, false, None);
    }
    let drink = world.entity_arg(entity);
    match target {
        Some(target) => {
            let victim = world.entity_arg(target);
            let args = [
                ("victim", LocArg::from(victim)),
                ("drink", LocArg::from(drink)),
            ];
            let own = loc(world, &component.spray_holder_message_self, &args);
            let others = loc(world, &component.spray_holder_message_others, &args);
            world.popup_entity_split(&own, &others, target, target, PopupType::Small);
        }
        None => {
            let text = loc(
                world,
                &component.spray_ground_message,
                &[("drink", LocArg::from(drink))],
            );
            world.popup_entity(&text, entity, PopupType::Small);
        }
    }
    world.play_entity(&component.spray_sound, entity, None);
    try_clear_fizziness(world, entity);
    true
}

/// Успокоить (`TryClearFizziness`).
pub fn try_clear_fizziness(world: &mut World, entity: Entity) {
    let Some(mut component) = world.get_mut::<PressurizedSolution>(entity) else {
        return;
    };
    component.fizzy_settle_time = 0.0;
    roll_spray_threshold(world, entity);
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<PressurizedSolution>();
    world.register_net_serde::<PressurizedSolution>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<PressurizedSolution, ShakeEvent>(|world, entity, event| {
        let Some(component) = world.get::<PressurizedSolution>(entity).cloned() else {
            return;
        };
        spray_or_add_fizziness(
            world,
            entity,
            component.spray_chance_mod_on_shake,
            component.fizziness_added_on_shake,
            event.shaker,
        );
    });
    world.subscribe::<PressurizedSolution, OpenableOpened>(|world, entity, event| {
        let Some(component) = world.get::<PressurizedSolution>(entity).cloned() else {
            return;
        };
        // Обрызгает открывшего, только если тот держит банку.
        let held = event
            .user
            .filter(|user| world.held_items(*user).contains(&entity));
        spray_or_add_fizziness(
            world,
            entity,
            component.spray_chance_mod_on_opened,
            -1.0,
            held,
        );
    });
    world.subscribe::<PressurizedSolution, Land>(|world, entity, _| {
        let Some(component) = world.get::<PressurizedSolution>(entity).cloned() else {
            return;
        };
        spray_or_add_fizziness(
            world,
            entity,
            component.spray_chance_mod_on_land,
            component.fizziness_added_on_land,
            None,
        );
    });
    world.subscribe::<PressurizedSolution, SolutionChanged>(|world, entity, event| {
        let Some(name) = world
            .get::<PressurizedSolution>(entity)
            .map(|p| p.solution.clone())
        else {
            return;
        };
        if world
            .get::<SolutionComponent>(event.solution)
            .is_none_or(|s| s.id != name)
        {
            return;
        }
        // Перестало быть шипучим — успокоилось.
        if solution_fizzability(world, entity) <= 0.0 {
            try_clear_fizziness(world, entity);
        }
    });
}

#[cfg(test)]
mod tests;
