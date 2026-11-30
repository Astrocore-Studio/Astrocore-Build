//! Конвейеры: лента везёт касающиеся её незакреплённые тела по своему направлению (с
//! поворотом ленты и её углом, назад — в обратную сторону), сначала подтягивая их к средней
//! линии; работает только запитанная и включённая сигналом (порты «вперёд», «назад»,
//! «выкл»). Из нескольких лент под предметом выбирается самая быстрая, над чьей фикстурой
//! центр предмета. Едущее тело не трётся о пол, а при упоре в стену засыпает. Образец —
//! `SharedConveyorController`, `ConveyorController` (сервер), `ConveyorComponent`,
//! `ConveyedComponent`, `ConveyorVisuals`, `ConveyorState`, `SharedMoverController.Friction`
//! и `Accelerate` SS14 @ 2f4a2aad.
//!
//! Как в SS14: моб, идущий по ходу ленты, складывает свой ввод с её скоростью; к телам без
//! управления применяется трение 5 (к центру ленты) и 40 (упор), к мобам — нет; остановленная
//! лента сливает стопки на ней; разрушение выключает ленту; при включении будит тела на
//! клетке. Отличие: касания берутся из сетки поиска физики (без номера фикстуры) — точка
//! проверяется по фикстуре `conveyor` ленты (если её нет — по любой); «твёрдое касание»
//! стены — твёрдые фикстуры у обоих; у спящих тел нет касаний, поэтому включение ленты будит
//! тела на её клетке (в SS14 — только при появлении ленты); нет предсказания на клиенте и
//! параллельного расчёта.
//! Нет пока: выключения засыпания при столкновении (`CollisionWake`).

use astrocore_ecs::{
    ComponentRemove, ComponentStartup, EventWorldExt, GameTime, GameWorldExt, LifecycleWorldExt,
    RegistryWorldExt, Update,
};
use astrocore_map::{Transform, TransformWorldExt};
use astrocore_math::{Angle, Vec2};
use astrocore_movement::{InputMover, MovementSystems};
use astrocore_net::AppearanceWorldExt;
use astrocore_physics::{
    BodyStatus, BodyType, Broadphase, Fixture, Fixtures, Physics, PhysicsWorldExt, Pose, Shape,
    StartCollide, WorldShape, collide,
};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::device_linking::{SignalReceived, ensure_sink_ports};
use crate::power::PowerChanged;

/// Фикстура ленты (`ConveyorFixture`).
pub const CONVEYOR_FIXTURE: &str = "conveyor";
/// Состояние ленты в виде (`ConveyorVisuals.State`).
pub const CONVEYOR_VISUALS: &str = "enum.ConveyorVisuals.State";

fn two() -> f32 {
    2.0
}
fn forward() -> String {
    "Forward".into()
}
fn reverse() -> String {
    "Reverse".into()
}
fn off() -> String {
    "Off".into()
}

/// Состояние ленты (`ConveyorState`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConveyorState {
    #[default]
    Off,
    Forward,
    Reverse,
}

impl ConveyorState {
    pub fn name(self) -> &'static str {
        match self {
            ConveyorState::Off => "Off",
            ConveyorState::Forward => "Forward",
            ConveyorState::Reverse => "Reverse",
        }
    }
}

/// Лента (`ConveyorComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Conveyor {
    /// Угол движения относительно поворота ленты.
    #[serde(default)]
    pub angle: Angle,
    /// Скорость, клеток в секунду.
    #[serde(default = "two")]
    pub speed: f32,
    #[serde(skip)]
    pub state: ConveyorState,
    #[serde(skip)]
    pub powered: bool,
    #[serde(default = "forward")]
    pub forward_port: String,
    #[serde(default = "reverse")]
    pub reverse_port: String,
    #[serde(default = "off")]
    pub off_port: String,
}

/// Тело касается ленты (`ConveyedComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq)]
pub struct Conveyed {
    pub conveying: bool,
}

/// Работает ли лента (`CanRun`).
pub fn can_run(conveyor: &Conveyor) -> bool {
    conveyor.state != ConveyorState::Off && conveyor.powered
}

/// Скорость к средней линии или вдоль ленты (`Convey`).
pub fn convey(direction: Vec2, speed: f32, item_relative: Vec2) -> Vec2 {
    if speed == 0.0 || direction.length_squared() == 0.0 {
        return Vec2::ZERO;
    }
    let p = direction * (item_relative.dot(direction) / direction.dot(direction));
    let r = item_relative - p;
    if r.length() < 0.01 {
        direction * speed
    } else {
        (r + direction * 0.2).normalize() * speed
    }
}

/// Трение для тел без управления (`SharedMoverController.Friction`).
pub fn friction(minimum_speed: f32, frame_time: f32, friction: f32, velocity: Vec2) -> Vec2 {
    if velocity.length() < minimum_speed {
        return velocity;
    }
    velocity * (1.0 - frame_time * friction).clamp(0.0, 1.0)
}

fn angular_friction(minimum_speed: f32, frame_time: f32, friction: f32, velocity: f32) -> f32 {
    if velocity.abs() < minimum_speed {
        return velocity;
    }
    velocity * (1.0 - frame_time * friction).clamp(0.0, 1.0)
}

/// Разгон к скорости (`SharedMoverController.Accelerate`).
pub fn accelerate(current: Vec2, velocity: Vec2, acceleration: f32, frame_time: f32) -> Vec2 {
    let wish_dir = if velocity != Vec2::ZERO {
        velocity.normalize()
    } else {
        Vec2::ZERO
    };
    let wish_speed = velocity.length();
    let add = wish_speed - current.dot(wish_dir);
    if add <= 0.0 {
        return current;
    }
    current + wish_dir * (acceleration * frame_time * wish_speed).min(add)
}

fn update_appearance(world: &mut World, conveyor: Entity) {
    let Some(c) = world.get::<Conveyor>(conveyor) else {
        return;
    };
    let state = if c.powered {
        c.state
    } else {
        ConveyorState::Off
    };
    world.set_appearance(conveyor, CONVEYOR_VISUALS, state.name());
}

/// Сменить состояние ленты (`SetState`): переработчик на ленте может не дать.
pub fn set_state(world: &mut World, conveyor: Entity, state: ConveyorState) {
    if world.get::<Conveyor>(conveyor).is_none() {
        return;
    }
    if !crate::material_reclaimer::set_reclaimer_enabled(
        world,
        conveyor,
        state != ConveyorState::Off,
    ) {
        return;
    }
    if let Some(mut c) = world.get_mut::<Conveyor>(conveyor) {
        c.state = state;
    }
    if state != ConveyorState::Off {
        wake_conveyed(world, conveyor);
        // Спящие тела не держат касаний: будим всех на клетке ленты.
        awaken_conveyor(world, conveyor);
    }
    update_appearance(world, conveyor);
}

fn contacts(world: &World, entity: Entity) -> Vec<Entity> {
    world
        .get_resource::<Broadphase>()
        .map(|b| b.contacting_entities(entity))
        .unwrap_or_default()
}

fn has_hard_fixture(world: &World, entity: Entity) -> bool {
    world
        .get::<Fixtures>(entity)
        .is_some_and(|f| f.fixtures.values().any(|f| f.hard))
}

fn body_type(world: &World, entity: Entity) -> Option<BodyType> {
    world.get::<Physics>(entity).map(|p| p.body_type)
}

/// Будит едущие по ленте тела (`WakeConveyed`).
fn wake_conveyed(world: &mut World, conveyor: Entity) {
    for other in contacts(world, conveyor) {
        if has_hard_fixture(world, other)
            && body_type(world, other).is_some_and(|t| t != BodyType::Static)
            && world.get::<Conveyed>(other).is_none()
        {
            world.entity_mut(other).insert(Conveyed::default());
        }
        if world.get::<Conveyed>(other).is_some() {
            world.wake_body(other);
        }
    }
}

/// Будит тела на клетке ленты (`AwakenConveyor`).
fn awaken_conveyor(world: &mut World, conveyor: Entity) {
    let Some(at) = world.map_coordinates(conveyor) else {
        return;
    };
    for entity in crate::singularity::entities_in_range_at(world, at, 0.5, Some(conveyor)) {
        if body_type(world, entity).is_some_and(|t| t != BodyType::Static) {
            world.wake_body(entity);
        }
    }
}

fn pose_of(world: &World, entity: Entity) -> Option<Pose> {
    let placement = world.world_transform(entity)?;
    Some(Pose {
        position: placement.position,
        rotation: placement.rotation,
    })
}

/// Центр предмета над фикстурой ленты (`TestPoint`).
fn over_conveyor(world: &World, conveyor: Entity, point: Vec2) -> bool {
    let (Some(fixtures), Some(pose)) = (world.get::<Fixtures>(conveyor), pose_of(world, conveyor))
    else {
        return false;
    };
    let probe = WorldShape::Circle {
        center: point,
        radius: 1e-4,
    };
    let test = |fixture: &Fixture| collide(&fixture.shape.at(&pose), &probe).is_some();
    match fixtures.fixtures.get(CONVEYOR_FIXTURE) {
        Some(fixture) => test(fixture),
        None => fixtures.fixtures.values().any(test),
    }
}

/// Направление ленты для тела (`TryConvey`): `false` — больше не считать его едущим.
pub fn try_convey(world: &World, entity: Entity) -> (Vec2, bool) {
    let (Some(physics), Some(transform)) =
        (world.get::<Physics>(entity), world.get::<Transform>(entity))
    else {
        return (Vec2::ZERO, true);
    };
    if !physics.awake || transform.grid().is_none() {
        return (Vec2::ZERO, true);
    }
    if physics.body_status == BodyStatus::InAir || crate::gravity::is_weightless(world, entity) {
        return (Vec2::ZERO, true);
    }
    let Some(position) = world.world_transform(entity).map(|p| p.position) else {
        return (Vec2::ZERO, true);
    };
    let touching = contacts(world, entity);
    let mut any = false;
    let mut best: Option<(Entity, f32)> = None;
    for other in &touching {
        let Some(conveyor) = world.get::<Conveyor>(*other) else {
            continue;
        };
        any = true;
        if !over_conveyor(world, *other, position) {
            continue;
        }
        if conveyor.speed > best.map_or(0.0, |b| b.1) && can_run(conveyor) {
            best = Some((*other, conveyor.speed));
        }
    }
    if !any {
        return (Vec2::ZERO, true);
    }
    let Some((conveyor, speed)) = best else {
        return (Vec2::ZERO, true);
    };
    let (Some(c), Some(placement)) = (
        world.get::<Conveyor>(conveyor),
        world.world_transform(conveyor),
    ) else {
        return (Vec2::ZERO, true);
    };
    let mut rotation = Angle(placement.rotation.0 + c.angle.0);
    if c.state == ConveyorState::Reverse {
        rotation = Angle(rotation.0 + std::f32::consts::PI);
    }
    let item_relative = placement.position - position;
    let direction = convey(rotation.to_world_vec(), speed, item_relative);
    // Упор в стену по ходу — стоп.
    let hard = has_hard_fixture(world, entity);
    for other in &touching {
        if !hard || !has_hard_fixture(world, *other) {
            continue;
        }
        if body_type(world, *other) != Some(BodyType::Static) {
            continue;
        }
        let Some(other_position) = world.world_transform(*other).map(|p| p.position) else {
            continue;
        };
        if (other_position - position).dot(direction) > 1.5 {
            return (Vec2::ZERO, false);
        }
    }
    (direction, true)
}

/// Касается ли тело работающей ленты (`IsConveyed`).
fn is_conveyed(world: &World, entity: Entity) -> bool {
    contacts(world, entity)
        .into_iter()
        .any(|other| world.get::<Conveyor>(other).is_some_and(can_run))
}

fn set_conveying(world: &mut World, entity: Entity, value: bool) {
    if let Some(mut c) = world.get_mut::<Conveyed>(entity)
        && c.conveying != value
    {
        c.conveying = value;
    }
}

/// Тело управляется вводом моба (`UsedMobMovement`).
fn used_mob_movement(world: &World, entity: Entity) -> bool {
    world.get::<InputMover>(entity).is_some_and(|m| m.can_move)
}

/// Такт лент (`UpdateBeforeSolve`).
fn update(world: &mut World) {
    let dt = world.resource::<GameTime>().frame_time();
    let conveyed: Vec<Entity> = world
        .query_filtered::<Entity, (
            bevy_ecs::query::With<Conveyed>,
            bevy_ecs::query::With<Fixtures>,
            bevy_ecs::query::With<Physics>,
            bevy_ecs::query::With<Transform>,
        )>()
        .iter(world)
        .collect();
    let results: Vec<(Entity, Vec2, bool)> = conveyed
        .into_iter()
        .map(|e| {
            let (direction, result) = try_convey(world, e);
            (e, direction, result)
        })
        .collect();
    for (entity, direction, result) in results {
        let Some(physics) = world.get::<Physics>(entity).cloned() else {
            continue;
        };
        if physics.body_status != BodyStatus::OnGround {
            set_conveying(world, entity, false);
            continue;
        }
        let mut velocity = physics.linear_velocity;
        let mut angular = physics.angular_velocity;
        let mut target = direction;
        let wish = world
            .get::<InputMover>(entity)
            .map_or(Vec2::ZERO, |m| m.wish_dir);
        if wish.dot(target) > 0.0 {
            target += wish;
        }
        let mob = used_mob_movement(world, entity);
        if result {
            let conveying = world.get::<Conveyed>(entity).is_some_and(|c| c.conveying);
            if target.length_squared() > 0.0 {
                set_conveying(world, entity, true);
            } else if conveying {
                set_conveying(world, entity, false);
                crate::stack::try_merge_to_contacts(world, entity);
            }
            if !mob {
                velocity = friction(0.2, dt, 5.0, velocity);
                angular = angular_friction(0.0, dt, 5.0, angular);
            }
            velocity = accelerate(velocity, target, 20.0, dt);
        } else if !mob {
            velocity = friction(0.0, dt, 40.0, velocity);
            angular = angular_friction(0.0, dt, 40.0, angular);
        }
        world.set_angular_velocity(entity, angular);
        world.set_linear_velocity(entity, velocity);
        if !is_conveyed(world, entity) {
            world.remove_comp::<Conveyed>(entity);
        }
    }
}

/// Создать фикстуру ленты, если её нет (`OnInit`).
fn ensure_fixture(world: &mut World, conveyor: Entity) {
    if world.get::<Physics>(conveyor).is_none() {
        return;
    }
    let groups = crate::content::groups::LOW
        | crate::content::groups::MID
        | crate::content::groups::IMPASSABLE;
    let mut created = false;
    if let Some(mut fixtures) = world.get_mut::<Fixtures>(conveyor)
        && !fixtures.fixtures.contains_key(CONVEYOR_FIXTURE)
    {
        fixtures.fixtures.insert(
            CONVEYOR_FIXTURE.to_owned(),
            Fixture {
                shape: Shape::PolygonShape {
                    vertices: vec![
                        Vec2::new(-0.55, -0.55),
                        Vec2::new(0.55, -0.55),
                        Vec2::new(0.55, 0.55),
                        Vec2::new(-0.55, 0.55),
                    ],
                },
                hard: false,
                layer: astrocore_physics::CollisionGroups(groups),
                ..Fixture::default()
            },
        );
        created = true;
    }
    if created {
        world.refresh_fixtures(conveyor);
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Conveyor>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<Conveyor, ComponentStartup>(|world, conveyor, _| {
        let ports = world.get::<Conveyor>(conveyor).map(|c| {
            [
                c.reverse_port.clone(),
                c.forward_port.clone(),
                c.off_port.clone(),
            ]
        });
        if let Some(ports) = ports {
            let ports: Vec<&str> = ports.iter().map(String::as_str).collect();
            ensure_sink_ports(world, conveyor, &ports);
        }
        ensure_fixture(world, conveyor);
        awaken_conveyor(world, conveyor);
        update_appearance(world, conveyor);
    });
    world.subscribe::<Conveyor, ComponentRemove>(|world, conveyor, _| {
        let removed = world
            .get_mut::<Fixtures>(conveyor)
            .is_some_and(|mut f| f.fixtures.remove(CONVEYOR_FIXTURE).is_some());
        if removed {
            world.refresh_fixtures(conveyor);
        }
    });
    world.subscribe::<Conveyor, crate::destructible::Broken>(|world, conveyor, _| {
        set_state(world, conveyor, ConveyorState::Off);
    });
    world.subscribe::<Conveyor, PowerChanged>(|world, conveyor, event| {
        let powered = event.powered;
        if let Some(mut c) = world.get_mut::<Conveyor>(conveyor) {
            c.powered = powered;
        }
        update_appearance(world, conveyor);
    });
    world.subscribe::<Conveyor, SignalReceived>(|world, conveyor, event| {
        let Some(c) = world.get::<Conveyor>(conveyor).cloned() else {
            return;
        };
        let state = if event.port == c.off_port {
            ConveyorState::Off
        } else if event.port == c.forward_port {
            ConveyorState::Forward
        } else if event.port == c.reverse_port {
            ConveyorState::Reverse
        } else {
            return;
        };
        set_state(world, conveyor, state);
    });
    world.subscribe::<Conveyor, StartCollide>(|world, _, event| {
        let other = event.other_entity;
        let hard = world
            .get::<Fixtures>(other)
            .and_then(|f| f.fixtures.get(&event.other_fixture))
            .is_some_and(|f| f.hard);
        if !hard || body_type(world, other) == Some(BodyType::Static) {
            return;
        }
        if world.get::<Conveyed>(other).is_none() {
            world.entity_mut(other).insert(Conveyed::default());
        }
    });
    world.subscribe::<Conveyed, crate::friction::TileFriction>(|world, entity, event| {
        if world.get::<Conveyed>(entity).is_some_and(|c| c.conveying) {
            event.modifier = 0.0;
        }
    });
    world.add_game_systems(Update, update.after(MovementSystems));
}

#[cfg(test)]
mod tests;
