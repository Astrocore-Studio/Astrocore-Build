//! Лужи: разлив на клетку (в существующую лужу или новую), сверх 50 ед. — растекание на
//! свободные соседние клетки, затем в соседние лужи «сверху вниз» к среднему уровню; лужа без
//! раствора исчезает; скользкость, трение и нужная скорость — по реагентам (средние по объёму,
//! малая лужа не скользит, суперскользкость — от собственного объёма), вязкость замедляет;
//! испаряющиеся реагенты уходят раз в секунду (средняя скорость), высохшая лужа оставляет
//! блёстки; вид — доля объёма и цвет (выделяющиеся реагенты — кровь — проступают); осмотр:
//! скользко ли, испаряется ли; поскользнувшийся в 50 % падает лицом — 15 % лужи касанием.
//! Брызги: часть раствора на тех, кто рядом, остальное — лужей. Лужа на ставшей космосом клетке
//! или откреплённая — исчезает. Образец — `SharedPuddleSystem` (`.Evaporation`), `PuddleSystem`
//! сервера, `PuddleComponent`, `EvaporationComponent`, `EvaporationSparkleComponent`,
//! `PuddleVisuals` SS14 @ 2f4a2aad.
//!
//! Нет пока: звука шагов по луже (шагов нет), вспышки цвета у облитых
//! (`SharedColorFlashEffectSystem`), реакций реагентов на тайле — их вызов есть, видов нет.

use std::collections::BTreeSet;

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{
    EventWorldExt, GameTime, GameWorldExt, LifecycleWorldExt, MapInit, RegistryWorldExt, Update,
};
use astrocore_map::{
    AnchorStateChanged, EntityCoordinates, MapCoordinates, MapGrid, MapWorldExt, SpawnWorldExt,
    TileChanged, TileRef, TransformWorldExt,
};
use astrocore_math::Color;
use astrocore_net::AppearanceWorldExt;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::examine::{Examined, loc};
use crate::fixed_point::FixedPoint2;
use crate::popups::{PopupType, PopupWorldExt};
use crate::reactive::ReactionMethod;
use crate::solution::{ReagentCatalog, Solution};
use crate::solution_container::{self as containers, SolutionChanged, SolutionComponent};
use crate::spreader::{ActiveEdgeSpreader, SpreadNeighbors};

/// Доля переполнения, ниже которой лужа мала (`LowThreshold`).
pub const LOW_THRESHOLD: f32 = 0.3;
/// Средняя лужа (`MediumThreshold`).
pub const MEDIUM_THRESHOLD: f32 = 0.6;
/// Ключи вида (`PuddleVisuals`).
pub const PUDDLE_CURRENT_VOLUME: &str = "enum.PuddleVisuals.CurrentVolume";
pub const PUDDLE_SOLUTION_COLOR: &str = "enum.PuddleVisuals.SolutionColor";
/// Прототип лужи (`Spawn("Puddle")`).
pub const PUDDLE_PROTOTYPE: &str = "Puddle";
/// Испарение раз в секунду (`EvaporationCooldown`).
const EVAPORATION_COOLDOWN: f64 = 1.0;

fn splat() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Effects/Fluids/splat.ogg")
}
fn fifty() -> FixedPoint2 {
    FixedPoint2::new(50)
}
fn puddle_solution() -> String {
    "puddle".into()
}
fn default_slippery() -> f32 {
    5.5
}
fn splat_state() -> String {
    "splat".into()
}
fn one() -> FixedPoint2 {
    FixedPoint2::new(1)
}
fn sparkle() -> String {
    "PuddleSparkle".into()
}

/// Лужа (`PuddleComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Puddle {
    #[serde(default = "splat")]
    pub spill_sound: SoundSpecifier,
    #[serde(default = "fifty")]
    pub overflow_volume: FixedPoint2,
    #[serde(default = "puddle_solution", rename = "solution")]
    pub solution_name: String,
    #[serde(default = "default_slippery")]
    pub default_slippery: f32,
    #[serde(default = "splat_state")]
    pub puddle_state: String,
}

impl Default for Puddle {
    fn default() -> Self {
        Self {
            spill_sound: splat(),
            overflow_volume: fifty(),
            solution_name: puddle_solution(),
            default_slippery: default_slippery(),
            puddle_state: splat_state(),
        }
    }
}

/// Испаряется (`EvaporationComponent`). Время — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Evaporation {
    #[serde(skip)]
    pub next_tick: f64,
    #[serde(default = "one")]
    pub evaporation_amount: FixedPoint2,
    #[serde(default = "sparkle")]
    pub evaporation_effect: String,
}

impl Default for Evaporation {
    fn default() -> Self {
        Self {
            next_tick: 0.0,
            evaporation_amount: one(),
            evaporation_effect: sparkle(),
        }
    }
}

/// Блёстки высохшей лужи (`EvaporationSparkleComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct EvaporationSparkle;

/// Лужи без раствора — на удаление в конце такта (`_deletionQueue`): «возродиться» лужа может,
/// если за такт снова получила раствор.
#[derive(Resource, Debug, Default)]
struct DeletionQueue(BTreeSet<Entity>);

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

/// Раствор лужи: сущность и копия.
pub fn puddle_solution_of(world: &mut World, puddle: Entity) -> Option<(Entity, Solution)> {
    let name = world.get::<Puddle>(puddle)?.solution_name.clone();
    containers::solution_named(world, puddle, &name)
}

/// Объём лужи (`CurrentVolume`).
pub fn current_volume(world: &mut World, puddle: Entity) -> FixedPoint2 {
    puddle_solution_of(world, puddle).map_or(FixedPoint2::ZERO, |(_, s)| s.volume)
}

/// Испаряющиеся реагенты (`GetEvaporatingReagents`).
pub fn evaporating_reagents(catalog: &ReagentCatalog, solution: &Solution) -> Vec<String> {
    solution
        .reagent_prototypes()
        .into_iter()
        .filter(|(id, _)| {
            catalog
                .get(id)
                .is_some_and(|r| r.evaporation_speed > FixedPoint2::ZERO)
        })
        .map(|(id, _)| id)
        .collect()
}

/// Впитывающиеся реагенты (`GetAbsorbentReagents`).
pub fn absorbent_reagents(catalog: &ReagentCatalog, solution: &Solution) -> Vec<String> {
    solution
        .reagent_prototypes()
        .into_iter()
        .filter(|(id, _)| catalog.get(id).is_some_and(|r| r.absorbent))
        .map(|(id, _)| id)
        .collect()
}

fn total_of(solution: &Solution, ids: &[String]) -> FixedPoint2 {
    ids.iter().fold(FixedPoint2::ZERO, |sum, id| {
        sum + solution.prototype_quantity(id)
    })
}

/// Испарится ли целиком (`CanFullyEvaporate`).
pub fn can_fully_evaporate(catalog: &ReagentCatalog, solution: &Solution) -> bool {
    total_of(solution, &evaporating_reagents(catalog, solution)) == solution.volume
}

fn interpolate(a: Color, b: Color, t: f32) -> Color {
    Color::rgba(
        a.r + (b.r - a.r) * t,
        a.g + (b.g - a.g) * t,
        a.b + (b.b - a.b) * t,
        a.a + (b.a - a.a) * t,
    )
}

/// Цвет лужи (`UpdateAppearance`): без выделяющихся, прозрачность 0,7, затем выделяющиеся
/// проступают по доле.
pub fn puddle_color(catalog: &ReagentCatalog, solution: &Solution) -> Color {
    let standouts: Vec<&str> = catalog
        .ids()
        .filter(|id| catalog.get(id).is_some_and(|r| r.standsout))
        .collect();
    let mut color = solution.color_without(catalog, &standouts).with_alpha(0.7);
    for standout in standouts {
        let quantity = solution.prototype_quantity(standout);
        if quantity <= FixedPoint2::ZERO {
            continue;
        }
        let t = quantity.float() / solution.volume.float();
        let target = catalog.get(standout).map_or(Color::WHITE, |r| r.color);
        color = interpolate(color, target, t);
    }
    color
}

fn update_appearance(world: &mut World, puddle: Entity, solution: &Solution) {
    let overflow = world
        .get::<Puddle>(puddle)
        .map_or(fifty(), |p| p.overflow_volume);
    let catalog = crate::solution::reagents(world);
    let volume = solution.volume.float() / overflow.float();
    let color = puddle_color(&catalog, solution);
    world.set_appearance(puddle, PUDDLE_CURRENT_VOLUME, volume);
    world.set_appearance(puddle, PUDDLE_SOLUTION_COLOR, color.to_hex());
}

/// Скользкость по реагентам (`UpdateSlip`).
fn update_slip(world: &mut World, puddle: Entity, solution: &Solution) {
    if world
        .get::<crate::step_trigger::StepTrigger>(puddle)
        .is_none()
    {
        return;
    }
    if world
        .get::<crate::friction::TileFrictionModifier>(puddle)
        .is_none()
    {
        world.add_comp(
            puddle,
            crate::friction::TileFrictionModifier { modifier: 1.0 },
        );
    }
    if world.get::<crate::slippery::Slippery>(puddle).is_none() {
        world.add_comp(puddle, crate::slippery::Slippery::default());
    }
    let Some(component) = world.get::<Puddle>(puddle).cloned() else {
        return;
    };
    // Порог малой лужи — по виду: больше пяти пикселей.
    let small = FixedPoint2::from_f32(component.overflow_volume.float() * LOW_THRESHOLD);
    let set_friction = |world: &mut World, value: f32| {
        if let Some(mut modifier) = world.get_mut::<crate::friction::TileFrictionModifier>(puddle) {
            modifier.modifier = value;
        }
    };
    if solution.volume <= small {
        crate::step_trigger::set_active(world, puddle, false);
        set_friction(world, 1.0);
        if let Some(mut slip) = world.get_mut::<crate::slippery::Slippery>(puddle) {
            slip.slip_data.slip_friction = 1.0;
            slip.affects_sliding = false;
        }
        return;
    }
    let catalog = crate::solution::reagents(world);
    let (mut slippery_units, mut super_units) = (FixedPoint2::ZERO, FixedPoint2::ZERO);
    let (mut friction, mut trigger, mut launch) = (0.0f32, 0.0f32, 0.0f32);
    let (mut stun, mut knockdown) = (0.0f64, 0.0f64);
    for (id, quantity) in &solution.contents {
        let Some(reagent) = catalog.get(&id.prototype) else {
            continue;
        };
        let q = quantity.float();
        let required = reagent
            .slip_data
            .as_ref()
            .map_or(component.default_slippery, |s| s.required_slip_speed);
        trigger += q * required;
        friction += reagent.friction * q;
        let Some(slip) = &reagent.slip_data else {
            continue;
        };
        slippery_units += *quantity;
        launch += slip.launch_forwards_multiplier * q;
        stun += slip.stun_time * f64::from(q);
        knockdown += slip.knockdown_time * f64::from(q);
        if slip.super_slippery {
            super_units += *quantity;
        }
    }
    crate::step_trigger::set_active(world, puddle, slippery_units > small);
    let volume = solution.volume.float();
    let required = trigger / volume;
    crate::step_trigger::set_required_trigger_speed(world, puddle, required);
    let slip_friction = friction / volume;
    if let Some(mut slip) = world.get_mut::<crate::slippery::Slippery>(puddle) {
        slip.affects_sliding = true;
        slip.slip_data.required_slip_speed = required;
        // Делятся только на скользкий объём: 10 ед. смазки и 10 с 20 кетчупа скользят одинаково.
        if slippery_units > FixedPoint2::ZERO {
            let units = slippery_units.float();
            slip.slip_data.launch_forwards_multiplier = launch / units;
            slip.slip_data.stun_time = stun / f64::from(units);
            slip.slip_data.knockdown_time = knockdown / f64::from(units);
        }
        slip.slip_data.super_slippery = super_units >= small;
        slip.slip_data.slip_friction = slip_friction;
    }
    set_friction(world, slip_friction);
}

/// Вязкость замедляет (`UpdateSlow`).
fn update_slow(world: &mut World, puddle: Entity, solution: &Solution) {
    let catalog = crate::solution::reagents(world);
    let viscosity = solution
        .contents
        .iter()
        .filter_map(|(id, _)| catalog.get(&id.prototype))
        .fold(0.0f32, |max, r| max.max(r.viscosity));
    if viscosity > 0.0 {
        if world
            .get::<crate::speed_modifier_contacts::SpeedModifierContacts>(puddle)
            .is_none()
        {
            world.add_comp(
                puddle,
                crate::speed_modifier_contacts::SpeedModifierContacts::default(),
            );
        }
        let speed = 1.0 - viscosity;
        crate::speed_modifier_contacts::change_speed_modifiers(world, puddle, speed, speed);
    } else {
        crate::speed_modifier_contacts::remove_speed_modifier_contacts(world, puddle);
    }
}

/// Испаряется ли (`UpdateEvaporation`). Как в SS14: есть компонент — ничего не меняется.
fn update_evaporation(world: &mut World, puddle: Entity, solution: &Solution) {
    if world.get::<Evaporation>(puddle).is_some() {
        return;
    }
    let catalog = crate::solution::reagents(world);
    if total_of(solution, &evaporating_reagents(&catalog, solution)) > FixedPoint2::ZERO {
        let next_tick = now(world) + EVAPORATION_COOLDOWN;
        world.add_comp(
            puddle,
            Evaporation {
                next_tick,
                ..Evaporation::default()
            },
        );
    }
}

fn on_solution_changed(world: &mut World, puddle: Entity, event: &mut SolutionChanged) {
    let Some(name) = world.get::<Puddle>(puddle).map(|p| p.solution_name.clone()) else {
        return;
    };
    let Some(solution) = world
        .get::<SolutionComponent>(event.solution)
        .filter(|s| s.id == name)
        .map(|s| s.solution.clone())
    else {
        return;
    };
    if solution.volume <= FixedPoint2::ZERO {
        world
            .get_resource_or_insert_with(DeletionQueue::default)
            .0
            .insert(puddle);
        return;
    }
    world
        .get_resource_or_insert_with(DeletionQueue::default)
        .0
        .remove(&puddle);
    update_slip(world, puddle, &solution);
    update_slow(world, puddle, &solution);
    update_evaporation(world, puddle, &solution);
    update_appearance(world, puddle, &solution);
}

/// Испарение раз в секунду (`TickEvaporation`).
fn tick_evaporation(world: &mut World) {
    let time = now(world);
    let due: Vec<Entity> = world
        .query::<(Entity, &Evaporation, &Puddle)>()
        .iter(world)
        .filter(|(_, e, _)| e.next_tick <= time)
        .map(|(e, _, _)| e)
        .collect();
    let catalog = crate::solution::reagents(world);
    for puddle in due {
        let Some(evaporation) = world.get::<Evaporation>(puddle).cloned() else {
            continue;
        };
        if let Some(mut stored) = world.get_mut::<Evaporation>(puddle) {
            stored.next_tick += EVAPORATION_COOLDOWN;
        }
        let Some((soln, solution)) = puddle_solution_of(world, puddle) else {
            continue;
        };
        let speeds: Vec<(String, FixedPoint2)> = solution
            .reagent_prototypes()
            .into_iter()
            .filter_map(|(id, _)| {
                let speed = catalog.get(&id)?.evaporation_speed;
                (speed > FixedPoint2::ZERO).then_some((id, speed))
            })
            .collect();
        if speeds.is_empty() {
            continue;
        }
        // Несколько испаряющихся — средняя скорость на все.
        let total = speeds.iter().fold(FixedPoint2::ZERO, |s, (_, v)| s + *v);
        let speed = total / FixedPoint2::new(speeds.len() as i32);
        let proportions: Vec<(String, FixedPoint2)> = speeds
            .iter()
            .map(|(id, _)| {
                (
                    id.clone(),
                    solution.prototype_quantity(id) / solution.volume,
                )
            })
            .collect();
        let emptied = containers::modify(world, soln, |s, _| {
            for (id, factor) in &proportions {
                let tick = evaporation.evaporation_amount
                    * FixedPoint2::from_f32(EVAPORATION_COOLDOWN as f32)
                    * speed
                    * *factor;
                s.split_with_only(tick, &[id.as_str()]);
            }
            s.volume == FixedPoint2::ZERO
        })
        .unwrap_or(false);
        if emptied {
            if let Some(at) = world.coordinates(puddle) {
                let _ = world.spawn_attached(&evaporation.evaporation_effect, at);
            }
            world.queue_delete(puddle);
        }
    }
}

fn update(world: &mut World) {
    let queued = std::mem::take(&mut world.get_resource_or_insert_with(DeletionQueue::default).0);
    for puddle in queued {
        if world.get_entity(puddle).is_ok() {
            world.delete_entity(puddle);
        }
    }
    tick_evaporation(world);
}

// Разлив.

/// Добавить раствор в лужу (`TryAddSolution`).
pub fn try_add_solution(
    world: &mut World,
    puddle: Entity,
    added: &Solution,
    sound: bool,
    check_for_overflow: bool,
) -> bool {
    let Some(component) = world.get::<Puddle>(puddle).cloned() else {
        return false;
    };
    if added.volume == FixedPoint2::ZERO {
        return false;
    }
    let Some((soln, _)) = containers::ensure_solution(world, puddle, &component.solution_name)
    else {
        return false;
    };
    unlimited_capacity(world, soln);
    containers::add_solution(world, soln, added);
    if check_for_overflow && current_volume(world, puddle) > component.overflow_volume {
        world.ensure_comp::<ActiveEdgeSpreader>(puddle);
    }
    if sound {
        world.play_entity(&component.spill_sound, puddle, None);
    }
    true
}

/// Переполнило бы (`WouldOverflow`).
pub fn would_overflow(world: &mut World, puddle: Entity, solution: &Solution) -> bool {
    let Some(overflow) = world.get::<Puddle>(puddle).map(|p| p.overflow_volume) else {
        return false;
    };
    current_volume(world, puddle) + solution.volume > overflow
}

/// Снять излишек сверх переполнения (`GetOverflowSolution`).
pub fn take_overflow_solution(world: &mut World, puddle: Entity) -> Solution {
    let Some(overflow) = world.get::<Puddle>(puddle).map(|p| p.overflow_volume) else {
        return Solution::default();
    };
    let Some((soln, solution)) = puddle_solution_of(world, puddle) else {
        return Solution::default();
    };
    containers::split_solution(world, soln, solution.volume - overflow)
}

/// Лужа на клетке (`TryGetPuddle`).
pub fn puddle_at(world: &World, grid: Entity, tile: astrocore_map::TileCoord) -> Option<Entity> {
    world
        .get::<MapGrid>(grid)?
        .anchored_at(tile)
        .iter()
        .copied()
        .find(|e| world.get::<Puddle>(*e).is_some())
}

/// Разлить на клетку (`TrySpillAt(TileRef)`): реакции на тайле, затем в лужу.
pub fn try_spill_at_tile(
    world: &mut World,
    tile: TileRef,
    solution: &Solution,
    sound: bool,
    tile_react: bool,
) -> Option<Entity> {
    if solution.volume <= FixedPoint2::ZERO {
        return None;
    }
    // Пустая клетка и космос: в пустоту.
    if tile.tile.type_id == 0 || crate::atmos::is_space_tile(world, tile.tile.type_id) {
        return None;
    }
    world.get::<MapGrid>(tile.grid)?;
    let mut solution = solution.clone();
    if tile_react {
        crate::tile_reactions::do_tile_reactions(world, tile, &mut solution);
    }
    if solution.volume == FixedPoint2::ZERO {
        return None;
    }
    let anchored: Vec<Entity> = world
        .get::<MapGrid>(tile.grid)
        .map(|g| g.anchored_at(tile.coord).to_vec())
        .unwrap_or_default();
    for entity in anchored {
        // Блёстки высохшей лужи уходят.
        if world.get::<EvaporationSparkle>(entity).is_some() {
            world.queue_delete(entity);
            continue;
        }
        if world.get::<Puddle>(entity).is_none() {
            continue;
        }
        if try_add_solution(world, entity, &solution, sound, true) {
            world.ensure_comp::<ActiveEdgeSpreader>(entity);
        }
        return Some(entity);
    }
    let at = EntityCoordinates::new(tile.grid, tile.coord.center());
    let puddle = world.spawn_attached(PUDDLE_PROTOTYPE, at).ok()?;
    world.ensure_comp::<Puddle>(puddle);
    if try_add_solution(world, puddle, &solution, sound, true) {
        world.ensure_comp::<ActiveEdgeSpreader>(puddle);
    }
    Some(puddle)
}

/// Разлить в точке карты (`TrySpillAt(EntityCoordinates)`).
pub fn try_spill_at(
    world: &mut World,
    at: MapCoordinates,
    solution: &Solution,
    sound: bool,
) -> Option<Entity> {
    if solution.volume == FixedPoint2::ZERO {
        return None;
    }
    let tile = world.tile_at(at)?;
    try_spill_at_tile(world, tile, solution, sound, true)
}

/// Разлить под сущностью (`TrySpillAt(EntityUid)`).
pub fn try_spill_at_entity(
    world: &mut World,
    entity: Entity,
    solution: &Solution,
    sound: bool,
) -> Option<Entity> {
    let at = world.map_coordinates(entity)?;
    try_spill_at(world, at, solution, sound)
}

/// Брызги (`TrySplashSpillAt`): весь раствор уходит; каждому реагирующему рядом — 5–30 %
/// касанием, остальное — лужей.
pub fn try_splash_spill_at(
    world: &mut World,
    entity: Entity,
    at: MapCoordinates,
    solution: &mut Solution,
    sound: bool,
    user: Option<Entity>,
) -> Option<Entity> {
    if solution.volume == FixedPoint2::ZERO {
        return None;
    }
    let mut spilled = solution.split(solution.volume);
    let reactive: Vec<Entity> = crate::singularity::entities_in_range_at(world, at, 1.0, None)
        .into_iter()
        .filter(|e| world.get::<crate::reactive::Reactive>(*e).is_some())
        .collect();
    for owner in reactive {
        let fraction = 0.05 + crate::random::random(world).next_f32() * 0.25;
        let split = spilled.split(FixedPoint2::from_f32(spilled.volume.float() * fraction));
        if let Some(user) = user {
            let text = format!(
                "{} threw {} which splashed a solution onto {}",
                astrocore_loc::EntityNameWorldExt::entity_name(world, user),
                astrocore_loc::EntityNameWorldExt::entity_name(world, entity),
                astrocore_loc::EntityNameWorldExt::entity_name(world, owner)
            );
            crate::admin_logs::add_admin_log(
                world,
                crate::admin_logs::LogType::Landed,
                crate::admin_logs::LogImpact::Low,
                &text,
                &[],
                &[],
            );
        }
        crate::reactive::do_entity_reaction(world, owner, &split, ReactionMethod::Touch);
        let text = loc(
            world,
            "spill-land-spilled-on-other",
            &[
                (
                    "spillable",
                    astrocore_loc::EntityNameWorldExt::entity_name(world, entity).into(),
                ),
                (
                    "target",
                    astrocore_loc::EntityNameWorldExt::entity_name(world, owner).into(),
                ),
            ],
        );
        world.popup_entity(&text, owner, PopupType::SmallCaution);
    }
    try_spill_at(world, at, &spilled, sound)
}

/// Растекание излишка (`OnPuddleSpread`).
fn on_spread(world: &mut World, puddle: Entity, event: &mut SpreadNeighbors) {
    let mut overflow = take_overflow_solution(world, puddle);
    if overflow.volume == FixedPoint2::ZERO {
        world.remove_comp::<ActiveEdgeSpreader>(puddle);
        return;
    }
    // Сначала — на свободные клетки, даже с малым остатком, чтобы раствор не плескался
    // внутри лужи.
    if !event.neighbor_free_tiles.is_empty() && event.updates > 0 {
        crate::random::shuffle(world, &mut event.neighbor_free_tiles);
        let each = overflow.volume / FixedPoint2::new(event.neighbor_free_tiles.len() as i32);
        for tile in event.neighbor_free_tiles.clone() {
            let split = overflow.split(each);
            try_spill_at_tile(world, tile, &split, false, true);
            event.updates -= 1;
            if event.updates <= 0 {
                break;
            }
        }
        world.remove_comp::<ActiveEdgeSpreader>(puddle);
        return;
    }
    let catalog = crate::solution::reagents(world);
    let resolve = |world: &mut World| -> Vec<(Entity, FixedPoint2, FixedPoint2)> {
        let mut list: Vec<(Entity, FixedPoint2, FixedPoint2)> = event
            .neighbors
            .iter()
            .filter_map(|n| {
                let overflow = world.get::<Puddle>(*n)?.overflow_volume;
                let (_, solution) = puddle_solution_of(world, *n)?;
                // Как в SS14: на целиком испаряющуюся лужу не переливается.
                (!can_fully_evaporate(&catalog, &solution)).then_some((
                    *n,
                    solution.volume,
                    overflow,
                ))
            })
            .collect();
        list.sort_by_key(|n| n.1);
        list
    };
    // Затем — в соседние лужи, где есть место до переполнения.
    if !event.neighbors.is_empty() {
        for (neighbor, volume, neighbor_overflow) in resolve(world) {
            // Вода не течёт вверх.
            if volume >= overflow.volume + neighbor_overflow {
                continue;
            }
            let remaining = neighbor_overflow - volume;
            if remaining <= FixedPoint2::ZERO {
                continue;
            }
            // И не наливает горку.
            if volume + remaining >= overflow.volume + neighbor_overflow {
                continue;
            }
            let split = overflow.split(remaining);
            if !add_to_puddle(world, neighbor, &split) {
                continue;
            }
            event.updates -= 1;
            world.ensure_comp::<ActiveEdgeSpreader>(neighbor);
            if event.updates <= 0 {
                break;
            }
        }
        if overflow.volume == FixedPoint2::ZERO {
            world.remove_comp::<ActiveEdgeSpreader>(puddle);
            return;
        }
    }
    // Потом — к среднему уровню округи.
    if overflow.volume > FixedPoint2::ZERO && !event.neighbors.is_empty() && event.updates > 0 {
        let neighbors = resolve(world);
        let total = neighbors.iter().fold(FixedPoint2::ZERO, |s, n| s + n.1);
        let count = FixedPoint2::new(event.neighbors.len() as i32 + 1);
        for (neighbor, volume, neighbor_overflow) in neighbors {
            // Как в SS14: «уровень источника» — по переполнению соседа.
            let source = overflow.volume + neighbor_overflow;
            if volume >= source {
                continue;
            }
            let ideal = (total + overflow.volume + neighbor_overflow) / count;
            if ideal > source {
                continue;
            }
            let spill = ideal - volume;
            if spill < FixedPoint2::ZERO {
                continue;
            }
            let split = overflow.split(spill);
            if !add_to_puddle(world, neighbor, &split) {
                continue;
            }
            world.ensure_comp::<ActiveEdgeSpreader>(neighbor);
            event.updates -= 1;
            if event.updates <= 0 {
                break;
            }
        }
    }
    // Остаток — обратно.
    add_to_puddle(world, puddle, &overflow);
}

/// В SS14 вместимость раствора лужи по данным 0, и `AddSolution` с `UpdateChemicals` её
/// соблюдают, но лужи раствор принимают (`FluidSpillTest` ждёт в луже 100 ед.); здесь раствор
/// лужи — без ограничения вместимости.
fn unlimited_capacity(world: &mut World, soln: Entity) {
    if let Some(mut component) = world.get_mut::<SolutionComponent>(soln)
        && component.solution.max_volume == FixedPoint2::ZERO
    {
        component.solution.max_volume = FixedPoint2::MAX;
    }
}

/// В соседнюю лужу (`TryAddSolution` раствора).
fn add_to_puddle(world: &mut World, puddle: Entity, solution: &Solution) -> bool {
    let Some((soln, _)) = puddle_solution_of(world, puddle) else {
        return false;
    };
    unlimited_capacity(world, soln);
    containers::try_add_solution(world, soln, solution)
}

fn on_examined(world: &mut World, puddle: Entity, event: &mut Examined) {
    if world
        .get::<crate::step_trigger::StepTrigger>(puddle)
        .is_some_and(|s| s.active)
    {
        event.push_markup(
            loc(world, "puddle-component-examine-is-slippery-text", &[]),
            0,
        );
    }
    let catalog = crate::solution::reagents_of(world);
    let solution = world
        .get::<Puddle>(puddle)
        .and_then(|p| {
            containers::enumerate_solutions(world, puddle)
                .into_iter()
                .find(|(n, _)| *n == p.solution_name)
        })
        .and_then(|(_, soln)| containers::solution(world, soln).cloned());
    let key = match (world.get::<Evaporation>(puddle).is_some(), solution) {
        (true, Some(solution)) if can_fully_evaporate(&catalog, &solution) => {
            "puddle-component-examine-evaporating"
        }
        (true, Some(solution))
            if total_of(&solution, &evaporating_reagents(&catalog, &solution))
                > FixedPoint2::ZERO =>
        {
            "puddle-component-examine-evaporating-partial"
        }
        _ => "puddle-component-examine-evaporating-no",
    };
    event.push_markup(loc(world, key, &[]), 0);
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Puddle>();
    world.register_data_component::<Evaporation>();
    world.register_data_component::<EvaporationSparkle>();
    world.subscribe::<Puddle, Examined>(on_examined);
    if !side.is_server() {
        return;
    }
    world.subscribe::<Puddle, SolutionChanged>(on_solution_changed);
    world.subscribe::<Evaporation, MapInit>(|world, puddle, _| {
        let next = now(world) + EVAPORATION_COOLDOWN;
        if let Some(mut evaporation) = world.get_mut::<Evaporation>(puddle) {
            evaporation.next_tick = next;
        }
    });
    world.subscribe::<Puddle, AnchorStateChanged>(|world, puddle, event| {
        if !event.anchored && !event.detaching {
            world.queue_delete(puddle);
        }
    });
    world.subscribe_broadcast::<TileChanged>(|world, event| {
        let grid = event.grid;
        for change in event.changes.clone() {
            if !crate::atmos::is_space_tile(world, change.new.type_id) {
                continue;
            }
            if let Some(puddle) = puddle_at(world, grid, change.coord) {
                world.queue_delete(puddle);
            }
        }
    });
    world.subscribe::<Puddle, SpreadNeighbors>(on_spread);
    // Упал лицом в лужу (`OnPuddleSlip`).
    world.subscribe::<Puddle, crate::slippery::Slip>(|world, puddle, event| {
        let slipped = event.slipped;
        if world.get::<crate::reactive::Reactive>(slipped).is_none()
            || world.get::<crate::slippery::Sliding>(slipped).is_some()
        {
            return;
        }
        if !crate::random::random(world).prob(0.5) {
            return;
        }
        let Some((soln, solution)) = puddle_solution_of(world, puddle) else {
            return;
        };
        let text = loc(
            world,
            "puddle-component-slipped-touch-reaction",
            &[(
                "puddle",
                astrocore_loc::EntityNameWorldExt::entity_name(world, puddle).into(),
            )],
        );
        world.popup_entity_for(&text, slipped, slipped, PopupType::SmallCaution);
        let split = containers::split_solution(
            world,
            soln,
            FixedPoint2::from_f32(solution.volume.float() * 0.15),
        );
        crate::reactive::do_entity_reaction(world, slipped, &split, ReactionMethod::Touch);
    });
    world.add_game_systems(Update, update);
}

#[cfg(test)]
pub(crate) mod tests;
