//! Двигатели и гироскопы шаттла: включённый закреплённый запитанный двигатель с соплом в
//! космос добавляет свою тягу стороне грида по своему повороту (гироскоп — вращающую тягу,
//! ослабленную у лёгких гридов), включает свет, звук и вид; работающий в сторону полёта
//! двигатель жжёт всех в струе. Образец — `ThrusterSystem`, `ThrusterComponent`,
//! `ThrusterVisualState` SS14 @ 2f4a2aad.
//!
//! Как в SS14: центр тяги стороны делится на число двигателей × суммарную тягу (у стороны
//! без двигателей — не число); тайл, закрывший сопло, выключает двигатель; «использовать»
//! переключает двигатель; мощность растёт с инерцией грида до порога.
//! Отличие: инерция для порога — у начала координат грида (`Inertia` Robust), считается
//! из инерции у центра масс.

use astrocore_ecs::{
    ComponentInit, ComponentShutdown, EventWorldExt, GameTime, LifeStage, MapInit, MetaData,
    RegistryWorldExt,
};
use astrocore_light::PointLight;
use astrocore_map::{AnchorStateChanged, MapGrid, MoveEvent, TileChanged, TileCoord, Transform};
use astrocore_math::{Angle, Vec2};
use astrocore_net::AppearanceWorldExt;
use astrocore_physics::{
    CollisionGroups, EndCollide, Fixture, Fixtures, Physics, PhysicsWorldExt, Shape, StartCollide,
    group_bits,
};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use super::shuttle::Shuttle;
use crate::damage::{DamageSpecifier, DamageableWorldExt};
use crate::examine::{Examined, format_direction, loc};
use crate::flammable::IsHot;
use crate::interaction::ActivateInWorld;
use crate::power::{ApcPowerReceiver, PowerChanged};

/// Фикстура струи (`BurnFixture`).
pub const BURN_FIXTURE: &str = "thruster-burn";
/// Двигатель включён (`ThrusterVisualState.State`).
pub const THRUSTER_STATE: &str = "enum.ThrusterVisualState.State";
/// Двигатель работает (`ThrusterVisualState.Thrusting`).
pub const THRUSTER_THRUSTING: &str = "enum.ThrusterVisualState.Thrusting";

/// Вид двигателя (`ThrusterType`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThrusterType {
    #[default]
    Linear,
    /// Вращающий — гироскоп.
    Angular,
}

/// Двигатель (`ThrusterComponent`). Время — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Thruster {
    #[serde(default = "yes")]
    pub can_toggle: bool,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default = "power")]
    pub base_power_load: f32,
    #[serde(skip)]
    pub is_on: bool,
    #[serde(default = "thrust")]
    pub thrust: f32,
    #[serde(default = "threshold")]
    pub inertia_threshold: f32,
    #[serde(default, rename = "thrusterType")]
    pub thruster_type: ThrusterType,
    #[serde(default = "burn_shape", rename = "burnShape")]
    pub burn_poly: Vec<Vec2>,
    #[serde(default)]
    pub damage: Option<DamageSpecifier>,
    #[serde(default = "yes")]
    pub require_space: bool,
    #[serde(skip)]
    pub colliding: Vec<Entity>,
    #[serde(skip)]
    pub firing: bool,
    #[serde(default = "two")]
    pub fire_cooldown: f64,
    #[serde(default)]
    pub next_fire: f64,
}

fn yes() -> bool {
    true
}
fn power() -> f32 {
    1500.0
}
fn thrust() -> f32 {
    160_000.0
}
fn threshold() -> f32 {
    850_000.0
}
fn two() -> f64 {
    2.0
}
fn burn_shape() -> Vec<Vec2> {
    vec![
        Vec2::new(-0.4, 0.5),
        Vec2::new(-0.1, 1.2),
        Vec2::new(0.1, 1.2),
        Vec2::new(0.4, 0.5),
    ]
}

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

/// Номер стороны по повороту: юг, восток, север, запад (`GetCardinalDir() / 2`).
pub fn side_index(rotation: Angle) -> usize {
    rotation.cardinal_direction() as usize / 2
}

/// Номер стороны по флагу направления (`GetFlagIndex`).
pub fn flag_index(flag: u8) -> usize {
    flag.trailing_zeros() as usize
}

fn grid_of(world: &World, uid: Entity) -> Option<Entity> {
    world.get::<Transform>(uid)?.grid()
}

/// Ослабление гироскопа у лёгких гридов (`GetInertiaThresholdScale`).
pub fn inertia_threshold_scale(world: &World, uid: Entity, grid: Option<Entity>) -> f32 {
    let Some(comp) = world.get::<Thruster>(uid) else {
        return 1.0;
    };
    let Some(body) = grid.and_then(|g| world.get::<Physics>(g)) else {
        return 1.0;
    };
    let inertia = body.inertia + body.mass * body.local_center.length_squared();
    inertia / inertia.max(comp.inertia_threshold)
}

fn set_light(world: &mut World, uid: Entity, on: bool) {
    if let Some(mut light) = world.get_mut::<PointLight>(uid)
        && light.enabled != on
    {
        light.enabled = on;
    }
}

fn update_power_load(world: &mut World, uid: Entity) {
    let grid = grid_of(world, uid);
    let scale = inertia_threshold_scale(world, uid, grid);
    let Some(base) = world.get::<Thruster>(uid).map(|t| t.base_power_load) else {
        return;
    };
    if let Some(mut receiver) = world.get_mut::<ApcPowerReceiver>(uid) {
        receiver.power_load = base * scale;
    }
}

/// Центр тяги сторон (`RefreshCenter`).
fn refresh_center(world: &mut World, grid: Entity) {
    let Some(shuttle) = world.get::<Shuttle>(grid).cloned() else {
        return;
    };
    let mut centers = shuttle.center_of_thrust;
    for (index, center) in centers.iter_mut().enumerate() {
        let pop = &shuttle.linear_thrusters[index];
        let mut sum = Vec2::ZERO;
        let mut total = 0.0f32;
        for ent in pop {
            let (Some(thruster), Some(transform)) =
                (world.get::<Thruster>(*ent), world.get::<Transform>(*ent))
            else {
                continue;
            };
            sum += transform.local_position() * thruster.thrust;
            total += thruster.thrust;
        }
        *center = sum / (pop.len() as f32 * total);
    }
    if let Some(mut s) = world.get_mut::<Shuttle>(grid) {
        s.center_of_thrust = centers;
    }
}

/// Сопло смотрит в космос (`NozzleExposed`).
pub fn nozzle_exposed(world: &mut World, uid: Entity) -> bool {
    let Some(transform) = world.get::<Transform>(uid) else {
        return true;
    };
    let Some(grid) = transform.grid() else {
        return true;
    };
    let rotation = transform.local_rotation() + Angle(std::f32::consts::PI);
    let at = transform.local_position() + rotation.to_world_vec();
    let cell = TileCoord::new(at.x.floor() as i32, at.y.floor() as i32, transform.level());
    crate::turf::is_space_at(world, grid, cell)
}

/// Можно ли включить (`CanEnable`).
pub fn can_enable(world: &mut World, uid: Entity) -> bool {
    let Some(comp) = world.get::<Thruster>(uid).cloned() else {
        return false;
    };
    if !comp.enabled {
        return false;
    }
    if world
        .get::<MetaData>(uid)
        .is_some_and(|m| m.stage >= LifeStage::Terminating)
    {
        return false;
    }
    let anchored = world.get::<Transform>(uid).is_some_and(Transform::anchored);
    if !anchored || !crate::power::is_powered(world, uid) {
        return false;
    }
    !comp.require_space || nozzle_exposed(world, uid)
}

/// Включить (`EnableThruster`).
pub fn enable_thruster(world: &mut World, uid: Entity) {
    let Some(comp) = world.get::<Thruster>(uid).cloned() else {
        return;
    };
    if comp.is_on {
        return;
    }
    let Some(transform) = world.get::<Transform>(uid).cloned() else {
        return;
    };
    let Some(grid) = transform
        .grid()
        .filter(|g| world.get::<Shuttle>(*g).is_some())
    else {
        return;
    };
    if let Some(mut t) = world.get_mut::<Thruster>(uid) {
        t.is_on = true;
    }
    match comp.thruster_type {
        ThrusterType::Linear => {
            let direction = side_index(transform.local_rotation());
            if let Some(mut shuttle) = world.get_mut::<Shuttle>(grid) {
                shuttle.linear_thrust[direction] += comp.thrust;
                shuttle.linear_thrusters[direction].push(uid);
            }
            if world.get::<Physics>(uid).is_some() && !comp.burn_poly.is_empty() {
                add_burn_fixture(world, uid, &comp.burn_poly);
            }
        }
        ThrusterType::Angular => {
            let thrust = comp.thrust * inertia_threshold_scale(world, uid, Some(grid));
            if let Some(mut shuttle) = world.get_mut::<Shuttle>(grid) {
                shuttle.angular_thrust += thrust;
                shuttle.angular_thrusters.push(uid);
            }
        }
    }
    world.set_appearance(uid, THRUSTER_STATE, true);
    set_light(world, uid, true);
    crate::ambient_sound::set_ambience(world, uid, true);
    refresh_center(world, grid);
    update_power_load(world, uid);
}

fn add_burn_fixture(world: &mut World, uid: Entity, poly: &[Vec2]) {
    let layer = group_bits("FullTileMask").unwrap_or(0);
    let fixture = Fixture {
        shape: Shape::PolygonShape {
            vertices: poly.to_vec(),
        },
        hard: false,
        layer: CollisionGroups(layer),
        mask: CollisionGroups::NONE,
        ..Fixture::default()
    };
    if world.get::<Fixtures>(uid).is_none() {
        world.entity_mut(uid).insert(Fixtures::default());
    }
    if let Some(mut fixtures) = world.get_mut::<Fixtures>(uid) {
        fixtures.fixtures.insert(BURN_FIXTURE.to_owned(), fixture);
    }
    world.refresh_fixtures(uid);
}

fn remove_burn_fixture(world: &mut World, uid: Entity) {
    let removed = world
        .get_mut::<Fixtures>(uid)
        .is_some_and(|mut f| f.fixtures.remove(BURN_FIXTURE).is_some());
    if removed {
        world.refresh_fixtures(uid);
    }
}

/// Выключить на гриде `grid` при повороте `angle` (`DisableThruster`).
pub fn disable_thruster_on(
    world: &mut World,
    uid: Entity,
    grid: Option<Entity>,
    angle: Option<Angle>,
) {
    let Some(comp) = world.get::<Thruster>(uid).cloned() else {
        return;
    };
    if !comp.is_on {
        return;
    }
    let Some(transform) = world.get::<Transform>(uid).cloned() else {
        return;
    };
    let Some(grid) = grid.filter(|g| world.get::<Shuttle>(*g).is_some()) else {
        return;
    };
    if let Some(mut t) = world.get_mut::<Thruster>(uid) {
        t.is_on = false;
    }
    match comp.thruster_type {
        ThrusterType::Linear => {
            let direction = side_index(angle.unwrap_or(transform.local_rotation()));
            if let Some(mut shuttle) = world.get_mut::<Shuttle>(grid) {
                shuttle.linear_thrust[direction] -= comp.thrust;
                shuttle.linear_thrusters[direction].retain(|e| *e != uid);
            }
        }
        ThrusterType::Angular => {
            let thrust = comp.thrust * inertia_threshold_scale(world, uid, Some(grid));
            if let Some(mut shuttle) = world.get_mut::<Shuttle>(grid) {
                shuttle.angular_thrust -= thrust;
                shuttle.angular_thrusters.retain(|e| *e != uid);
            }
        }
    }
    world.set_appearance(uid, THRUSTER_STATE, false);
    set_light(world, uid, false);
    crate::ambient_sound::set_ambience(world, uid, false);
    remove_burn_fixture(world, uid);
    if let Some(mut t) = world.get_mut::<Thruster>(uid) {
        t.colliding.clear();
    }
    refresh_center(world, grid);
    update_power_load(world, uid);
}

/// Выключить на своём гриде.
pub fn disable_thruster(world: &mut World, uid: Entity) {
    let grid = grid_of(world, uid);
    disable_thruster_on(world, uid, grid, None);
}

fn set_firing(world: &mut World, uid: Entity, firing: bool) {
    if let Some(mut comp) = world.get_mut::<Thruster>(uid) {
        comp.firing = firing;
    }
    world.set_appearance(uid, THRUSTER_THRUSTING, firing);
}

/// Включить тягу в сторону (`EnableLinearThrustDirection`); `direction` — флаг стороны.
pub fn enable_linear_thrust_direction(world: &mut World, grid: Entity, direction: u8) {
    let Some(thrusters) = world.get_mut::<Shuttle>(grid).and_then(|mut shuttle| {
        if shuttle.thrust_directions & direction != 0 {
            return None;
        }
        shuttle.thrust_directions |= direction;
        Some(shuttle.linear_thrusters[flag_index(direction)].clone())
    }) else {
        return;
    };
    for uid in thrusters {
        if world.get::<Thruster>(uid).is_some() {
            set_firing(world, uid, true);
        }
    }
}

/// Выключить тягу в сторону (`DisableLinearThrustDirection`).
pub fn disable_linear_thrust_direction(world: &mut World, grid: Entity, direction: u8) {
    let Some(thrusters) = world.get_mut::<Shuttle>(grid).and_then(|mut shuttle| {
        if shuttle.thrust_directions & direction == 0 {
            return None;
        }
        shuttle.thrust_directions &= !direction;
        Some(shuttle.linear_thrusters[flag_index(direction)].clone())
    }) else {
        return;
    };
    for uid in thrusters {
        if world.get::<Thruster>(uid).is_some() {
            set_firing(world, uid, false);
        }
    }
}

/// Выключить тягу во все стороны (`DisableLinearThrusters`).
pub fn disable_linear_thrusters(world: &mut World, grid: Entity) {
    for flag in [1u8, 2, 4, 8] {
        disable_linear_thrust_direction(world, grid, flag);
    }
}

/// Вид гироскопов (`SetAngularThrustVisualState`).
pub fn set_angular_thrust_visual_state(world: &mut World, grid: Entity, on: bool) {
    let thrusters = world
        .get::<Shuttle>(grid)
        .map(|s| s.angular_thrusters.clone())
        .unwrap_or_default();
    for uid in thrusters {
        if world.get::<Thruster>(uid).is_some() {
            set_firing(world, uid, on);
        }
    }
}

/// Поворот или переезд двигателя (`OnRotate`).
fn on_move(world: &mut World, uid: Entity, event: &MoveEvent) {
    let Some(comp) = world.get::<Thruster>(uid).cloned() else {
        return;
    };
    let Some(grid) = grid_of(world, uid).filter(|g| world.get::<Shuttle>(*g).is_some()) else {
        return;
    };
    if !comp.enabled {
        return;
    }
    let enable = can_enable(world, uid);
    if !enable && !comp.is_on {
        return;
    }
    if !comp.is_on && enable {
        enable_thruster(world, uid);
        return;
    }
    if comp.is_on && !enable {
        disable_thruster_on(world, uid, event.old_parent, Some(event.old_rotation));
        return;
    }
    let old_direction = side_index(event.old_rotation);
    let direction = side_index(event.new_rotation);
    let mut old_grid = grid;
    if event.parent_changed() {
        let Some(old) = event
            .old_parent
            .filter(|g| world.get::<Shuttle>(*g).is_some())
        else {
            return;
        };
        old_grid = old;
        if comp.thruster_type == ThrusterType::Angular {
            let thrust = comp.thrust * inertia_threshold_scale(world, uid, Some(grid));
            if let Some(mut s) = world.get_mut::<Shuttle>(old) {
                s.angular_thrust -= thrust;
                s.angular_thrusters.retain(|e| *e != uid);
            }
            if let Some(mut s) = world.get_mut::<Shuttle>(grid) {
                s.angular_thrust += thrust;
                s.angular_thrusters.push(uid);
            }
            return;
        }
    }
    if comp.thruster_type == ThrusterType::Linear {
        if let Some(mut s) = world.get_mut::<Shuttle>(old_grid) {
            s.linear_thrust[old_direction] -= comp.thrust;
            s.linear_thrusters[old_direction].retain(|e| *e != uid);
        }
        if let Some(mut s) = world.get_mut::<Shuttle>(grid) {
            s.linear_thrust[direction] += comp.thrust;
            s.linear_thrusters[direction].push(uid);
        }
    }
}

/// Новый тайл закрыл сопло соседнего двигателя (`OnShuttleTileChange`).
fn on_shuttle_tile_change(world: &mut World, grid: Entity, event: &TileChanged) {
    let changes = event.changes.clone();
    for change in changes {
        let new_space =
            change.new.is_empty() || crate::atmos::is_space_tile(world, change.new.type_id);
        let old_space =
            change.old.is_empty() || crate::atmos::is_space_tile(world, change.old.type_id);
        if new_space || !old_space {
            continue;
        }
        for (x, y) in [(-1, 0), (1, 0), (0, -1), (0, 1), (0, 0)] {
            let cell = TileCoord::new(change.coord.x + x, change.coord.y + y, change.coord.z);
            let anchored: Vec<Entity> = world
                .get::<MapGrid>(grid)
                .map(|g| g.anchored_at(cell).to_vec())
                .unwrap_or_default();
            for ent in anchored {
                let Some(thruster) = world.get::<Thruster>(ent) else {
                    continue;
                };
                if !thruster.require_space {
                    continue;
                }
                let Some(direction) = world
                    .get::<Transform>(ent)
                    .map(|t| t.local_rotation().to_world_vec())
                else {
                    continue;
                };
                if (direction.x as i32, direction.y as i32) != (x, y) {
                    continue;
                }
                disable_thruster_on(world, ent, Some(grid), None);
            }
        }
    }
}

/// Масса грида изменилась: пересчитать вращающую тягу (`OnShuttleMassChange`).
fn on_shuttle_mass_change(world: &mut World, grid: Entity) {
    let gyros = world
        .get::<Shuttle>(grid)
        .map(|s| s.angular_thrusters.clone())
        .unwrap_or_default();
    let mut total = 0.0;
    for uid in &gyros {
        let Some(thrust) = world.get::<Thruster>(*uid).map(|t| t.thrust) else {
            continue;
        };
        total += thrust * inertia_threshold_scale(world, *uid, Some(grid));
        if world.get::<ApcPowerReceiver>(*uid).is_some() {
            update_power_load(world, *uid);
        }
    }
    if let Some(mut s) = world.get_mut::<Shuttle>(grid) {
        s.angular_thrust = total;
    }
}

fn on_examine(world: &mut World, uid: Entity, event: &mut Examined) {
    let Some(comp) = world.get::<Thruster>(uid).cloned() else {
        return;
    };
    let key = if comp.enabled {
        "thruster-comp-enabled"
    } else {
        "thruster-comp-disabled"
    };
    event.push_markup(loc(world, key, &[]), 0);
    let Some(transform) = world.get::<Transform>(uid).cloned() else {
        return;
    };
    if comp.thruster_type != ThrusterType::Linear || !transform.anchored() {
        return;
    }
    let opposite = transform.local_rotation() + Angle(std::f32::consts::PI);
    let direction = Angle::from_world_vec(opposite.to_world_vec()).direction();
    let name = format_direction(world, direction).to_lowercase();
    let text = loc(
        world,
        "thruster-comp-nozzle-direction",
        &[("direction", astrocore_loc::LocArg::from(name))],
    );
    event.push_markup(text, 0);
    let key = if nozzle_exposed(world, uid) {
        "thruster-comp-nozzle-exposed"
    } else {
        "thruster-comp-nozzle-not-exposed"
    };
    event.push_markup(loc(world, key, &[]), 0);
}

/// Струя жжёт (`ThrusterSystem.Update`).
pub fn update(world: &mut World) {
    let time = now(world);
    let mut due: Vec<(Entity, Thruster)> = world
        .query::<(Entity, &Thruster)>()
        .iter(world)
        .filter(|(_, t)| t.next_fire <= time)
        .map(|(e, t)| (e, t.clone()))
        .collect();
    due.sort_by_key(|(e, _)| *e);
    for (uid, comp) in due {
        if let Some(mut t) = world.get_mut::<Thruster>(uid) {
            t.next_fire += t.fire_cooldown;
        }
        let Some(damage) = comp
            .damage
            .filter(|_| comp.firing && !comp.colliding.is_empty())
        else {
            continue;
        };
        for target in comp.colliding {
            world.change_damage(target, &damage, false, true, None);
        }
    }
}

pub(super) fn register(world: &mut World) {
    world.register_data_component::<Thruster>();
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<Thruster, ActivateInWorld>(|world, uid, event| {
        let Some(comp) = world.get::<Thruster>(uid).cloned() else {
            return;
        };
        if event.handled || !event.complex || !comp.can_toggle {
            return;
        }
        let enabled = !comp.enabled;
        if let Some(mut t) = world.get_mut::<Thruster>(uid) {
            t.enabled = enabled;
        }
        if !enabled {
            disable_thruster(world, uid);
            event.handled = true;
        } else if can_enable(world, uid) {
            enable_thruster(world, uid);
            event.handled = true;
        }
    });
    world.subscribe::<Thruster, ComponentInit>(|world, uid, _| {
        crate::ambient_sound::set_ambience(world, uid, false);
        if world.get::<Thruster>(uid).is_some_and(|t| t.enabled) && can_enable(world, uid) {
            enable_thruster(world, uid);
        }
    });
    world.subscribe::<Thruster, MapInit>(|world, uid, _| {
        let time = now(world);
        if let Some(mut t) = world.get_mut::<Thruster>(uid) {
            t.next_fire = time + t.fire_cooldown;
        }
    });
    world.subscribe::<Thruster, ComponentShutdown>(|world, uid, _| disable_thruster(world, uid));
    world.subscribe::<Thruster, PowerChanged>(|world, uid, event| {
        if event.powered && can_enable(world, uid) {
            enable_thruster(world, uid);
        } else {
            disable_thruster(world, uid);
        }
    });
    world.subscribe::<Thruster, AnchorStateChanged>(|world, uid, event| {
        if event.anchored && can_enable(world, uid) {
            enable_thruster(world, uid);
        } else {
            disable_thruster(world, uid);
        }
    });
    world.subscribe::<Thruster, MoveEvent>(|world, uid, event| on_move(world, uid, event));
    world.subscribe::<Thruster, IsHot>(|world, uid, event| {
        if let Some(t) = world.get::<Thruster>(uid) {
            event.is_hot = t.thruster_type != ThrusterType::Angular && t.is_on;
        }
    });
    world.subscribe::<Thruster, StartCollide>(|world, uid, event| {
        if event.our_fixture != BURN_FIXTURE {
            return;
        }
        if let Some(mut t) = world.get_mut::<Thruster>(uid) {
            t.colliding.push(event.other_entity);
        }
    });
    world.subscribe::<Thruster, EndCollide>(|world, uid, event| {
        if event.our_fixture != BURN_FIXTURE {
            return;
        }
        if let Some(mut t) = world.get_mut::<Thruster>(uid)
            && let Some(index) = t.colliding.iter().position(|e| *e == event.other_entity)
        {
            t.colliding.remove(index);
        }
    });
    world.subscribe::<Thruster, Examined>(on_examine);
    world.subscribe::<Shuttle, TileChanged>(|world, grid, event| {
        on_shuttle_tile_change(world, grid, event);
        on_shuttle_mass_change(world, grid);
    });
}
