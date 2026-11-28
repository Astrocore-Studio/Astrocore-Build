//! Огнестрел на клиенте: пока в режиме боя зажата кнопка стрельбы, серверу уходят просьбы
//! выстрелить в точку под курсором; кнопку отпустили — «перестал стрелять». Вспышка у
//! ствола — сущность мира клиента из прототипа (ADR-0020): идёт за оружием и гаснет.
//! Образец — `GunSystem` клиента (`Update`, `CreateEffect`), `TrackUserComponent`,
//! `TimedDespawnSystem` SS14 @ 2f4a2aad.
//!
//! Клиент не знает времени сервера, поэтому просьбы идут с темпом оружия, а лишние сервер
//! отклоняет (в SS14 клиент сверяется с предсказанным `NextFire`). Удержание стреляет и в
//! одиночном режиме, если включено `control.hold_to_attack_ranged`. Цель под курсором не
//! выбирается (`GetBestTarget`), подсветки света вспышки нет.

use astrocore_client::{Cursor, Game, Sprite};
use astrocore_console::{CVarDef, CVarFlags, ConfigWorldExt};
use astrocore_ecs::LifecycleWorldExt;
use astrocore_input::{BoundKeyState, InputWorldExt, functions};
use astrocore_map::{MapWorldExt, SpawnWorldExt, TransformWorldExt};
use astrocore_math::{Angle, Vec2};
use astrocore_net::{ClientNet, NetEntities, NetEntity, NetEvent, NetEventWorldExt};
use bevy::prelude::*;
use bevy_ecs::entity::Entity as GameEntity;
use bevy_ecs::world::World as GameWorld;

use crate::combat::CombatWorldExt;
use crate::guns::{Gun, MuzzleFlash, RequestShoot, RequestStopShoot, try_get_gun};
use crate::projectiles::TimedDespawn;

/// Удержание кнопки стреляет и одиночным (`ControlHoldToAttackRanged`).
pub const HOLD_TO_ATTACK_RANGED: CVarDef<bool> = CVarDef::new(
    "control.hold_to_attack_ranged",
    false,
    CVarFlags::CLIENTONLY.union(CVarFlags::ARCHIVE),
    "Удержание кнопки стреляет и в одиночном режиме",
);

/// Зажаты ли кнопки стрельбы. Ресурс мира клиента.
#[derive(bevy_ecs::resource::Resource, Debug, Default)]
struct GunInput {
    use_down: bool,
    secondary_down: bool,
    /// Когда ушла прошлая просьба, с часов клиента.
    last_request: f64,
}

/// Эффект идёт за сущностью (`TrackUserComponent`). Компонент мира клиента.
#[derive(bevy_ecs::component::Component, Debug, Clone, Copy)]
struct TrackUser {
    user: GameEntity,
    offset: Vec2,
}

/// Вспышка гаснет за время жизни. Компонент мира клиента.
#[derive(bevy_ecs::component::Component, Debug, Clone, Copy)]
struct Fade {
    lifetime: f32,
    elapsed: f32,
}

fn request_shots(time: Res<Time>, cursor: Res<Cursor>, mut game: ResMut<Game>) {
    let world = &mut game.0;
    let Some(player) = world.get_resource::<ClientNet>().and_then(|n| n.attached) else {
        return;
    };
    if !world.is_in_combat_mode(player) {
        return;
    }
    let Some(gun) = try_get_gun(world, player) else {
        return;
    };
    let (Some(component), Some(gun_net)) = (
        world.get::<Gun>(gun).cloned(),
        world.get::<NetEntity>(gun).copied(),
    ) else {
        return;
    };
    let (use_down, secondary_down, last) = world
        .get_resource::<GunInput>()
        .map_or((false, false, 0.0), |i| {
            (i.use_down, i.secondary_down, i.last_request)
        });
    let down = if component.use_key {
        use_down
    } else {
        secondary_down
    };
    if !down && !component.burst_activated {
        if component.shot_counter != 0 {
            world.send_net_event_to_server(&RequestStopShoot { gun: gun_net });
        }
        return;
    }
    let (Some(mouse), Some(at)) = (cursor.world, world.map_coordinates(player)) else {
        return;
    };
    // Не чаще темпа оружия (очередь — своим темпом).
    let rate = if component.burst_activated {
        component.burst_fire_rate
    } else {
        component.fire_rate_modified
    };
    let clock = time.elapsed_secs_f64();
    if rate > 0.0 && clock - last < 1.0 / f64::from(rate) {
        return;
    }
    if let Some(mut input) = world.get_resource_mut::<GunInput>() {
        input.last_request = clock;
    }
    let continuous = world.cvar(&HOLD_TO_ATTACK_RANGED);
    world.send_net_event_to_server(&RequestShoot {
        gun: gun_net,
        coordinates: (at.map, mouse, at.z),
        target: None,
        continuous,
    });
}

/// Вспышка у ствола (`CreateEffect`).
fn on_muzzle_flash(world: &mut GameWorld, event: &mut NetEvent<MuzzleFlash>) {
    let Some(gun) = world
        .get_resource::<NetEntities>()
        .and_then(|all| all.entity(event.event.uid))
    else {
        return;
    };
    let Some(at) = world.map_coordinates(gun) else {
        return;
    };
    let Some(place) = world.snap_to_grid_or_map(at) else {
        return;
    };
    let Ok(effect) = world.spawn_attached(&event.event.prototype, place) else {
        return;
    };
    let parent_rotation = world
        .parent(effect)
        .and_then(|p| world.world_transform(p))
        .map_or(0.0, |t| t.rotation.0);
    let _ = world.set_local_rotation(effect, Angle(event.event.angle.0 - parent_rotation));
    let lifetime = world
        .get::<TimedDespawn>(effect)
        .map_or(0.4, |d| d.lifetime);
    world.entity_mut(effect).insert((
        TrackUser {
            user: gun,
            offset: Vec2::new(0.5, 0.0),
        },
        Fade {
            lifetime,
            elapsed: 0.0,
        },
    ));
}

/// Эффекты идут за оружием, гаснут и исчезают (`UpdateEffects`, `TimedDespawn`).
fn update_effects(time: Res<Time>, mut game: ResMut<Game>) {
    let world = &mut game.0;
    let dt = time.delta_secs();
    let tracked: Vec<(GameEntity, TrackUser)> = world
        .query::<(GameEntity, &TrackUser)>()
        .iter(world)
        .map(|(e, t)| (e, *t))
        .collect();
    for (effect, track) in tracked {
        if !world.is_alive(track.user) {
            continue;
        }
        let Some(user) = world.world_transform(track.user) else {
            continue;
        };
        let mut position = user.position;
        if track.offset != Vec2::ZERO
            && let Some(own) = world.world_transform(effect)
        {
            position += own.rotation.rotate(track.offset);
        }
        let _ = world.set_world_position(effect, position);
    }
    let fading: Vec<(GameEntity, Fade)> = world
        .query::<(GameEntity, &Fade)>()
        .iter(world)
        .map(|(e, f)| (e, *f))
        .collect();
    for (effect, mut fade) in fading {
        fade.elapsed += dt;
        world.entity_mut(effect).insert(fade);
        if let Some(mut sprite) = world.get_mut::<Sprite>(effect) {
            sprite.color.a = (1.0 - fade.elapsed / fade.lifetime.max(f32::EPSILON)).max(0.0);
        }
    }
    // Время жизни — только у своих сущностей: сетевые удаляет сервер.
    let expired: Vec<GameEntity> = world
        .query_filtered::<(GameEntity, &mut TimedDespawn), bevy_ecs::query::Without<NetEntity>>()
        .iter_mut(world)
        .filter_map(|(e, mut d)| {
            d.lifetime -= dt;
            (d.lifetime <= 0.0).then_some(e)
        })
        .collect();
    for effect in expired {
        world.delete_entity(effect);
    }
}

/// Кнопки стрельбы и вспышки в мире клиента.
pub(crate) fn install(world: &mut GameWorld) {
    world.init_resource::<GunInput>();
    world.register_cvar(&HOLD_TO_ATTACK_RANGED);
    world.bind_input(crate::interaction::functions::USE, |world, args| {
        if let Some(mut input) = world.get_resource_mut::<GunInput>() {
            input.use_down = args.state == BoundKeyState::Down;
        }
        false
    });
    world.bind_input(functions::USE_SECONDARY, |world, args| {
        if let Some(mut input) = world.get_resource_mut::<GunInput>() {
            input.secondary_down = args.state == BoundKeyState::Down;
        }
        false
    });
    world.subscribe_net_event::<MuzzleFlash>(on_muzzle_flash);
}

/// Стрельба удержанием и эффекты.
pub struct GunsViewPlugin;

impl Plugin for GunsViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (request_shots, update_effects));
    }
}
