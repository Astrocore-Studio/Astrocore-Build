//! Дым и пена: облако с раствором растекается по клеткам (каждое новое — с полной копией
//! раствора и долей запаса растекания), один раз реагирует с тайлом, раз в секунду
//! обрызгивает стоящих в нём и, если у них нет работающих баллонов, вливает им в кровь;
//! в дыму не идут реакции, рождающие дым. Создаётся эффектом реакции `AreaReactionEffect`
//! (из реагирующего раствора) и дымовой гранатой (`SmokeOnTrigger`). Образец — `SmokeSystem`,
//! `SmokeComponent`, `SmokeAffectedComponent`, `AreaReactionEntityEffectsSystem`,
//! `AreaReactionEffect`, `SmokeOnTriggerSystem`, `SmokeOnTriggerComponent`, `SmokeVisuals`
//! SS14 @ 2f4a2aad.
//!
//! Как в SS14: каждая новая клетка получает копию всего раствора соседа (дым множит
//! вещества), запас растекания уменьшается на число свободных соседей за каждое новое облако;
//! эффект реакции забирает дым из реагирующего раствора. Отклонение: облучённый дымом, чьё
//! облако исчезло без конца касания, отпускается при следующем ударе дыма.

use std::sync::Arc;

use astrocore_audio::{AudioParams, AudioWorldExt, SoundSpecifier};
use astrocore_data::DataNode;
use astrocore_ecs::{
    EventWorldExt, GameTime, GameWorldExt, LifecycleWorldExt, RegistryWorldExt, Update,
};
use astrocore_map::{EntityCoordinates, MapWorldExt, SpawnWorldExt, TransformWorldExt};
use astrocore_net::AppearanceWorldExt;
use astrocore_physics::{BodyType, Broadphase, EndCollide, Physics, PhysicsWorldExt, StartCollide};
use astrocore_prototypes::Prototypes;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::entity_effects::{EffectKind, EffectsWorldExt, number, text};
use crate::fixed_point::FixedPoint2;
use crate::projectiles::TimedDespawn;
use crate::reactions::ReactionAttempt;
use crate::reactive::ReactionMethod;
use crate::solution::Solution;
use crate::solution_container::{self as containers, SolutionComponent};
use crate::spreader::{ActiveEdgeSpreader, SpreadNeighbors};
use crate::trigger::{EffectKeys, Trigger};

/// Раствор облака (`SmokeComponent.SolutionName`).
pub const SOLUTION_NAME: &str = "solutionArea";
/// Ключ цвета (`SmokeVisuals.Color`).
pub const SMOKE_COLOR: &str = "enum.SmokeVisuals.Color";

fn ten() -> f32 {
    10.0
}

/// Облако (`SmokeComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Smoke {
    #[serde(default)]
    pub spread_amount: i32,
    #[serde(default)]
    pub transfer_rate: FixedPoint2,
    #[serde(default = "ten")]
    pub duration: f32,
}

/// Стоит в дыму (`SmokeAffectedComponent`). Время — секунды.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct SmokeAffected {
    pub next_second: f64,
    pub smoke_entity: Entity,
}

/// Вид облака (`SmokeVisualsComponent`): данные клиентского вида.
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SmokeVisuals {}

fn smoke_prototype() -> String {
    "Smoke".into()
}

/// Дым по спуску (`SmokeOnTriggerComponent`). Время — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmokeOnTrigger {
    #[serde(flatten)]
    pub keys: EffectKeys,
    #[serde(default = "ten_seconds")]
    pub duration: f64,
    pub spread_amount: i32,
    #[serde(default = "smoke_prototype")]
    pub smoke_prototype: String,
    #[serde(default)]
    pub solution: Solution,
}

fn ten_seconds() -> f64 {
    10.0
}

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

fn smoke_solution(world: &mut World, smoke: Entity) -> Option<(Entity, Solution)> {
    containers::solution_named(world, smoke, SOLUTION_NAME)
}

fn update_visuals(world: &mut World, smoke: Entity) {
    if world.get::<astrocore_net::Appearance>(smoke).is_none() {
        return;
    }
    let Some((_, solution)) = smoke_solution(world, smoke) else {
        return;
    };
    let catalog = crate::solution::reagents(world);
    let color = solution.color(&catalog);
    world.set_appearance(smoke, SMOKE_COLOR, color.to_hex());
}

/// Влить в облако сколько влезет (`TryAddSolution`); отданное уходит из `solution`.
fn try_add_solution(world: &mut World, smoke: Entity, solution: &mut Solution) {
    if solution.volume == FixedPoint2::ZERO {
        return;
    }
    let Some((soln, area)) = smoke_solution(world, smoke) else {
        return;
    };
    let added = solution.split(solution.volume.min(area.available_volume()));
    containers::try_add_solution(world, soln, &added);
    update_visuals(world, smoke);
}

/// Запустить облако (`StartSmoke`): запас растекания, длительность, раствор, касания, реакция
/// с тайлом.
pub fn start_smoke(
    world: &mut World,
    uid: Entity,
    solution: &mut Solution,
    duration: f32,
    spread_amount: i32,
) {
    let Some(mut component) = world.get_mut::<Smoke>(uid) else {
        return;
    };
    component.spread_amount = spread_amount;
    component.duration = duration;
    component.transfer_rate = FixedPoint2::from_f32(solution.volume.float() / duration);
    try_add_solution(world, uid, solution);
    world.ensure_comp::<ActiveEdgeSpreader>(uid);
    if world.get::<Physics>(uid).is_some()
        && world.get::<astrocore_physics::Fixtures>(uid).is_some()
    {
        world.set_body_type(uid, BodyType::Dynamic);
        world.set_can_collide(uid, true);
    }
    world
        .entity_mut(uid)
        .insert(TimedDespawn { lifetime: duration });
    // Реакция с тайлом — один раз.
    react_on_tile(world, uid);
}

fn react_on_tile(world: &mut World, uid: Entity) {
    let Some((_, solution)) = smoke_solution(world, uid) else {
        return;
    };
    if solution.is_empty() {
        return;
    }
    let Some(tile) = world.map_coordinates(uid).and_then(|at| world.tile_at(at)) else {
        return;
    };
    for (id, quantity) in solution.contents.clone() {
        if quantity == FixedPoint2::ZERO {
            continue;
        }
        crate::tile_reactions::reaction_tile(world, tile, &id, quantity);
    }
}

/// Удар дыма по стоящему (`SmokeReact`).
pub fn smoke_react(world: &mut World, entity: Entity, smoke: Entity) {
    let Some(rate) = world.get::<Smoke>(smoke).map(|s| s.transfer_rate) else {
        return;
    };
    let Some((_, solution)) = smoke_solution(world, smoke) else {
        return;
    };
    if solution.contents.is_empty() {
        return;
    }
    react_with_entity(world, entity, &solution, rate);
    update_visuals(world, smoke);
}

fn react_with_entity(world: &mut World, entity: Entity, solution: &Solution, rate: FixedPoint2) {
    let Some(blood_name) = world
        .get::<crate::bloodstream::Bloodstream>(entity)
        .map(|b| b.blood_solution_name.clone())
    else {
        return;
    };
    let Some((_, blood)) = containers::solution_named(world, entity, &blood_name) else {
        return;
    };
    if blood.available_volume() <= FixedPoint2::ZERO {
        return;
    }
    let block_ingestion = crate::internals::are_internals_working(world, entity);
    let mut clone = solution.clone();
    let available = clone.volume.min(rate);
    let amount = available.min(blood.available_volume());
    let transfer = clone.split(amount);
    for (id, quantity) in transfer.contents.clone() {
        if quantity == FixedPoint2::ZERO {
            continue;
        }
        crate::reactive::reaction_entity(
            world,
            entity,
            ReactionMethod::Touch,
            &id.prototype,
            quantity,
        );
        if !block_ingestion {
            crate::reactive::reaction_entity(
                world,
                entity,
                ReactionMethod::Ingestion,
                &id.prototype,
                quantity,
            );
        }
    }
    if block_ingestion {
        return;
    }
    if crate::bloodstream::try_add_to_bloodstream(world, entity, &transfer) {
        let text = format!(
            "{} ingested smoke {}",
            astrocore_loc::EntityNameWorldExt::entity_name(world, entity),
            crate::spillable::pretty(&transfer)
        );
        crate::admin_logs::add_admin_log(
            world,
            crate::admin_logs::LogType::ForceFeed,
            crate::admin_logs::LogImpact::Medium,
            &text,
            &[],
            &[],
        );
    }
}

fn on_start_collide(world: &mut World, smoke: Entity, event: &mut StartCollide) {
    if world.get::<SmokeAffected>(event.other_entity).is_some() {
        return;
    }
    let next = now(world) + 1.0;
    world.entity_mut(event.other_entity).insert(SmokeAffected {
        next_second: next,
        smoke_entity: smoke,
    });
}

fn on_end_collide(world: &mut World, smoke: Entity, event: &mut EndCollide) {
    let other = event.other_entity;
    // Ушёл из другого облака — не наше дело.
    if world
        .get::<SmokeAffected>(other)
        .is_some_and(|a| a.smoke_entity != smoke)
    {
        return;
    }
    let exists = world.get_entity(smoke).is_ok();
    if world.get::<Physics>(other).is_none() {
        return;
    }
    let contacting = world
        .get_resource::<Broadphase>()
        .map(|b| b.contacting_entities(other))
        .unwrap_or_default();
    for entity in contacting {
        if exists && entity == smoke {
            continue;
        }
        if world.get::<Smoke>(entity).is_none() {
            continue;
        }
        let next = world
            .get::<SmokeAffected>(other)
            .map_or_else(|| now(world), |a| a.next_second);
        world.entity_mut(other).insert(SmokeAffected {
            next_second: next,
            smoke_entity: entity,
        });
        return;
    }
    world.entity_mut(other).remove::<SmokeAffected>();
}

fn on_spread(world: &mut World, uid: Entity, event: &mut SpreadNeighbors) {
    let spread = world.get::<Smoke>(uid).map_or(0, |s| s.spread_amount);
    let solution = smoke_solution(world, uid).map(|(_, s)| s);
    let Some(solution) = solution.filter(|_| spread != 0) else {
        world.remove_comp::<ActiveEdgeSpreader>(uid);
        return;
    };
    let Some(prototype) = world
        .get::<astrocore_ecs::MetaData>(uid)
        .and_then(|m| m.prototype.as_deref().map(str::to_owned))
    else {
        world.remove_comp::<ActiveEdgeSpreader>(uid);
        return;
    };
    if event.neighbor_free_tiles.is_empty() {
        return;
    }
    let lifetime = world.get::<TimedDespawn>(uid).map(|t| t.lifetime);
    let duration = world.get::<Smoke>(uid).map_or(10.0, |s| s.duration);
    let count = event.neighbor_free_tiles.len() as i32;
    let per_spread = spread / count.max(1);
    for neighbor in event.neighbor_free_tiles.clone() {
        let at =
            EntityCoordinates::on_level(neighbor.grid, neighbor.coord.center(), neighbor.coord.z);
        let Ok(spawned) = world.spawn_attached(&prototype, at) else {
            continue;
        };
        let spread_amount = per_spread.max(0);
        let remaining = {
            let Some(mut smoke) = world.get_mut::<Smoke>(uid) else {
                break;
            };
            smoke.spread_amount -= count;
            smoke.spread_amount
        };
        let mut copy = solution.clone();
        start_smoke(
            world,
            spawned,
            &mut copy,
            lifetime.unwrap_or(duration),
            spread_amount,
        );
        if remaining == 0 {
            world.remove_comp::<ActiveEdgeSpreader>(uid);
            break;
        }
    }
    event.updates -= 1;
    let spread = world.get::<Smoke>(uid).map_or(0, |s| s.spread_amount);
    if !event.neighbor_free_tiles.is_empty() || event.neighbors.is_empty() || spread < 1 {
        return;
    }
    // Свободных соседей нет: запас — случайным соседним облакам.
    let mut neighbors = event.neighbors.clone();
    crate::random::shuffle(world, &mut neighbors);
    for neighbor in neighbors {
        let Some(mut smoke) = world.get_mut::<Smoke>(neighbor) else {
            continue;
        };
        smoke.spread_amount += 1;
        world.ensure_comp::<ActiveEdgeSpreader>(neighbor);
        let remaining = {
            let Some(mut own) = world.get_mut::<Smoke>(uid) else {
                break;
            };
            own.spread_amount -= 1;
            own.spread_amount
        };
        if remaining == 0 {
            world.remove_comp::<ActiveEdgeSpreader>(uid);
            break;
        }
    }
}

fn update(world: &mut World) {
    let time = now(world);
    let due: Vec<(Entity, Entity)> = world
        .query::<(Entity, &mut SmokeAffected)>()
        .iter_mut(world)
        .filter_map(|(e, mut affected)| {
            if time < affected.next_second {
                return None;
            }
            affected.next_second += 1.0;
            Some((e, affected.smoke_entity))
        })
        .collect();
    for (entity, smoke) in due {
        if world.get::<Smoke>(smoke).is_none() {
            world.entity_mut(entity).remove::<SmokeAffected>();
            continue;
        }
        smoke_react(world, entity, smoke);
    }
}

/// Облако из реагирующего раствора (`AreaReactionEffect`).
#[derive(Debug)]
struct AreaReaction {
    duration: f32,
    overflow_threshold: f32,
    prototype_id: String,
    sound: SoundSpecifier,
}

/// Растекается ли вид только по полу (`RequiresFloorToSpread`).
fn requires_floor_to_spread(world: &World, prototype: &str) -> bool {
    let Some(id) = world
        .get_resource::<Prototypes>()
        .and_then(|p| p.entity(prototype))
        .and_then(|p| p.component("EdgeSpreader"))
        .and_then(|c| c.node.get("id"))
        .and_then(DataNode::as_str)
        .map(str::to_owned)
    else {
        return false;
    };
    world
        .get_resource::<Prototypes>()
        .and_then(|p| p.resolved_node("edgeSpreader", &id))
        .is_some_and(|node| {
            crate::entity_effects::flag(node, "preventSpreadOnSpaced").unwrap_or(true)
        })
}

/// Создать облако в клетке под `target` с раствором `solution`.
fn spawn_cloud(
    world: &mut World,
    target: Entity,
    prototype: &str,
    solution: &mut Solution,
    duration: f32,
    spread_amount: i32,
) -> Option<Entity> {
    let at = world.map_coordinates(target)?;
    let tile = world.tile_at(at)?;
    if tile.tile.type_id == 0 {
        return None;
    }
    if requires_floor_to_spread(world, prototype)
        && crate::atmos::is_space_tile(world, tile.tile.type_id)
    {
        return None;
    }
    let coordinates = EntityCoordinates::on_level(tile.grid, tile.coord.center(), tile.coord.z);
    let smoke = world.spawn_attached(prototype, coordinates).ok()?;
    if world.get::<Smoke>(smoke).is_none() {
        world.queue_delete(smoke);
        return None;
    }
    start_smoke(world, smoke, solution, duration, spread_amount);
    Some(smoke)
}

impl EffectKind for AreaReaction {
    fn apply(&self, world: &mut World, target: Entity, scale: f32, _: Option<Entity>) {
        let Some(mut solution) = containers::solution(world, target).cloned() else {
            return;
        };
        let spread_amount = (scale / self.overflow_threshold).ceil().max(0.0) as i32;
        // Дым забирает вещества из реагирующего раствора.
        if spawn_cloud(
            world,
            target,
            &self.prototype_id,
            &mut solution,
            self.duration,
            spread_amount,
        )
        .is_none()
        {
            return;
        }
        if let Some(mut component) = world.get_mut::<SolutionComponent>(target) {
            component.solution = solution;
        }
        let params = AudioParams {
            variation: Some(0.25),
            ..self.sound.params()
        };
        world.play_entity(&self.sound.clone().with_params(params), target, None);
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Smoke>();
    world.register_data_component::<SmokeVisuals>();
    world.register_data_component::<SmokeOnTrigger>();
    world.register_effect("AreaReactionEffect", |node| {
        Some(Arc::new(AreaReaction {
            duration: number(node, "duration").unwrap_or(10.0),
            overflow_threshold: number(node, "overflowThreshold").unwrap_or(2.5),
            prototype_id: text(node, "prototypeId")?,
            sound: astrocore_data::from_node(node.get("sound")?).ok()?,
        }))
    });
    if !side.is_server() {
        return;
    }
    world.subscribe::<Smoke, StartCollide>(on_start_collide);
    world.subscribe::<Smoke, EndCollide>(on_end_collide);
    // В дыму не рождается новый дым.
    world.subscribe::<SolutionComponent, ReactionAttempt>(|world, soln, event| {
        if event.cancelled {
            return;
        }
        let owner = containers::solution_owner(world, soln);
        if world.get::<Smoke>(owner).is_none() {
            return;
        }
        if world
            .get::<SolutionComponent>(soln)
            .is_none_or(|s| s.id != SOLUTION_NAME)
        {
            return;
        }
        let reactions = crate::reactions::reactions(world);
        if reactions
            .get(&event.reaction)
            .is_some_and(|r| r.effect_kinds.iter().any(|k| k == "AreaReactionEffect"))
        {
            event.cancelled = true;
        }
    });
    world.subscribe::<Smoke, SpreadNeighbors>(on_spread);
    world.subscribe::<SmokeOnTrigger, Trigger>(|world, uid, event| {
        let Some(component) = world.get::<SmokeOnTrigger>(uid).cloned() else {
            return;
        };
        let Some(target) = component.keys.target(uid, event) else {
            return;
        };
        let mut solution = component.solution.clone();
        if spawn_cloud(
            world,
            target,
            &component.smoke_prototype,
            &mut solution,
            component.duration as f32,
            component.spread_amount,
        )
        .is_some()
        {
            // Как в SS14: отданное уходит из раствора компонента.
            if let Some(mut stored) = world.get_mut::<SmokeOnTrigger>(uid) {
                stored.solution = solution;
            }
            event.handled = true;
        }
    });
    world.add_game_systems(Update, update);
}

#[cfg(test)]
mod tests;
