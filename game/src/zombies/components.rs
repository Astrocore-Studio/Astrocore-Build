//! Компоненты и события зомби. Образец — `ZombieComponent`, `PendingZombieComponent`,
//! `ZombifyOnDeathComponent`, `InitialInfectedComponent`, `IncurableZombieComponent`,
//! `ZombieImmuneComponent`, `NonSpreaderZombieComponent`, `ZombieAccentOverrideComponent`,
//! `ZombificationResistanceComponent`, `ZombieRuleComponent`, `ZombieEvents`
//! SS14 @ 2f4a2aad.

use std::collections::BTreeMap;

use astrocore_audio::SoundSpecifier;
use astrocore_ecs::RegistryWorldExt;
use astrocore_math::Color;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

/// Фракция NPC зомби (`ZombieFaction`).
pub const ZOMBIE_NPC_FACTION: &str = "Zombie";

use crate::body::OrganProfileData;
use crate::damage::DamageSpecifier;
use crate::fixed_point::FixedPoint2;
use crate::solution::Solution;

fn damage(pairs: &[(&str, f32)]) -> DamageSpecifier {
    DamageSpecifier::new(pairs.iter().map(|(k, v)| (*k, FixedPoint2::from_f32(*v))))
}
fn passive_healing() -> DamageSpecifier {
    damage(&[
        ("Blunt", -0.4),
        ("Slash", -0.2),
        ("Piercing", -0.2),
        ("Heat", -0.02),
        ("Shock", -0.02),
    ])
}
fn healing_on_bite() -> DamageSpecifier {
    damage(&[("Blunt", -2.0), ("Slash", -2.0), ("Piercing", -2.0)])
}
fn damage_on_bite() -> DamageSpecifier {
    damage(&[("Slash", 13.0), ("Piercing", 7.0), ("Structural", 10.0)])
}
fn greet_sound() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Ambience/Antag/zombie_start.ogg")
}
fn bite_sound() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Effects/bite.ogg")
}

/// Сопротивление брони заражению по типам урона (`ResistanceEffectiveness`).
pub fn resistance_effectiveness() -> BTreeMap<String, f32> {
    [("Slash", 0.5), ("Piercing", 0.3), ("Blunt", 0.1)]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect()
}

/// Зомби (`ZombieComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Zombie {
    pub base_zombie_infection_chance: f32,
    pub min_zombie_infection_chance: f32,
    pub zombie_movement_speed_debuff: f32,
    pub skin_color: Color,
    pub eye_color: Color,
    #[serde(rename = "attackArc")]
    pub attack_animation: String,
    pub zombie_role_id: String,
    #[serde(skip)]
    pub before_zombified_profiles: BTreeMap<String, OrganProfileData>,
    #[serde(rename = "emoteId")]
    pub emote_sounds_id: Option<String>,
    /// Последнее лечение, секунды.
    #[serde(skip)]
    pub next_tick: f64,
    #[serde(rename = "zombieStatusIcon")]
    pub status_icon: String,
    pub passive_healing: DamageSpecifier,
    pub passive_healing_crit_multiplier: f32,
    pub healing_on_bite: DamageSpecifier,
    pub damage_on_bite: DamageSpecifier,
    pub greet_sound_notification: SoundSpecifier,
    pub bite_sound: SoundSpecifier,
    #[serde(skip)]
    pub before_zombified_blood_refresh: FixedPoint2,
    #[serde(skip)]
    pub before_zombified_blood_reagents: Option<Solution>,
    pub new_blood_reagents: Solution,
}

impl Default for Zombie {
    fn default() -> Self {
        Self {
            base_zombie_infection_chance: 0.75,
            min_zombie_infection_chance: 0.05,
            zombie_movement_speed_debuff: 0.70,
            skin_color: Color::rgba(0.45, 0.51, 0.29, 1.0),
            eye_color: Color::rgba(0.96, 0.13, 0.24, 1.0),
            attack_animation: "WeaponArcBite".into(),
            zombie_role_id: "Zombie".into(),
            before_zombified_profiles: BTreeMap::new(),
            emote_sounds_id: Some("Zombie".into()),
            next_tick: 0.0,
            status_icon: "ZombieFaction".into(),
            passive_healing: passive_healing(),
            passive_healing_crit_multiplier: 2.0,
            healing_on_bite: healing_on_bite(),
            damage_on_bite: damage_on_bite(),
            greet_sound_notification: greet_sound(),
            bite_sound: bite_sound(),
            before_zombified_blood_refresh: FixedPoint2::ZERO,
            before_zombified_blood_reagents: None,
            new_blood_reagents: Solution::of("ZombieBlood", FixedPoint2::new(1)),
        }
    }
}

/// Заражён, превратится после смерти (`PendingZombieComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PendingZombie {
    pub damage: DamageSpecifier,
    pub crit_damage_multiplier: f32,
    #[serde(skip)]
    pub next_tick: f64,
    /// Секунды до начала урона.
    pub grace_period: f64,
    pub min_initial_infected_grace: f64,
    pub max_initial_infected_grace: f64,
    pub infection_warning_chance: f32,
    pub infection_warnings: Vec<String>,
}

impl Default for PendingZombie {
    fn default() -> Self {
        Self {
            damage: damage(&[("Poison", 0.3)]),
            crit_damage_multiplier: 10.0,
            next_tick: 0.0,
            grace_period: 120.0,
            min_initial_infected_grace: 750.0,
            max_initial_infected_grace: 900.0,
            infection_warning_chance: 0.0166,
            infection_warnings: vec![
                "zombie-infection-warning".into(),
                "zombie-infection-underway".into(),
            ],
        }
    }
}

crate::marker_components! {
    /// Превратится в зомби при смерти (`ZombifyOnDeathComponent`).
    ZombifyOnDeath,
    /// Не заражается (`ZombieImmuneComponent`).
    ZombieImmune,
    /// Не заражает укусом (`NonSpreaderZombieComponent`).
    NonSpreaderZombie,
}

/// Первый заражённый (`InitialInfectedComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct InitialInfected {
    pub status_icon: String,
}

impl Default for InitialInfected {
    fn default() -> Self {
        Self {
            status_icon: "InitialInfectedFaction".into(),
        }
    }
}

/// Неизлечимый: превращается сам действием (`IncurableZombieComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct IncurableZombie {
    pub zombify_self_action_prototype: String,
    #[serde(skip)]
    pub action: Option<Entity>,
}

impl Default for IncurableZombie {
    fn default() -> Self {
        Self {
            zombify_self_action_prototype: "ActionTurnUndead".into(),
            action: None,
        }
    }
}

/// Свой акцент зомби (`ZombieAccentOverrideComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ZombieAccentOverride {
    pub accent: String,
}

impl Default for ZombieAccentOverride {
    fn default() -> Self {
        Self {
            accent: "zombie".into(),
        }
    }
}

/// Одежда снижает шанс заражения (`ZombificationResistanceComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ZombificationResistance {
    pub zombification_resistance_coefficient: f32,
    pub examine: String,
}

impl Default for ZombificationResistance {
    fn default() -> Self {
        Self {
            zombification_resistance_coefficient: 1.0,
            examine: "zombification-resistance-coefficient-value".into(),
        }
    }
}

/// Правило зомби (`ZombieRuleComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ZombieRule {
    /// Следующая проверка конца раунда, секунды.
    #[serde(skip)]
    pub next_round_end_check: Option<f64>,
    pub end_check_delay: f64,
    pub zombie_shuttle_call_percentage: f32,
    pub zombie_evac_shuttle_time: f64,
}

impl Default for ZombieRule {
    fn default() -> Self {
        Self {
            next_round_end_check: None,
            end_check_delay: 30.0,
            zombie_shuttle_call_percentage: 0.7,
            zombie_evac_shuttle_time: 300.0,
        }
    }
}

/// Существо стало зомби (`EntityZombifiedEvent`). На нём и широковещательно.
#[derive(Debug, Clone, Copy)]
pub struct EntityZombified {
    pub target: Entity,
}

/// Зарегистрировать метки зомби.
pub(super) fn register(world: &mut World) {
    register_markers(world);
}
