//! Снаряды: летят с оружия, при касании твёрдого тела наносят урон и исчезают. Образец —
//! `SharedProjectileSystem` и `ProjectileSystem` SS14 @ 2f4a2aad, `TimedDespawnSystem`
//! Robust @ 1afd692.
//!
//! Снаряд за такт пролетает больше клетки (40 м/с), поэтому кроме касания фикстур путь за
//! такт проверяется лучом: так снаряд не проскакивает сквозь тонкие стены. Цель узнаёт о
//! попадании событием `HitByProjectile` (в SS14 цель ловит `StartCollideEvent` сама).
//!
//! Попадание — как `ProjectileSystem.OnStartCollide` сервера: попытка отражения целью
//! (`reflect.rs`), урон по вариантам (`ComplexProjectileDamage`), пробитие разрушаемых
//! целей, звук по типу урона, эффект попадания клиентам (`ImpactEffectEvent`, клиентская
//! сущность, ADR-0020). Застревание снарядов и брошенных вещей в цели (`EmbeddableProjectile`:
//! вынуть рукой с задержкой), прицельные цели (`RequireProjectileTarget`: лежачих задевает
//! только снаряд, пущенный в них). Нет пока: красной вспышки и толчка камеры цели.

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{
    EventWorldExt, GameTime, GameWorldExt, LifecycleWorldExt, RegistryWorldExt, Update,
};
use astrocore_map::TransformWorldExt;
use astrocore_physics::{
    BodyStatus, BodyType, CollisionGroups, Fixtures, Physics, PhysicsWorldExt, PreventCollide, Ray,
    RayWorldExt, StartCollide,
};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::damage::{DamageSpecifier, DamageableWorldExt};

/// Фикстура снаряда, которой он попадает (`ProjectileFixture`).
pub const PROJECTILE_FIXTURE: &str = "projectile";
/// Скорость снаряда по умолчанию, м/с (`SharedGunSystem.ProjectileSpeed`).
pub const PROJECTILE_SPEED: f32 = 40.0;

/// Снаряд (`ProjectileComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Projectile {
    #[serde(default)]
    pub damage: DamageSpecifier,
    #[serde(default = "yes")]
    pub delete_on_collide: bool,
    #[serde(default)]
    pub ignore_resistances: bool,
    #[serde(default)]
    pub sound_hit: Option<SoundSpecifier>,
    #[serde(default)]
    pub only_collide_when_shot: bool,
    #[serde(default)]
    pub projectile_spent: bool,
    /// Сколько секунд снаряд не задевает стрелка (`DelayToAcknowledgeShooter`).
    #[serde(default = "one")]
    pub delay_to_acknowledge_shooter: f64,
    /// Поворот спрайта снаряда относительно направления полёта.
    #[serde(default)]
    pub angle: astrocore_math::Angle,
    /// Эффект попадания — прототип клиентской сущности.
    #[serde(default)]
    pub impact_effect: Option<String>,
    #[serde(default)]
    pub force_sound: bool,
    /// Сколько урона снаряд может пройти насквозь (0 — не пробивает).
    #[serde(default)]
    pub penetration_threshold: crate::fixed_point::FixedPoint2,
    #[serde(default)]
    pub penetration_damage_type_requirement: Option<Vec<String>>,
    #[serde(default)]
    pub penetration_amount: crate::fixed_point::FixedPoint2,
    #[serde(skip)]
    pub shooter: Option<Entity>,
    #[serde(skip)]
    pub weapon: Option<Entity>,
    #[serde(skip)]
    pub when_to_stop_ignoring_shooter: f64,
}

fn yes() -> bool {
    true
}
fn one() -> f64 {
    1.0
}

/// Исчезает через время (`TimedDespawnComponent`).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimedDespawn {
    /// Сколько секунд осталось.
    #[serde(default = "five")]
    pub lifetime: f32,
}

fn five() -> f32 {
    5.0
}

/// Снаряд попал (`ProjectileHitEvent`). Поднимается на снаряде.
#[derive(Debug, Clone)]
pub struct ProjectileHit {
    pub damage: DamageSpecifier,
    pub target: Entity,
    pub shooter: Option<Entity>,
}

/// Перед попаданием (`BeforeProjectileHitEvent`): можно сменить урон. На снаряде.
#[derive(Debug, Clone)]
pub struct BeforeProjectileHit {
    pub damage: DamageSpecifier,
    pub target: Entity,
    pub shooter: Option<Entity>,
}

/// Эффект попадания (`ImpactEffectEvent`). Сервер → клиенты.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImpactEffect {
    pub prototype: String,
    pub parent: astrocore_net::NetEntity,
    pub position: astrocore_math::Vec2,
}

/// Вариант урона по целям (`DamageOption`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DamageOption {
    pub damage: DamageSpecifier,
    #[serde(default)]
    pub whitelist: Option<crate::whitelist::EntityWhitelist>,
    #[serde(default)]
    pub blacklist: Option<crate::whitelist::EntityWhitelist>,
}

/// Урон по целям (`ComplexProjectileDamageComponent`): первый подходящий вариант.
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComplexProjectileDamage {
    #[serde(default)]
    pub damage_options: Vec<DamageOption>,
}

/// Снаряд пущен в эту цель (`TargetedProjectileComponent`).
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct TargetedProjectile {
    pub target: Entity,
}

/// В цель попадает только пущенный в неё снаряд, пока она лежит
/// (`RequireProjectileTargetComponent`).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RequireProjectileTarget {
    #[serde(default = "yes")]
    pub active: bool,
}

/// В сущность попал снаряд. Поднимается на цели.
#[derive(Debug, Clone, Copy)]
pub struct HitByProjectile {
    pub projectile: Entity,
    pub shooter: Option<Entity>,
}

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

/// Выпустить снаряд (`ShootProjectile`): скорость по направлению, стрелок, поворот.
pub fn shoot_projectile(
    world: &mut World,
    projectile: Entity,
    direction: astrocore_math::Vec2,
    gun_velocity: astrocore_math::Vec2,
    gun: Option<Entity>,
    user: Option<Entity>,
    speed: f32,
) {
    if world.get::<Physics>(projectile).is_none() {
        world.entity_mut(projectile).insert(Physics::default());
    }
    // В данных снарядов тип тела часто не задан, а неподвижное тело скорость не берёт.
    if world
        .get::<Physics>(projectile)
        .is_some_and(|b| b.body_type == BodyType::Static)
    {
        world.set_body_type(projectile, BodyType::Dynamic);
    }
    world.set_body_status(projectile, BodyStatus::InAir);
    let length = direction.length();
    let direction = if length > 0.0 {
        direction / length
    } else {
        direction
    };
    world.set_linear_velocity(projectile, gun_velocity + direction * speed);
    let delay = world
        .get::<Projectile>(projectile)
        .map_or(1.0, |p| p.delay_to_acknowledge_shooter);
    let time = now(world);
    if let Some(mut component) = world.get_mut::<Projectile>(projectile) {
        component.weapon = gun;
        component.shooter = user.or(gun);
        component.when_to_stop_ignoring_shooter = time + delay;
    }
    let parent_rotation = world
        .parent(projectile)
        .and_then(|p| world.world_transform(p))
        .map_or(0.0, |p| p.rotation.0);
    let offset = world
        .get::<Projectile>(projectile)
        .map_or(0.0, |p| p.angle.0);
    let angle = astrocore_math::Angle::from_world_vec(direction).0 + offset - parent_rotation;
    let _ = world.set_local_rotation(projectile, astrocore_math::Angle(angle));
}

fn ignores(world: &World, projectile: &Projectile, other: Entity) -> bool {
    now(world) < projectile.when_to_stop_ignoring_shooter
        && (Some(other) == projectile.shooter || Some(other) == projectile.weapon)
}

/// Лежачую цель снаряд пролетает, если пущен не в неё (`RequireProjectileTargetSystem.
/// PreventCollide`); из ящика попадает во всех.
fn passes_over(world: &World, projectile: Entity, other: Entity) -> bool {
    if !world
        .get::<RequireProjectileTarget>(other)
        .is_some_and(|r| r.active)
    {
        return false;
    }
    if world
        .get::<TargetedProjectile>(projectile)
        .map(|t| t.target)
        == Some(other)
    {
        return false;
    }
    let Some(shooter) = world.get::<Projectile>(projectile).and_then(|p| p.shooter) else {
        return false;
    };
    if !world.is_alive(shooter) {
        return false;
    }
    !astrocore_map::ContainerWorldExt::is_in_container_or_nested(world, shooter)
}

/// Попадание в цель (`OnStartCollide`).
pub fn hit(world: &mut World, projectile: Entity, target: Entity) {
    let Some(component) = world.get::<Projectile>(projectile).cloned() else {
        return;
    };
    if component.projectile_spent
        || (component.weapon.is_none() && component.only_collide_when_shot)
    {
        return;
    }
    // Отразили — снаряд теперь «пущен» отразившим.
    if crate::reflect::projectile_reflect_attempt(world, target, projectile) {
        if let Some(mut component) = world.get_mut::<Projectile>(projectile) {
            component.shooter = Some(target);
        }
        return;
    }
    let mut before = BeforeProjectileHit {
        damage: component.damage.clone(),
        target,
        shooter: component.shooter,
    };
    world.raise(projectile, &mut before);
    let mut event = ProjectileHit {
        damage: before.damage,
        target,
        shooter: component.shooter,
    };
    world.raise(projectile, &mut event);
    world.raise(
        target,
        &mut HitByProjectile {
            projectile,
            shooter: component.shooter,
        },
    );
    let mut spent = true;
    let mut dealt = DamageSpecifier::default();
    if world.is_alive(target) {
        let destroyed_at = crate::destructible::destroyed_at(world, target);
        let current = world
            .get::<crate::damage::Damageable>(target)
            .map(|d| d.damage.total())
            .unwrap_or_default();
        let required = (destroyed_at - current).max(crate::fixed_point::FixedPoint2::ZERO);
        dealt = world.change_damage(
            target,
            &event.damage,
            component.ignore_resistances,
            true,
            component.shooter,
        );
        if !dealt.is_empty() {
            let projectile_name = astrocore_loc::EntityNameWorldExt::entity_name(world, projectile);
            let shooter = component
                .shooter
                .filter(|s| world.is_alive(*s))
                .map_or_else(
                    || "a now deleted entity (grenade?)".to_owned(),
                    |s| astrocore_loc::EntityNameWorldExt::entity_name(world, s),
                );
            let target_name = astrocore_loc::EntityNameWorldExt::entity_name(world, target);
            let total = dealt.total();
            crate::admin_logs::add_admin_log(
                world,
                crate::admin_logs::LogType::BulletHit,
                crate::admin_logs::LogImpact::Medium,
                &format!(
                    "Projectile {projectile_name} shot by {shooter} hit {target_name} and dealt {total} damage"
                ),
                &[],
                &[],
            );
            spent = !try_penetrate(world, projectile, &dealt, required);
        }
    }
    if let Some(mut component) = world.get_mut::<Projectile>(projectile) {
        component.projectile_spent = spent;
    }
    if world.is_alive(target) {
        crate::hitscan::play_impact_sound(
            world,
            target,
            Some(&dealt),
            component.sound_hit.as_ref(),
            component.force_sound,
        );
    }
    if component.delete_on_collide && spent {
        world.queue_delete(projectile);
    }
    if let Some(prototype) = &component.impact_effect
        && let Some(coordinates) = world.coordinates(projectile)
        && let Some(parent) = world
            .get::<astrocore_net::NetEntity>(coordinates.parent)
            .copied()
        && let Some(at) = world.map_coordinates(projectile)
    {
        let effect = ImpactEffect {
            prototype: prototype.clone(),
            parent,
            position: coordinates.position,
        };
        for session in crate::popups::sessions_seeing(world, at) {
            astrocore_net::NetEventWorldExt::send_net_event(
                world,
                astrocore_net::NetTarget::Session(session),
                &effect,
            );
        }
    }
}

/// Пройдёт ли снаряд насквозь (`TryPenetrate`).
fn try_penetrate(
    world: &mut World,
    projectile: Entity,
    damage: &DamageSpecifier,
    required: crate::fixed_point::FixedPoint2,
) -> bool {
    let Some(mut component) = world.get_mut::<Projectile>(projectile) else {
        return false;
    };
    if component.penetration_threshold == crate::fixed_point::FixedPoint2::ZERO {
        return false;
    }
    if let Some(types) = &component.penetration_damage_type_requirement
        && types.iter().any(|t| !damage.types.contains_key(t))
    {
        return false;
    }
    // Цель, которая не разрушится, «держит» пулю.
    if damage.total() < required {
        return false;
    }
    if !component.projectile_spent {
        component.penetration_amount += required;
        if component.penetration_amount >= component.penetration_threshold {
            return false;
        }
    }
    true
}

fn on_start_collide(world: &mut World, projectile: Entity, event: &mut StartCollide) {
    if event.our_fixture != PROJECTILE_FIXTURE {
        return;
    }
    let other_hard = world
        .get::<Fixtures>(event.other_entity)
        .and_then(|f| f.fixtures.get(&event.other_fixture))
        .is_some_and(|f| f.hard);
    if !other_hard {
        return;
    }
    hit(world, projectile, event.other_entity);
}

/// Путь за такт лучом: первое твёрдое тело на пути получает попадание.
fn sweep(world: &mut World) {
    let dt = world.resource::<GameTime>().frame_time();
    let flying: Vec<(Entity, astrocore_math::Vec2, CollisionGroups)> = world
        .query::<(Entity, &Projectile, &Physics, &Fixtures)>()
        .iter(world)
        .filter(|(_, p, body, _)| {
            !p.projectile_spent && body.linear_velocity != astrocore_math::Vec2::ZERO
        })
        .filter_map(|(e, _, body, fixtures)| {
            let mask = fixtures.fixtures.get(PROJECTILE_FIXTURE)?.mask;
            Some((e, body.linear_velocity, mask))
        })
        .collect();
    for (projectile, velocity, mask) in flying {
        let (Some(origin), Some(component)) = (
            world.map_coordinates(projectile),
            world.get::<Projectile>(projectile).cloned(),
        ) else {
            continue;
        };
        let ray = Ray {
            origin,
            direction: velocity,
            max_distance: velocity.length() * dt,
            mask,
        };
        let target = world
            .intersect_ray(
                ray,
                &|e| {
                    e == projectile
                        || ignores(world, &component, e)
                        || passes_over(world, projectile, e)
                },
                true,
            )
            .first()
            .map(|h| h.entity);
        if let Some(target) = target {
            hit(world, projectile, target);
        }
    }
}

fn despawn(world: &mut World) {
    let dt = world.resource::<GameTime>().frame_time();
    let expired: Vec<Entity> = world
        .query::<(Entity, &mut TimedDespawn)>()
        .iter_mut(world)
        .filter_map(|(e, mut d)| {
            d.lifetime -= dt;
            (d.lifetime <= 0.0).then_some(e)
        })
        .collect();
    for entity in expired {
        world.raise(entity, &mut crate::spawners::TimedDespawnEvent);
        world.queue_delete(entity);
    }
}

// Застревание.

fn five_speed() -> f32 {
    5.0
}
fn three_seconds() -> Option<f32> {
    Some(3.0)
}

/// Застревает в цели (`EmbeddableProjectileComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbeddableProjectile {
    #[serde(default = "five_speed")]
    pub minimum_speed: f32,
    #[serde(default)]
    pub delete_on_remove: bool,
    /// Сколько секунд вынимать; `None` — не вынуть.
    #[serde(default = "three_seconds")]
    pub removal_time: Option<f32>,
    #[serde(default = "yes")]
    pub embed_on_throw: bool,
    #[serde(default)]
    pub offset: astrocore_math::Vec2,
    #[serde(default)]
    pub sound: Option<SoundSpecifier>,
    #[serde(skip)]
    pub embedded_into: Option<Entity>,
}

/// Что застряло в сущности (`EmbeddedContainerComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq)]
pub struct EmbeddedContainer {
    pub embedded_objects: Vec<Entity>,
}

/// Застрял (`EmbedEvent`). На застрявшем.
#[derive(Debug, Clone, Copy)]
pub struct Embed {
    pub shooter: Option<Entity>,
    pub embedded: Entity,
}

/// Снаряд застрял (`ProjectileEmbedEvent`). На снаряде.
#[derive(Debug, Clone, Copy)]
pub struct ProjectileEmbed {
    pub shooter: Option<Entity>,
    pub weapon: Option<Entity>,
    pub embedded: Entity,
}

/// Вынут (`EmbedDetachEvent`). На застрявшем.
#[derive(Debug, Clone, Copy)]
pub struct EmbedDetach {
    pub detached_by: Option<Entity>,
    pub embedded: Entity,
}

/// Вынуть рукой (`RemoveEmbeddedProjectileEvent`).
#[derive(Debug, Clone, Copy, Default)]
pub struct RemoveEmbeddedProjectileDoAfter;

/// Застрять в цели (`EmbedAttach`).
pub fn embed_attach(world: &mut World, uid: Entity, target: Entity, user: Option<Entity>) {
    let Some(component) = world.get::<EmbeddableProjectile>(uid).cloned() else {
        return;
    };
    world.set_linear_velocity(uid, astrocore_math::Vec2::ZERO);
    world.set_body_type(uid, BodyType::Static);
    let _ = world.set_parent(uid, target);
    if component.offset != astrocore_math::Vec2::ZERO
        && let Some(transform) = world.get::<astrocore_map::Transform>(uid).cloned()
    {
        let mut rotation = transform.local_rotation();
        if let Some(throwing) = world.get::<crate::throwing::ThrowingAngle>(uid) {
            rotation = rotation + throwing.angle;
        }
        let _ = world.set_local_position(
            uid,
            transform.local_position() + rotation.rotate(component.offset),
        );
    }
    if let Some(sound) = &component.sound {
        world.play_entity(sound, uid, None);
    }
    if let Some(mut component) = world.get_mut::<EmbeddableProjectile>(uid) {
        component.embedded_into = Some(target);
    }
    world.raise(
        uid,
        &mut Embed {
            shooter: user,
            embedded: target,
        },
    );
    if world.get::<EmbeddedContainer>(target).is_none() {
        world
            .entity_mut(target)
            .insert(EmbeddedContainer::default());
    }
    if let Some(mut container) = world.get_mut::<EmbeddedContainer>(target)
        && !container.embedded_objects.contains(&uid)
    {
        container.embedded_objects.push(uid);
    }
}

/// Вынуть из цели (`EmbedDetach`).
pub fn embed_detach(world: &mut World, uid: Entity, user: Option<Entity>) {
    let Some(component) = world.get::<EmbeddableProjectile>(uid).cloned() else {
        return;
    };
    let Some(embedded_into) = component.embedded_into else {
        return;
    };
    if let Some(mut container) = world.get_mut::<EmbeddedContainer>(embedded_into) {
        container.embedded_objects.retain(|e| *e != uid);
        if container.embedded_objects.is_empty() {
            world
                .entity_mut(embedded_into)
                .remove::<EmbeddedContainer>();
        }
    }
    if component.delete_on_remove {
        world.queue_delete(uid);
        return;
    }
    let Some(at) = world.map_coordinates(uid) else {
        return;
    };
    world.set_body_type(uid, BodyType::Dynamic);
    if let Some(place) = astrocore_map::MapWorldExt::snap_to_grid_or_map(world, at) {
        let _ = world.set_coordinates(uid, place, None);
    }
    if let Some(mut component) = world.get_mut::<EmbeddableProjectile>(uid) {
        component.embedded_into = None;
    }
    // Вынутый снаряд снова может ранить.
    if let Some(mut projectile) = world.get_mut::<Projectile>(uid) {
        projectile.shooter = None;
        projectile.weapon = None;
        projectile.projectile_spent = false;
    }
    world.raise(
        uid,
        &mut EmbedDetach {
            detached_by: user,
            embedded: embedded_into,
        },
    );
    if user.is_some() {
        world.raise(
            uid,
            &mut crate::throwing::Land {
                user,
                play_sound: true,
            },
        );
    }
    world.wake_body(uid);
}

fn on_embed_activate(
    world: &mut World,
    uid: Entity,
    event: &mut crate::interaction::ActivateInWorld,
) {
    let Some(removal) = world
        .get::<EmbeddableProjectile>(uid)
        .and_then(|e| e.removal_time)
    else {
        return;
    };
    let is_static = world
        .get::<Physics>(uid)
        .is_some_and(|b| b.body_type == BodyType::Static);
    if event.handled || !event.complex || !is_static {
        return;
    }
    event.handled = true;
    let args = crate::do_after::DoAfterArgs::new(
        event.user,
        f64::from(removal),
        Some(uid),
        None,
        Some(uid),
    );
    crate::do_after::DoAfterWorldExt::try_start_do_after(
        world,
        args,
        RemoveEmbeddedProjectileDoAfter,
    );
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Projectile>();
    world.register_data_component::<TimedDespawn>();
    world.register_data_component::<ComplexProjectileDamage>();
    world.register_data_component::<RequireProjectileTarget>();
    world.register_data_component::<EmbeddableProjectile>();
    astrocore_net::NetEventWorldExt::register_net_event::<ImpactEffect>(world);
    if !side.is_server() {
        return;
    }
    world.subscribe::<ComplexProjectileDamage, BeforeProjectileHit>(|world, uid, event| {
        let Some(options) = world
            .get::<ComplexProjectileDamage>(uid)
            .map(|c| c.damage_options.clone())
        else {
            return;
        };
        for option in options {
            if crate::whitelist::check_both(
                world,
                event.target,
                option.blacklist.as_ref(),
                option.whitelist.as_ref(),
            ) {
                event.damage = option.damage;
                return;
            }
        }
    });
    world.subscribe::<RequireProjectileTarget, PreventCollide>(|world, uid, event| {
        if !event.cancelled
            && world.get::<Projectile>(event.other_entity).is_some()
            && passes_over(world, event.other_entity, uid)
        {
            event.cancelled = true;
        }
    });
    world.subscribe::<RequireProjectileTarget, crate::standing::Stood>(|world, uid, _| {
        if let Some(mut require) = world.get_mut::<RequireProjectileTarget>(uid) {
            require.active = false;
        }
    });
    world.subscribe::<RequireProjectileTarget, crate::standing::Downed>(|world, uid, _| {
        if let Some(mut require) = world.get_mut::<RequireProjectileTarget>(uid) {
            require.active = true;
        }
    });
    world.subscribe::<EmbeddableProjectile, ProjectileHit>(|world, uid, event| {
        let (target, shooter) = (event.target, event.shooter);
        embed_attach(world, uid, target, shooter);
        let Some(projectile) = world.get::<Projectile>(uid).cloned() else {
            return;
        };
        world.raise(
            uid,
            &mut ProjectileEmbed {
                shooter: projectile.shooter,
                weapon: projectile.weapon,
                embedded: target,
            },
        );
    });
    world.subscribe::<EmbeddableProjectile, crate::throwing::ThrowDoHit>(|world, uid, event| {
        if world
            .get::<EmbeddableProjectile>(uid)
            .is_some_and(|e| e.embed_on_throw)
        {
            let target = event.target;
            embed_attach(world, uid, target, None);
        }
    });
    world.subscribe::<EmbeddableProjectile, crate::interaction::ActivateInWorld>(on_embed_activate);
    world.subscribe::<EmbeddableProjectile, crate::do_after::DoAfterDone<RemoveEmbeddedProjectileDoAfter>>(
        |world, uid, event| {
            if event.cancelled {
                return;
            }
            let user = event.user;
            embed_detach(world, uid, Some(user));
            crate::hands::HandsWorldExt::try_pickup_any_hand(world, user, uid, true);
        },
    );
    world.subscribe::<EmbeddedContainer, astrocore_ecs::EntityTerminating>(|world, uid, _| {
        let embedded = world
            .get::<EmbeddedContainer>(uid)
            .map(|c| c.embedded_objects.clone())
            .unwrap_or_default();
        for object in embedded {
            embed_detach(world, object, None);
        }
    });
    world.subscribe::<Projectile, PreventCollide>(|world, projectile, event| {
        if let Some(component) = world.get::<Projectile>(projectile).cloned()
            && ignores(world, &component, event.other_entity)
        {
            event.cancelled = true;
        }
    });
    world.subscribe::<Projectile, StartCollide>(on_start_collide);
    world.add_game_systems(Update, (sweep, despawn));
}

#[cfg(test)]
pub(crate) mod tests;
