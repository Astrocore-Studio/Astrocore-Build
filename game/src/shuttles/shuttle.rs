//! Шаттл как тело: каждый новый грид, кроме карт, получает физику (плотность тайлов 800) и
//! `Shuttle`; включённый шаттл — динамическое тело «в воздухе» со свободным вращением,
//! выключенный — неподвижное. Трение тела шаттла — трение в воздухе × `bodyModifier`
//! (0,25), во время прыжка — без трения. Образец — `ShuttleSystem` (`OnGridInit`,
//! `OnShuttleStartup`, `Toggle`, `Enable`, `Disable`, `OnTileFriction`, `OnFTLStarted`,
//! `OnFTLCompleted`), `SharedShuttleSystem.OnGridFixtureChange`, `ShuttleComponent` SS14 @ 2f4a2aad.
//!
//! Как в SS14: плотность ставится всем гридам, шаттл с отключением при удалении грида не
//! выключается.
//! Нет пока: неявной крыши (`ImplicitRoof`). Тягу собирают двигатели — `super::thruster`.

use astrocore_ecs::{
    ComponentShutdown, ComponentStartup, EventWorldExt, LifeStage, LifecycleWorldExt, MetaData,
    RegistryWorldExt,
};
use astrocore_map::{Map, MapGrid};
use astrocore_math::Vec2;
use astrocore_physics::{BodyStatus, BodyType, Physics, PhysicsWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use super::ftl::{FtlCompleted, FtlStarted};
use crate::friction::TileFriction;

/// Масса тайла грида (`SharedShuttleSystem.TileDensityMultiplier`).
pub const TILE_DENSITY_MULTIPLIER: f32 = 800.0;

/// Шаттл (`ShuttleComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shuttle {
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default = "sixty")]
    pub base_max_linear_velocity: f32,
    /// Множитель трения тела.
    #[serde(default = "quarter")]
    pub body_modifier: f32,
    /// Текущий множитель трения: `body_modifier`, во время прыжка — 0.
    #[serde(default)]
    pub damping_modifier: f32,
    /// Своя перезарядка прыжка, с.
    #[serde(default)]
    pub ftl_cooldown_override: Option<f64>,
    /// Не вредит при ударе.
    #[serde(default)]
    pub harmless: bool,
    /// Не повреждается при ударе.
    #[serde(default)]
    pub invulnerable: bool,
    /// Центр тяги по сторонам: юг, восток, север, запад (`CenterOfThrust`).
    #[serde(skip)]
    pub center_of_thrust: [Vec2; 4],
    /// Тяга по сторонам (`LinearThrust`).
    #[serde(skip)]
    pub linear_thrust: [f32; 4],
    /// Двигатели по сторонам (`LinearThrusters`).
    #[serde(skip)]
    pub linear_thrusters: [Vec<Entity>; 4],
    /// Гироскопы (`AngularThrusters`).
    #[serde(skip)]
    pub angular_thrusters: Vec<Entity>,
    /// Вращающая тяга (`AngularThrust`).
    #[serde(skip)]
    pub angular_thrust: f32,
    /// Стороны, в которые сейчас работает тяга (`ThrustDirections`, `DirectionFlag`).
    #[serde(skip)]
    pub thrust_directions: u8,
}

/// Множитель торможения (`BrakeCoefficient`).
pub const BRAKE_COEFFICIENT: f32 = 1.5;
/// Наибольшая угловая скорость (`MaxAngularVelocity`).
pub const MAX_ANGULAR_VELOCITY: f32 = 4.0;

impl Default for Shuttle {
    fn default() -> Self {
        Self {
            enabled: true,
            base_max_linear_velocity: 60.0,
            body_modifier: 0.25,
            damping_modifier: 0.0,
            ftl_cooldown_override: None,
            harmless: false,
            invulnerable: false,
            center_of_thrust: [Vec2::ZERO; 4],
            linear_thrust: [0.0; 4],
            linear_thrusters: Default::default(),
            angular_thrusters: Vec::new(),
            angular_thrust: 0.0,
            thrust_directions: 0,
        }
    }
}

fn yes() -> bool {
    true
}
fn sixty() -> f32 {
    60.0
}
fn quarter() -> f32 {
    0.25
}

/// Включить: свободное тело в воздухе (`Enable`).
pub fn enable(world: &mut World, uid: Entity) {
    if world.get::<Physics>(uid).is_none() {
        return;
    }
    world.set_body_type(uid, BodyType::Dynamic);
    world.set_body_status(uid, BodyStatus::InAir);
    if let Some(mut body) = world.get_mut::<Physics>(uid) {
        body.fixed_rotation = false;
    }
}

/// Выключить: неподвижное тело на земле (`Disable`).
pub fn disable(world: &mut World, uid: Entity) {
    if world.get::<Physics>(uid).is_none() {
        return;
    }
    world.set_body_type(uid, BodyType::Static);
    world.set_body_status(uid, BodyStatus::OnGround);
    if let Some(mut body) = world.get_mut::<Physics>(uid) {
        body.fixed_rotation = true;
    }
}

/// Переключить (`Toggle`).
pub fn toggle(world: &mut World, uid: Entity) {
    let Some(enabled) = world.get_mut::<Shuttle>(uid).map(|mut s| {
        s.enabled = !s.enabled;
        s.enabled
    }) else {
        return;
    };
    if enabled {
        enable(world, uid);
    } else {
        disable(world, uid);
    }
}

/// Новый грид (`OnGridInit`, `OnGridFixtureChange`): тело с плотностью тайлов и шаттл.
fn on_grid_init(world: &mut World, grid: Entity) {
    if world.get::<Map>(grid).is_some() {
        return;
    }
    if world.get::<Physics>(grid).is_none() {
        world.entity_mut(grid).insert(Physics::default());
    }
    world.set_grid_density(grid, TILE_DENSITY_MULTIPLIER);
    world.ensure_comp::<Shuttle>(grid);
}

/// Шаттл появился (`OnShuttleStartup`).
fn on_startup(world: &mut World, uid: Entity) {
    if world.get::<MapGrid>(uid).is_none() || world.get::<Physics>(uid).is_none() {
        return;
    }
    let Some(comp) = world.get::<Shuttle>(uid).cloned() else {
        return;
    };
    if comp.enabled {
        enable(world, uid);
    }
    if let Some(mut c) = world.get_mut::<Shuttle>(uid) {
        c.damping_modifier = c.body_modifier;
    }
}

pub(super) fn register(world: &mut World) {
    world.register_data_component::<Shuttle>();
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<MapGrid, ComponentStartup>(|world, grid, _| on_grid_init(world, grid));
    world.subscribe::<Shuttle, ComponentStartup>(|world, uid, _| on_startup(world, uid));
    world.subscribe::<Shuttle, ComponentShutdown>(|world, uid, _| {
        let terminating = world
            .get::<MetaData>(uid)
            .is_some_and(|m| m.stage >= LifeStage::Terminating);
        if !terminating {
            disable(world, uid);
        }
    });
    world.subscribe::<Shuttle, TileFriction>(|world, uid, event| {
        if let Some(comp) = world.get::<Shuttle>(uid) {
            event.modifier *= comp.damping_modifier;
        }
    });
    world.subscribe::<Shuttle, FtlStarted>(|world, uid, _| {
        if let Some(mut c) = world.get_mut::<Shuttle>(uid) {
            c.damping_modifier = 0.0;
        }
    });
    world.subscribe::<Shuttle, FtlCompleted>(|world, uid, _| {
        if let Some(mut c) = world.get_mut::<Shuttle>(uid) {
            c.damping_modifier = c.body_modifier;
        }
    });
}
