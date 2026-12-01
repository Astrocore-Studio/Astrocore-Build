//! Вид взрыва, взрывчатка, защита от взрывов, сила и радиус, стойкость преград.
//! Образец — `ExplosionPrototype`, `ExplosiveComponent`, `ExplosionResistanceComponent`,
//! `ExplosionSystem` (`RadiusToIntensity`, `IntensityToRadius`), `ExplosionSystem.Airtight`
//! (`GetExplosionTolerance`) SS14 @ 2f4a2aad.

use std::collections::BTreeMap;

use astrocore_audio::SoundSpecifier;
use astrocore_prototypes::Prototypes;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::damage::{DamageCatalog, DamageSpecifier, Damageable, Injurable};
use crate::destructible::destroyed_at;
use crate::fixed_point::FixedPoint2;

/// Неразрушимая преграда (`ToleranceValues.Invulnerable`).
pub(super) const INVULNERABLE: f32 = f32::MAX;

/// Вид взрыва (`ExplosionPrototype`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExplosionPrototype {
    #[serde(default)]
    pub damage_per_intensity: DamageSpecifier,
    #[serde(default)]
    pub fire_stacks: Option<f32>,
    #[serde(default)]
    pub temperature: Option<f32>,
    #[serde(default = "break_chance")]
    pub tile_break_chance: Vec<f32>,
    #[serde(default = "break_intensity")]
    pub tile_break_intensity: Vec<f32>,
    #[serde(default = "reroll")]
    pub tile_break_reroll_reduction: f32,
    #[serde(default = "six")]
    pub small_sound_iteration_threshold: usize,
    #[serde(default = "one")]
    pub max_combine_distance: f32,
    #[serde(default = "sound")]
    pub sound: SoundSpecifier,
    #[serde(default = "small_sound")]
    pub small_sound: SoundSpecifier,
    #[serde(default = "fire_texture")]
    pub texture_path: String,
    #[serde(default = "twelve")]
    pub intensity_per_state: f32,
    #[serde(default = "three")]
    pub fire_states: u32,
    #[serde(default)]
    pub fire_color: Option<astrocore_math::Color>,
    /// Цвет света вспышки (`LightColor`, оранжевый).
    #[serde(default = "orange")]
    pub light_color: astrocore_math::Color,
}

fn orange() -> astrocore_math::Color {
    astrocore_math::Color::from_bytes([255, 165, 0, 255])
}

fn break_chance() -> Vec<f32> {
    vec![0.0, 1.0]
}
fn break_intensity() -> Vec<f32> {
    vec![0.0, 15.0]
}
fn reroll() -> f32 {
    10.0
}
fn six() -> usize {
    6
}
fn one() -> f32 {
    1.0
}
fn twelve() -> f32 {
    12.0
}
fn three() -> u32 {
    3
}
fn sound() -> SoundSpecifier {
    SoundSpecifier::collection("Explosion")
}
fn small_sound() -> SoundSpecifier {
    SoundSpecifier::collection("ExplosionSmall")
}
fn fire_texture() -> String {
    "/Textures/Effects/fire.rsi".into()
}

impl ExplosionPrototype {
    /// Вероятность сломать пол при силе (`TileBreakChance`): кусочно-линейная кривая.
    pub fn tile_break_chance(&self, intensity: f32) -> f32 {
        let (chance, points) = (&self.tile_break_chance, &self.tile_break_intensity);
        let (Some(last_point), Some(last_chance)) = (points.last(), chance.last()) else {
            return 0.0;
        };
        if intensity >= *last_point || points.len() == 1 {
            return *last_chance;
        }
        if intensity <= points[0] {
            return chance[0];
        }
        let i = points
            .iter()
            .position(|k| *k >= intensity)
            .unwrap_or(points.len() - 1);
        let slope = (chance[i] - chance[i - 1]) / (points[i] - points[i - 1]);
        chance[i - 1] + slope * (intensity - points[i - 1])
    }
}

/// Вид взрыва по имени.
pub fn explosion_prototype(world: &World, id: &str) -> Option<ExplosionPrototype> {
    let node = world
        .get_resource::<Prototypes>()?
        .resolved_node("explosion", id)?;
    astrocore_data::from_node(node).ok()
}

/// Взрывчатка (`ExplosiveComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Explosive {
    pub explosion_type: String,
    #[serde(default = "four")]
    pub max_intensity: f32,
    #[serde(default = "one")]
    pub intensity_slope: f32,
    #[serde(default = "ten")]
    pub total_intensity: f32,
    #[serde(default = "one")]
    pub tile_break_scale: f32,
    #[serde(default = "max_break")]
    pub max_tile_break: i32,
    #[serde(default = "yes")]
    pub can_create_vacuum: bool,
    #[serde(default)]
    pub delete_after_explosion: Option<bool>,
    #[serde(default)]
    pub repeatable: bool,
    #[serde(skip)]
    pub exploded: bool,
}

fn four() -> f32 {
    4.0
}
fn ten() -> f32 {
    10.0
}
fn max_break() -> i32 {
    i32::MAX
}
fn yes() -> bool {
    true
}

/// Защита от взрывов (`ExplosionResistanceComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExplosionResistance {
    #[serde(default = "one")]
    pub damage_coefficient: f32,
    #[serde(default)]
    pub modifiers: BTreeMap<String, f32>,
}

// Сила и радиус.

/// Общая сила взрыва радиуса (`RadiusToIntensity`): объём конуса.
pub fn radius_to_intensity(radius: f32, slope: f32, max_intensity: f32) -> f32 {
    let cone = slope * std::f32::consts::PI / 3.0 * radius.powi(3);
    if max_intensity <= 0.0 || slope * radius < max_intensity {
        return cone;
    }
    let h = slope * radius - max_intensity;
    cone - h * std::f32::consts::PI / 3.0 * (h / slope).powi(2)
}

/// Радиус взрыва силы (`IntensityToRadius`).
pub fn intensity_to_radius(total: f32, slope: f32, max_intensity: f32) -> f32 {
    let r0 = max_intensity / slope;
    let v0 = radius_to_intensity(r0, slope, 0.0);
    if total <= v0 {
        return (3.0 * total / (slope * std::f32::consts::PI)).cbrt();
    }
    r0 * ((12.0 * total / v0 - 3.0).sqrt() / 6.0 + 0.5)
}

// Стойкость преград.

/// Сила взрыва, разрушающая сущность (`GetExplosionTolerance`).
pub(super) fn entity_tolerance(
    world: &World,
    entity: Entity,
    prototype_id: &str,
    prototype: &ExplosionPrototype,
) -> f32 {
    let target = destroyed_at(world, entity);
    let Some(injurable) = world.get::<Injurable>(entity) else {
        return INVULNERABLE;
    };
    if target == FixedPoint2::MAX {
        return INVULNERABLE;
    }
    let damageable = world.get::<Damageable>(entity);
    let catalog = world.get_resource::<DamageCatalog>();
    let modifiers = damageable
        .and_then(|d| d.damage_modifier_set.as_ref())
        .and_then(|set| catalog?.modifier_sets.get(set));
    let resistance = world.get::<ExplosionResistance>(entity);
    let mut per_intensity = 0.0f32;
    let mut thresholds: BTreeMap<FixedPoint2, f32> = BTreeMap::new();
    for (damage_type, value) in &prototype.damage_per_intensity.types {
        let supported =
            catalog.is_none_or(|c| c.supports(injurable.damage_container.as_deref(), damage_type));
        if !supported {
            continue;
        }
        let value = value.float();
        let mut modifier = 1.0;
        if let Some(resistance) = resistance {
            modifier *= resistance.damage_coefficient;
            if let Some(m) = resistance.modifiers.get(prototype_id) {
                modifier *= m;
            }
        }
        if let Some(set) = modifiers {
            if let Some(c) = set.coefficients.get(damage_type) {
                modifier *= c;
            }
            if let Some(flat) = set.flat_reductions.get(damage_type)
                && *flat > 0.0
            {
                let intensity = FixedPoint2::from_f32(flat / value);
                *thresholds.entry(intensity).or_default() += value * modifier.max(0.0);
                continue;
            }
        }
        per_intensity += value * modifier.max(0.0);
    }
    let current = damageable.map_or(0.0, |d| d.total_damage.float());
    let mut damage_target = target.float() - current;
    let mut tolerance = if per_intensity > 0.0 {
        damage_target / per_intensity
    } else {
        INVULNERABLE
    };
    let mut previous = 0.0;
    for (intensity, damage) in thresholds {
        let intensity = intensity.float();
        if intensity > tolerance {
            return tolerance;
        }
        damage_target -= (intensity - previous) * per_intensity;
        per_intensity += damage;
        tolerance = intensity + damage_target / per_intensity;
        previous = intensity;
    }
    tolerance
}
