//! Доработка инструментом: нарезка еды ножом, разделка тушек, переплавка осколков сваркой,
//! разборка отвёрткой. Инструмент нужного качества (щелчком или глаголом) начинает действие;
//! по концу появляются заданные предметы (в том же контейнере, где лежала цель, или рядом с
//! разлётом), раствор цели делится между ними поровну, сама цель разрывается. Живое не режут.
//! Образец — `ToolRefinableSystem`, `ToolRefinableComponent`, `ToolRefinableSolutionComponent`,
//! `AttemptToolRefineEvent`, `BeforeToolRefinedEvent`, `ToolRefineDoAfterEvent`, подписки
//! `MobStateSystem.OnAttemptToolRefine` и `IngestionSystem.OnBeforeToolRefined` SS14 @ 2f4a2aad.
//!
//! Как в SS14: после разрыва цель разрушается ещё раз (событие разрушения приходит дважды);
//! поле `startRefinePopupType` в прототипах ничем не читается.

use astrocore_audio::{AudioParams, AudioWorldExt, SoundSpecifier};
use astrocore_data::DataNode;
use astrocore_ecs::{EventWorldExt, RegistryWorldExt};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::{ContainerWorldExt, TransformWorldExt};
use astrocore_math::Vec2;
use astrocore_physics::PhysicsWorldExt;
use astrocore_prototypes::Prototypes;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Deserializer, Serialize};

use crate::Side;
use crate::container_fill::{EntitySpawnEntry, spawn_entries};
use crate::do_after::DoAfterDone;
use crate::examine::{Examined, loc};
use crate::fixed_point::FixedPoint2;
use crate::interaction::InteractUsing;
use crate::mobs::{MobStateComponent, MobStateWorldExt};
use crate::popups::{PopupType, PopupWorldExt};
use crate::solution_container as containers;
use crate::tools::{ToolWorldExt, quality_name, register_tool_event};
use crate::verbs::{GetVerbs, Verb, VerbKind};

fn two() -> f32 {
    2.0
}

fn three() -> f32 {
    3.0
}

fn welding() -> String {
    "Welding".into()
}

fn hint() -> Option<String> {
    Some("tool-refinable-component-hint".into())
}

fn food() -> String {
    "food".into()
}

/// Картинка глагола: путь или `{sprite, state}` (`SpriteSpecifier`); берём только путь.
fn icon<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    let node = Option::<DataNode>::deserialize(deserializer)?;
    Ok(node.and_then(|n| {
        n.as_str()
            .map(|s| format!("/Textures/{}", s.trim_start_matches('/')))
    }))
}

/// Дорабатываемое (`ToolRefinableComponent`). Время — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolRefinable {
    #[serde(default)]
    pub refine_result: Vec<EntitySpawnEntry>,
    #[serde(default = "two")]
    pub refine_time: f32,
    #[serde(default = "three")]
    pub refine_fuel: f32,
    #[serde(default = "welding")]
    pub quality_needed: String,
    #[serde(default)]
    pub sound: Option<SoundSpecifier>,
    #[serde(default)]
    pub verb_text: Option<String>,
    #[serde(default, deserialize_with = "icon")]
    pub verb_icon: Option<String>,
    #[serde(default)]
    pub verb_default_tooltip: Option<String>,
    #[serde(default)]
    pub tool_missing_quality_tooltip: Option<String>,
    #[serde(default)]
    pub popup_for_user: Option<String>,
    #[serde(default)]
    pub popup_for_other: Option<String>,
    #[serde(default)]
    pub popup_type: PopupType,
    #[serde(default = "hint")]
    pub tooltip_quality_hint: Option<String>,
}

/// Раствор цели делится между результатами (`ToolRefinableSolutionComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolRefinableSolution {
    #[serde(default = "food")]
    pub solution_to_split: String,
    #[serde(default = "food")]
    pub solution_to_set: String,
}

/// Можно ли дорабатывать (`AttemptToolRefineEvent`). На цели.
#[derive(Debug, Clone, Default)]
pub struct AttemptToolRefine {
    pub using: Option<Entity>,
    pub cancelled: bool,
    pub block_cause: Option<String>,
}

/// Перед результатом (`BeforeToolRefinedEvent`): можно отменить. На цели.
#[derive(Debug, Clone, Copy)]
pub struct BeforeToolRefined {
    pub user: Entity,
    pub cancelled: bool,
}

/// Задержка доработки (`ToolRefineDoAfterEvent`).
#[derive(Debug, Clone, Copy)]
pub struct ToolRefineDoAfter;

fn attempt(world: &mut World, target: Entity, using: Option<Entity>) -> AttemptToolRefine {
    let mut event = AttemptToolRefine {
        using,
        ..AttemptToolRefine::default()
    };
    world.raise(target, &mut event);
    event
}

fn block_popup(world: &mut World, user: Entity, cause: Option<String>) {
    world.popup_entity_for(&cause.unwrap_or_default(), user, user, PopupType::Small);
}

/// Начать доработку (`UseTool`).
fn use_tool(world: &mut World, target: Entity, tool: Entity, user: Entity) -> bool {
    let Some(component) = world.get::<ToolRefinable>(target).cloned() else {
        return false;
    };
    world.use_tool(
        tool,
        user,
        Some(target),
        f64::from(component.refine_time),
        &[component.quality_needed.as_str()],
        ToolRefineDoAfter,
        component.refine_fuel,
    )
}

fn on_examined(world: &mut World, target: Entity, event: &mut Examined) {
    let Some(component) = world.get::<ToolRefinable>(target).cloned() else {
        return;
    };
    let Some(key) = component.tooltip_quality_hint else {
        return;
    };
    let known = world
        .get_resource::<Prototypes>()
        .is_some_and(|p| p.resolved_node("tool", &component.quality_needed).is_some());
    if !known || attempt(world, target, None).cancelled {
        return;
    }
    let quality = quality_name(world, &component.quality_needed);
    let entity = world.entity_arg(target);
    let text = loc(
        world,
        &key,
        &[
            ("target", LocArg::from(entity)),
            ("quality", quality.into()),
        ],
    );
    event.push_markup(text, 0);
}

fn on_interact_using(world: &mut World, target: Entity, event: &mut InteractUsing) {
    let Some(quality) = world
        .get::<ToolRefinable>(target)
        .map(|c| c.quality_needed.clone())
    else {
        return;
    };
    if event.handled || !world.has_quality(event.used, &quality) {
        return;
    }
    let check = attempt(world, event.target, Some(event.used));
    if check.cancelled {
        block_popup(world, event.user, check.block_cause);
        return;
    }
    event.handled = use_tool(world, target, event.used, event.user);
}

fn add_verb(world: &mut World, target: Entity, event: &mut GetVerbs) {
    if event.kind != VerbKind::Interaction {
        return;
    }
    let Some(component) = world.get::<ToolRefinable>(target).cloned() else {
        return;
    };
    let Some(text) = component.verb_text.clone() else {
        return;
    };
    if !event.can_interact || !event.can_access {
        return;
    }
    let user = event.user;
    let tool = event.using.unwrap_or(user);
    let mut disabled = false;
    let mut message = None;
    if !world.has_quality(tool, &component.quality_needed) {
        disabled = true;
        message = component.tool_missing_quality_tooltip.as_ref().map(|key| {
            let entity = world.entity_arg(target);
            loc(world, key, &[("target", LocArg::from(entity))])
        });
    } else {
        let check = attempt(world, event.target, Some(tool));
        if check.cancelled {
            disabled = true;
            message = check.block_cause;
        }
    }
    if message.is_none() {
        message = component
            .verb_default_tooltip
            .as_ref()
            .map(|key| loc(world, key, &[]));
    }
    let text = loc(world, &text, &[]);
    let mut verb = Verb::new(VerbKind::Interaction, text, move |world| {
        if !disabled {
            use_tool(world, target, tool, user);
        }
    });
    verb.icon = component.verb_icon.clone();
    verb.disabled = disabled;
    verb.message = message;
    event.verbs.push(verb);
}

fn popup_on_refine(world: &mut World, target: Entity, used: Entity, user: Entity) {
    let Some(component) = world.get::<ToolRefinable>(target).cloned() else {
        return;
    };
    let target_arg = world.entity_arg(target);
    let tool_arg = world.entity_arg(used);
    let user_arg = world.entity_arg(user);
    let for_user = component.popup_for_user.as_ref().map(|key| {
        loc(
            world,
            key,
            &[
                ("target", LocArg::from(target_arg.clone())),
                ("tool", LocArg::from(tool_arg.clone())),
            ],
        )
    });
    let for_others = component.popup_for_other.as_ref().map(|key| {
        loc(
            world,
            key,
            &[
                ("user", LocArg::from(user_arg)),
                ("target", LocArg::from(target_arg)),
                ("tool", LocArg::from(tool_arg)),
            ],
        )
    });
    match (for_user, for_others) {
        (Some(mine), Some(others)) => {
            world.popup_entity_split(&mine, &others, user, user, component.popup_type);
        }
        (Some(mine), None) => world.popup_entity_for(&mine, user, user, component.popup_type),
        (None, Some(others)) => {
            world.popup_entity_split("", &others, user, user, component.popup_type);
        }
        (None, None) => {}
    }
}

/// Создать результаты (`SpawnRefinement`) и поделить между ними раствор.
fn spawn_refinement(world: &mut World, source: Entity, entries: &[EntitySpawnEntry]) {
    let spawns = spawn_entries(entries, &mut crate::random::random(world));
    let container = world
        .containing_container(source)
        .map(|holder| (holder.owner, holder.id.to_string()));
    if container.is_some() {
        let _ = world.remove_from_container(source, None);
    }
    let mut spawned = Vec::with_capacity(spawns.len());
    for prototype in spawns {
        let Some(result) = crate::entity_effects::spawn_next_to(world, &prototype, source) else {
            continue;
        };
        spawned.push(result);
        let inserted = container
            .as_ref()
            .is_some_and(|(owner, id)| world.insert_into_container(result, *owner, id).is_ok());
        if !inserted {
            let (speed, angle) = {
                let mut rng = crate::random::random(world);
                (
                    2.0 + rng.next_f32() * 0.5,
                    rng.next_f32() * std::f32::consts::TAU,
                )
            };
            world.set_linear_velocity(result, Vec2::new(angle.cos(), angle.sin()) * speed);
        }
    }
    let Some(split) = world.get::<ToolRefinableSolution>(source).cloned() else {
        return;
    };
    let Some(source_soln) = containers::try_get_solution(world, source, &split.solution_to_split)
    else {
        return;
    };
    // С конца: каждому — оставшийся объём, делённый на число оставшихся.
    for i in (1..=spawned.len()).rev() {
        let result = spawned[i - 1];
        let Some(volume) = containers::solution(world, source_soln).map(|s| s.volume) else {
            return;
        };
        let lost =
            containers::split_solution(world, source_soln, volume / FixedPoint2::new(i as i32));
        fill_result(world, result, &split.solution_to_set, lost);
    }
}

/// Наполнить результат (`FillResult`): прежний раствор выливается, влезающее — внутрь.
fn fill_result(
    world: &mut World,
    result: Entity,
    name: &str,
    mut solution: crate::solution::Solution,
) {
    let Some(soln) = containers::try_get_solution(world, result, name) else {
        return;
    };
    containers::remove_all_solution(world, soln);
    let Some(available) = containers::solution(world, soln).map(|s| s.available_volume()) else {
        return;
    };
    let part = solution.split(available);
    containers::try_add_solution(world, soln, &part);
}

fn on_do_after(world: &mut World, target: Entity, event: &mut DoAfterDone<ToolRefineDoAfter>) {
    let (Some(used), Some(event_target)) = (event.used, event.target) else {
        return;
    };
    if event.cancelled {
        return;
    }
    let user = event.user;
    let check = attempt(world, event_target, Some(used));
    if check.cancelled {
        block_popup(world, user, check.block_cause);
        return;
    }
    popup_on_refine(world, target, used, user);
    let mut before = BeforeToolRefined {
        user,
        cancelled: false,
    };
    world.raise(target, &mut before);
    if before.cancelled {
        return;
    }
    let Some(component) = world.get::<ToolRefinable>(target).cloned() else {
        return;
    };
    if component.refine_result.is_empty() {
        eprintln!("доработали {target:?} без результатов");
    } else {
        spawn_refinement(world, target, &component.refine_result);
    }
    if let Some(sound) = &component.sound
        && let Some(at) = world.map_coordinates(target)
    {
        let sound = sound.clone().with_params(AudioParams {
            volume: -2.0,
            ..AudioParams::default()
        });
        world.play_at(&sound, at, None);
    }
    crate::gibbing::gib(world, target, true);
    crate::destructible::destroy_entity(world, target);
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<ToolRefinable>();
    world.register_data_component::<ToolRefinableSolution>();
    if !side.is_server() {
        return;
    }
    register_tool_event::<ToolRefineDoAfter>(world);
    world.subscribe::<ToolRefinable, Examined>(on_examined);
    world.subscribe::<ToolRefinable, InteractUsing>(on_interact_using);
    world.subscribe::<ToolRefinable, GetVerbs>(add_verb);
    world.subscribe::<ToolRefinable, DoAfterDone<ToolRefineDoAfter>>(on_do_after);
    // Живое не режут.
    world.subscribe::<MobStateComponent, AttemptToolRefine>(|world, entity, event| {
        if !world.is_mob_dead(entity) {
            event.cancelled = true;
            event.block_cause = Some(loc(world, "refined-slice-verb-target-isnt-dead", &[]));
        }
    });
    // Еда оставляет мусор.
    world.subscribe::<crate::ingestion::Edible, BeforeToolRefined>(|world, entity, event| {
        crate::ingestion::spawn_trash(world, entity, Some(event.user));
    });
}

#[cfg(test)]
mod tests;
