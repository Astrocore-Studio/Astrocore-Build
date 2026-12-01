//! Удары гридов: при начале касания двух гридов для каждой точки касания — скорость
//! сближения вдоль нормали и «приведённая» масса; слабый удар пропускается, иначе звук
//! удара (громкость по скорости), и, если удары включены и не оба грида неуязвимы, —
//! энергия по массе тайлов и сущностей в круге у точки, замедление каждого грида к общей
//! скорости неупругого удара, урон и отбрасывание всего на тайлах в радиусе, разрушение
//! тайлов, искры, а при заметном толчке — падение и отбрасывание всех непристёгнутых на
//! гриде. Образец — `ShuttleSystem.Impact` (`OnShuttleCollide`, `DoGridImpact`,
//! `ThrowEntitiesOnGrid`, `GetRegionMass`, `ProcessImpactZone`, `ProcessTileBatch`,
//! `ProcessBrokenTilesAndSparks`, `CheckShouldLog`), cvar `shuttle.impact.*` SS14 @ 2f4a2aad.
//!
//! Как в SS14: нулевая разница скоростей даёт не число и удар пропускается; круг тайлов —
//! вокруг угла клетки касания; масса удара берётся у фикстуры — у нас у тайлов грида
//! плотность 800 на тайл (`TILE_DENSITY_MULTIPLIER`), энергия не делится между точками;
//! `shuttle.impact.mass_bias` читается, но не используется.
//! Отличие: сущности клетки — прямые дети грида, чьё место в этой клетке (в SS14 — по
//! пересечению фикстур с последующей проверкой центра).
//! Нет пока: удержания магнитными ботинками (`MovedByPressure` выключен) — вместе с ними.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use astrocore_audio::{AudioParams, AudioWorldExt, SoundSpecifier};
use astrocore_console::{CVarDef, CVarFlags, ConfigWorldExt};
use astrocore_ecs::{EventWorldExt, GameTime};
use astrocore_map::{
    EntityCoordinates, MapCoordinates, MapGrid, MapWorldExt, SpawnWorldExt, Tile, TileCoord,
    Transform, TransformWorldExt,
};
use astrocore_math::Vec2;
use astrocore_physics::{Physics, PhysicsWorldExt, StartCollide};
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;

use super::shuttle::{Shuttle, TILE_DENSITY_MULTIPLIER};
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::damage::{DamageSpecifier, DamageableWorldExt};
use crate::fixed_point::FixedPoint2;

pub const IMPACT_ENABLED: CVarDef<bool> = CVarDef::new(
    "shuttle.impact.enabled",
    true,
    CVarFlags::SERVERONLY,
    "Ломают ли удары гридов тайлы и бьют ли то, что на них.",
);
pub const MINIMUM_IMPACT_INERTIA: CVarDef<f32> = CVarDef::new(
    "shuttle.impact.minimum_inertia",
    5.0 * 80_000.0,
    CVarFlags::SERVERONLY,
    "Наименьший импульс удара.",
);
pub const MINIMUM_IMPACT_VELOCITY: CVarDef<f32> = CVarDef::new(
    "shuttle.impact.minimum_velocity",
    15.0,
    CVarFlags::SERVERONLY,
    "Наименьшая скорость удара.",
);
pub const TILE_BREAK_ENERGY_MULTIPLIER: CVarDef<f32> = CVarDef::new(
    "shuttle.impact.tile_break_energy",
    3000.0,
    CVarFlags::SERVERONLY,
    "Энергия на единицу массы тайла, чтобы его сломать.",
);
pub const IMPACT_DAMAGE_MULTIPLIER: CVarDef<f32> = CVarDef::new(
    "shuttle.impact.damage_multiplier",
    0.00005,
    CVarFlags::SERVERONLY,
    "Урон на единицу энергии удара.",
);
pub const IMPACT_STRUCTURAL_DAMAGE: CVarDef<f32> = CVarDef::new(
    "shuttle.impact.structural_damage",
    5.0,
    CVarFlags::SERVERONLY,
    "Во сколько раз структурный урон больше тупого.",
);
pub const SPARK_ENERGY: CVarDef<f32> = CVarDef::new(
    "shuttle.impact.spark_energy",
    2_000_000.0,
    CVarFlags::SERVERONLY,
    "С какой энергии летят искры.",
);
pub const IMPACT_RADIUS: CVarDef<f32> = CVarDef::new(
    "shuttle.impact.radius",
    4.0,
    CVarFlags::SERVERONLY,
    "Наибольший радиус удара.",
);
pub const IMPACT_SLOWDOWN: CVarDef<f32> = CVarDef::new(
    "shuttle.impact.slowdown",
    8.0,
    CVarFlags::SERVERONLY,
    "Насколько удар тормозит грид.",
);
pub const IMPACT_MIN_THROW_VELOCITY: CVarDef<f32> = CVarDef::new(
    "shuttle.impact.min_throw_velocity",
    1.0,
    CVarFlags::SERVERONLY,
    "С какого толчка непристёгнутых сбивает и бросает.",
);
pub const IMPACT_MASS_BIAS: CVarDef<f32> = CVarDef::new(
    "shuttle.impact.mass_bias",
    0.65,
    CVarFlags::SERVERONLY,
    "Смещение массы удара (не используется, как в SS14).",
);
pub const IMPACT_INERTIA_SCALING: CVarDef<f32> = CVarDef::new(
    "shuttle.impact.inertia_scaling",
    0.5,
    CVarFlags::SERVERONLY,
    "Степень, в которой масса гридов усиливает удар.",
);

const SPARK_CHANCE: f32 = 0.2;
/// Масса шаттла, при которой удар не усиливается и не ослабляется: 100 тайлов.
const BASE_SHUTTLE_MASS: f32 = 100.0 * TILE_DENSITY_MULTIPLIER;
const MIN_IMPULSE_VELOCITY: f32 = 0.07;
const ADMIN_LOG_SPACING: Duration = Duration::from_secs(3);
const SPARK_EFFECT: &str = "EffectSparks";
const PLATING: &str = "Plating";
/// Разброс высоты звука (`SharedContentAudioSystem.DefaultVariation`).
const DEFAULT_VARIATION: f32 = 0.05;

/// Когда грид ударился в последний раз (`_impactedAt`).
#[derive(Resource, Debug, Default)]
pub struct ImpactedAt(pub HashMap<Entity, Duration>);

/// Кэш масс тайлов (`ContentTileDefinition.Mass`) по номеру тайла.
#[derive(Resource, Debug, Default)]
struct TileMasses(HashMap<u16, f32>);

/// Масса тайла (`ContentTileDefinition.Mass`, по умолчанию 800).
pub fn tile_mass(world: &mut World, type_id: u16) -> f32 {
    if let Some(mass) = world
        .get_resource::<TileMasses>()
        .and_then(|cache| cache.0.get(&type_id))
    {
        return *mass;
    }
    let id = world
        .get_resource::<astrocore_map::TileDefinitions>()
        .and_then(|defs| defs.get(type_id))
        .map(|def| def.id.clone());
    let mass = id
        .and_then(|id| {
            let prototypes = world.get_resource::<astrocore_prototypes::Prototypes>()?;
            let node = prototypes.resolved_node("tile", &id)?;
            node.get("mass")?.as_str()?.parse::<f32>().ok()
        })
        .unwrap_or(TILE_DENSITY_MULTIPLIER);
    world
        .get_resource_or_insert_with(TileMasses::default)
        .0
        .insert(type_id, mass);
    mass
}

fn plating_mass(world: &mut World) -> f32 {
    let id = world
        .get_resource::<astrocore_map::TileDefinitions>()
        .and_then(|defs| defs.by_id(PLATING))
        .map(|def| def.type_id);
    match id {
        Some(id) => tile_mass(world, id),
        None => TILE_DENSITY_MULTIPLIER,
    }
}

/// Скорость точки тела (`GetLinearVelocity` у точки).
fn velocity_at(world: &World, entity: Entity, world_point: Vec2) -> Vec2 {
    let Some(body) = world.get::<Physics>(entity) else {
        return Vec2::ZERO;
    };
    let Some(at) = world.world_transform(entity) else {
        return body.linear_velocity;
    };
    let center = at.to_world(body.local_center);
    let r = world_point - center;
    body.linear_velocity + Vec2::new(-body.angular_velocity * r.y, body.angular_velocity * r.x)
}

/// Клетки грида, чей квадрат задевает круг вокруг угла клетки (`GetLocalTilesIntersecting`
/// с `Circle(centerTile, radius)`), без пустых.
fn tiles_around(world: &World, grid: Entity, center: TileCoord, radius: f32) -> Vec<TileCoord> {
    let Some(map_grid) = world.get::<MapGrid>(grid) else {
        return Vec::new();
    };
    let origin = Vec2::new(center.x as f32, center.y as f32);
    let (low, high) = (
        (origin - Vec2::splat(radius)).floor(),
        (origin + Vec2::splat(radius)).ceil(),
    );
    let mut cells = Vec::new();
    for x in low.x as i32..high.x as i32 {
        for y in low.y as i32..high.y as i32 {
            let nearest = Vec2::new(
                origin.x.clamp(x as f32, x as f32 + 1.0),
                origin.y.clamp(y as f32, y as f32 + 1.0),
            );
            let cell = TileCoord::new(x, y, center.z);
            if (nearest - origin).length() <= radius && !map_grid.tile(cell).is_empty() {
                cells.push(cell);
            }
        }
    }
    cells
}

/// Прямые дети грида по клеткам.
fn entities_by_tile(world: &mut World, grid: Entity) -> HashMap<TileCoord, Vec<Entity>> {
    let mut found: Vec<(Entity, TileCoord)> = world
        .query::<(Entity, &Transform)>()
        .iter(world)
        .filter(|(entity, _)| world.parent(*entity) == Some(grid))
        .map(|(entity, transform)| {
            (
                entity,
                TileCoord::containing(transform.local_position(), transform.level()),
            )
        })
        .collect();
    found.sort_by_key(|(entity, _)| *entity);
    let mut map: HashMap<TileCoord, Vec<Entity>> = HashMap::new();
    for (entity, cell) in found {
        map.entry(cell).or_default().push(entity);
    }
    map
}

/// Масса тайлов и сущностей в круге (`GetRegionMass`) и число тайлов.
fn region_mass(world: &mut World, grid: Entity, center: TileCoord, radius: f32) -> (f32, usize) {
    let cells = tiles_around(world, grid, center, radius);
    let by_tile = entities_by_tile(world, grid);
    let mut counted: HashSet<Entity> = HashSet::new();
    let mut mass = 0.0;
    for cell in &cells {
        let type_id = world
            .get::<MapGrid>(grid)
            .map_or(0, |map_grid| map_grid.tile(*cell).type_id);
        mass += tile_mass(world, type_id);
        for entity in by_tile.get(cell).into_iter().flatten() {
            if counted.insert(*entity)
                && let Some(body) = world.get::<Physics>(*entity)
            {
                mass += body.mass;
            }
        }
    }
    (mass, cells.len())
}

/// Можно ли снова писать в журнал об ударе грида (`CheckShouldLog`).
fn should_log(world: &World, grid: Entity, now: Duration) -> bool {
    world
        .get_resource::<ImpactedAt>()
        .and_then(|at| at.0.get(&grid))
        .is_none_or(|last| now >= *last + ADMIN_LOG_SPACING)
}

fn now(world: &World) -> Duration {
    world
        .get_resource::<GameTime>()
        .map(GameTime::cur_time)
        .unwrap_or_default()
}

/// Начало касания гридов (`OnShuttleCollide`).
fn on_shuttle_collide(world: &mut World, uid: Entity, event: &StartCollide) {
    let (ours, other) = (event.our_entity, event.other_entity);
    if world.get_entity(ours).is_err() || world.get_entity(other).is_err() {
        return;
    }
    if world.get::<MapGrid>(ours).is_none() || world.get::<MapGrid>(other).is_none() {
        return;
    }
    let Some(own) = world.get::<Shuttle>(uid).cloned() else {
        return;
    };
    let mut self_immune = own.invulnerable;
    let mut other_immune = own.harmless;
    if let Some(theirs) = world.get::<Shuttle>(other) {
        self_immune |= theirs.harmless;
        other_immune |= theirs.invulnerable;
    }
    let Some(map) = world.get::<Transform>(ours).and_then(Transform::map) else {
        return;
    };
    let our_mass = world.get::<Physics>(ours).map_or(0.0, |b| b.mass);
    let other_mass_total = world.get::<Physics>(other).map_or(0.0, |b| b.mass);
    let min_velocity = world.cvar(&MINIMUM_IMPACT_VELOCITY);
    let min_inertia = world.cvar(&MINIMUM_IMPACT_INERTIA);
    let enabled = world.cvar(&IMPACT_ENABLED);
    let radius = world.cvar(&IMPACT_RADIUS);
    let tile_break = world.cvar(&TILE_BREAK_ENERGY_MULTIPLIER);
    let inertia_scaling = world.cvar(&IMPACT_INERTIA_SCALING);
    for &world_point in &event.world_points {
        let (Some(our_at), Some(other_at)) =
            (world.world_transform(ours), world.world_transform(other))
        else {
            return;
        };
        let our_point = our_at.to_local(world_point);
        let other_point = other_at.to_local(world_point);
        let our_velocity = velocity_at(world, ours, world_point);
        let other_velocity = velocity_at(world, other, world_point);
        let top_diff = our_velocity - other_velocity;
        let mut jungle_diff = top_diff.length();
        let dot = top_diff
            .normalize()
            .dot(event.world_normal.normalize())
            .abs();
        jungle_diff *= dot;
        let effective_inertia_mult = our_mass * other_mass_total / (our_mass + other_mass_total);
        let effective_inertia = jungle_diff * effective_inertia_mult;
        if jungle_diff < min_velocity && effective_inertia < min_inertia || jungle_diff.is_nan() {
            continue;
        }
        let volume = 10f32.min(jungle_diff.powf(0.5) - 5.0);
        let sound = SoundSpecifier::collection("ShuttleImpactSound").with_params(AudioParams {
            volume,
            variation: Some(DEFAULT_VARIATION),
            ..AudioParams::default()
        });
        if let Some(map_id) = world.get::<astrocore_map::Map>(map).map(|m| m.id) {
            let at = MapCoordinates {
                map: map_id,
                position: world_point,
                z: our_at.level,
            };
            world.play_at(&sound, at, None);
        }
        if !enabled || self_immune && other_immune {
            continue;
        }
        let our_level = our_at.level;
        let other_level = other_at.level;
        let our_tile = TileCoord::new(
            our_point.x.floor() as i32,
            our_point.y.floor() as i32,
            our_level - world.get::<Transform>(ours).map_or(0, Transform::level),
        );
        let other_tile = TileCoord::new(
            other_point.x.floor() as i32,
            other_point.y.floor() as i32,
            other_level - world.get::<Transform>(other).map_or(0, Transform::level),
        );
        let (region_ours, our_tiles) = region_mass(world, ours, our_tile, radius);
        let (region_other, other_tiles) = region_mass(world, other, other_tile, radius);
        if our_tiles == 0 || other_tiles == 0 {
            continue;
        }
        // E = MV²/2.
        let energy_mult = jungle_diff.powi(2) / 2.0;
        let our_mass_dr = (region_other / region_ours).max(1.0);
        let other_mass_dr = (region_ours / region_other).max(1.0);
        let inertia_mult = (effective_inertia_mult / BASE_SHUTTLE_MASS).powf(inertia_scaling);
        let to_us = region_other * energy_mult * inertia_mult * our_mass_dr;
        let to_other = region_ours * energy_mult * inertia_mult * other_mass_dr;
        let plating = plating_mass(world);
        let impact = if to_us + to_other > 2.0 * tile_break * plating {
            LogImpact::Extreme
        } else {
            LogImpact::High
        };
        let time = now(world);
        if should_log(world, ours, time) && should_log(world, other, time) {
            let text = format!(
                "Shuttle impact of {ours:?} with {other:?} at {:.1},{:.1}",
                world_point.x, world_point.y
            );
            add_admin_log(world, LogType::ShuttleImpact, impact, &text, &[], &[]);
        }
        let mut impacted = world.get_resource_or_insert_with(ImpactedAt::default);
        impacted.0.insert(ours, time);
        impacted.0.insert(other, time);
        // Замедление — по массе областей: решётка тормозит слабее стены.
        let total = our_velocity * region_ours + other_velocity * region_other;
        let inelastic = total / (region_ours + region_other);
        do_grid_impact(
            world,
            ours,
            inelastic,
            our_velocity,
            our_tile,
            our_tiles,
            to_us,
            !self_immune,
        );
        do_grid_impact(
            world,
            other,
            inelastic,
            other_velocity,
            other_tile,
            other_tiles,
            to_other,
            !other_immune,
        );
    }
}

/// Удар по одному гриду (`DoGridImpact`).
#[allow(clippy::too_many_arguments)]
fn do_grid_impact(
    world: &mut World,
    grid: Entity,
    inelastic: Vec2,
    velocity: Vec2,
    tile: TileCoord,
    tiles: usize,
    energy: f32,
    destructive: bool,
) {
    let Some(mass) = world.get::<Physics>(grid).map(|body| body.mass) else {
        return;
    };
    let impact_radius = world.cvar(&IMPACT_RADIUS);
    let tile_break = world.cvar(&TILE_BREAK_ENERGY_MULTIPLIER);
    let slowdown = world.cvar(&IMPACT_SLOWDOWN);
    let plating = plating_mass(world);
    let radius = impact_radius.min((energy / tile_break / plating).sqrt());
    // Плотность фикстуры грида — плотность тайлов.
    let density = TILE_DENSITY_MULTIPLIER;
    let t = (slowdown * tiles as f32 * density / mass).min(1.0);
    let post = velocity.lerp(inelastic, t);
    let delta_v = post - velocity;
    world.apply_linear_impulse(grid, delta_v * mass);
    if destructive {
        process_impact_zone(world, grid, tile, energy, delta_v.normalize(), radius);
    }
    if delta_v.length() > MIN_IMPULSE_VELOCITY {
        throw_entities_on_grid(world, grid, -delta_v);
    }
}

/// Сбить и бросить всех непристёгнутых на гриде (`ThrowEntitiesOnGrid`).
fn throw_entities_on_grid(world: &mut World, grid: Entity, direction: Vec2) {
    let knockdown = Duration::from_secs(5);
    let min = world.cvar(&IMPACT_MIN_THROW_VELOCITY);
    let mut bodies: Vec<(Entity, f32)> = world
        .query::<(Entity, &Physics, &Transform)>()
        .iter(world)
        .filter(|(_, body, transform)| {
            transform.grid() == Some(grid) && body.body_type != astrocore_physics::BodyType::Static
        })
        .map(|(entity, body, _)| (entity, body.mass))
        .collect();
    bodies.retain(|(entity, _)| *entity != grid);
    bodies.sort_by_key(|(entity, _)| *entity);
    for (entity, mass) in bodies {
        if crate::buckle::is_buckled(world, entity) {
            continue;
        }
        if direction.length_squared() > min * min {
            if world.get::<crate::stun::Crawler>(entity).is_some() {
                crate::stun::try_knockdown(world, entity, Some(knockdown), true, true, true, false);
            }
            crate::throwing::try_throw(world, entity, direction, direction.length(), None, false);
        } else {
            world.apply_linear_impulse(entity, direction * mass);
        }
    }
}

/// Урон, отбрасывание и разрушение тайлов вокруг точки удара (`ProcessImpactZone`).
fn process_impact_zone(
    world: &mut World,
    grid: Entity,
    center: TileCoord,
    energy: f32,
    direction: Vec2,
    radius: f32,
) {
    let damage_multiplier = world.cvar(&IMPACT_DAMAGE_MULTIPLIER);
    let structural = world.cvar(&IMPACT_STRUCTURAL_DAMAGE);
    let spark_energy = world.cvar(&SPARK_ENERGY);
    let tile_break = world.cvar(&TILE_BREAK_ENERGY_MULTIPLIER);
    let cells: Vec<(TileCoord, f32, f32)> = tiles_around(world, grid, center, radius)
        .into_iter()
        .map(|cell| {
            let distance = Vec2::new((center.x - cell.x) as f32, (center.y - cell.y) as f32);
            let factor = 1.0 - distance.length() / (radius + 1.0);
            (cell, energy * factor, factor)
        })
        .collect();
    let by_tile = entities_by_tile(world, grid);
    let mut broken: Vec<TileCoord> = Vec::new();
    let mut sparks: Vec<TileCoord> = Vec::new();
    for (cell, tile_energy, factor) in cells {
        let mut can_break = true;
        for &entity in by_tile.get(&cell).into_iter().flatten() {
            if world.get_entity(entity).is_err() {
                continue;
            }
            if world.get::<crate::damage::Damageable>(entity).is_some() {
                let scaled = tile_energy * damage_multiplier;
                let damage = DamageSpecifier::new([
                    ("Blunt", FixedPoint2::from_f32(scaled)),
                    ("Structural", FixedPoint2::from_f32(scaled * structural)),
                ]);
                world.change_damage(entity, &damage, false, true, None);
            }
            if world.get_entity(entity).is_err() {
                continue;
            }
            let Some(body_type) = world.get::<Physics>(entity).map(|body| body.body_type) else {
                continue;
            };
            let impassable = world
                .get::<astrocore_physics::Fixtures>(entity)
                .is_some_and(|f| {
                    f.fixtures
                        .values()
                        .any(|fixture| fixture.layer.0 & crate::content::groups::IMPASSABLE != 0)
                });
            // Под целыми стенами тайл не ломается.
            if body_type == astrocore_physics::BodyType::Static && impassable {
                can_break = false;
            } else {
                let throw = direction * factor;
                crate::throwing::try_throw(world, entity, throw, throw.length(), None, false);
            }
        }
        if tile_energy > spark_energy
            && factor > 0.7
            && crate::random::random(world).next_f32() < SPARK_CHANCE
        {
            sparks.push(cell);
        }
        if !can_break {
            continue;
        }
        let type_id = world
            .get::<MapGrid>(grid)
            .map_or(0, |map_grid| map_grid.tile(cell).type_id);
        if tile_energy > tile_mass(world, type_id) * tile_break {
            broken.push(cell);
        }
    }
    // `ProcessBrokenTilesAndSparks`.
    world.set_tiles(grid, broken.into_iter().map(|cell| (cell, Tile::EMPTY)));
    if world.get_entity(grid).is_err() {
        return;
    }
    for cell in sparks {
        let at = EntityCoordinates::new(grid, Vec2::new(cell.x as f32 + 0.5, cell.y as f32 + 0.5));
        let _ = world.spawn_attached(SPARK_EFFECT, at);
    }
}

pub(super) fn install(world: &mut World) {
    for cvar in [
        &MINIMUM_IMPACT_INERTIA,
        &MINIMUM_IMPACT_VELOCITY,
        &TILE_BREAK_ENERGY_MULTIPLIER,
        &IMPACT_DAMAGE_MULTIPLIER,
        &IMPACT_STRUCTURAL_DAMAGE,
        &SPARK_ENERGY,
        &IMPACT_RADIUS,
        &IMPACT_SLOWDOWN,
        &IMPACT_MIN_THROW_VELOCITY,
        &IMPACT_MASS_BIAS,
        &IMPACT_INERTIA_SCALING,
    ] {
        world.register_cvar(cvar);
    }
    world.register_cvar(&IMPACT_ENABLED);
    world.init_resource::<ImpactedAt>();
    world.subscribe::<Shuttle, StartCollide>(|world, uid, event| {
        on_shuttle_collide(world, uid, event);
    });
}
