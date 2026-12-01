//! Дракон: призыв разломов действием, ослабление при потере разлома, смерть от бездействия
//! (взрыв кровавым дымом), рёв. Образец — `DragonSystem` сервера SS14 @ 2f4a2aad.
//!
//! Как в SS14: разломов не больше трёх и по одному за раз; без нового разлома за
//! `riftMaxAccumulator` секунд живой дракон взрывается; таймер стоит, пока последний
//! разлом заряжается, и у мёртвого.
//! Зомби-дракон снова вступает во фракцию драконов, чтобы карпы его не трогали.

use astrocore_audio::AudioWorldExt;
use astrocore_ecs::{ComponentRemove, EventWorldExt, GameTime, LifecycleWorldExt, MapInit};
use astrocore_loc::LocArg;
use astrocore_map::SpawnWorldExt;
use astrocore_map::{MapWorldExt, Transform, TransformWorldExt};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{
    CarpRiftsCondition, Dragon, DragonRift, DragonRiftState, SPAWN_RIFT_EVENT,
};
use crate::actions::{ActionEvent, ActionsWorldExt};
use crate::examine::loc;
use crate::mobs::{MobState, MobStateChanged, MobStateWorldExt};
use crate::movement_speed::{RefreshMovementSpeedModifiers, refresh_movement_speed_modifiers};
use crate::popups::{PopupType, PopupWorldExt};

/// Дальность между разломами (`RiftRange`).
pub const RIFT_RANGE: f32 = 15.0;
/// Радиус без космоса вокруг разлома (`RiftTileRadius`).
pub const RIFT_TILE_RADIUS: f32 = 2.0;
/// Разломов у дракона (`RiftsAllowed`).
pub const RIFTS_ALLOWED: usize = 3;

fn dragon(world: &World, uid: Entity) -> Option<Dragon> {
    world.get::<Dragon>(uid).cloned()
}

fn popup(world: &mut World, uid: Entity, key: &str, args: &[(&str, LocArg)]) {
    let text = loc(world, key, args);
    world.popup_entity_for(&text, uid, uid, PopupType::Small);
}

/// Состояние разлома, если он ещё есть.
fn rift_state(world: &World, rift: Entity) -> Option<DragonRiftState> {
    world.get::<DragonRift>(rift).map(|r| r.state)
}

/// Рёв (`Roar`): у дракона или в точке.
fn roar(world: &mut World, uid: Entity, at_position: bool) {
    let Some(sound) = world.get::<Dragon>(uid).and_then(|d| d.sound_roar.clone()) else {
        return;
    };
    match world.map_coordinates(uid).filter(|_| at_position) {
        Some(at) => world.play_at(&sound, at, None),
        None => world.play_entity(&sound, uid, None),
    }
}

/// Таймеры ослабления и бездействия (`Update`).
pub fn update(world: &mut World) {
    let dt = world.resource::<GameTime>().frame_time();
    let mut dragons: Vec<Entity> = world
        .query_filtered::<Entity, bevy_ecs::query::With<Dragon>>()
        .iter(world)
        .collect();
    dragons.sort();
    for uid in dragons {
        let Some(comp) = dragon(world, uid) else {
            continue;
        };
        if comp.weakened_accumulator > 0.0 {
            let left = comp.weakened_accumulator - dt;
            if let Some(mut d) = world.get_mut::<Dragon>(uid) {
                d.weakened_accumulator = left.max(0.0);
            }
            if left < 0.0 {
                refresh_movement_speed_modifiers(world, uid);
            }
        }
        if comp.rifts.len() >= RIFTS_ALLOWED {
            continue;
        }
        if let Some(&last) = comp.rifts.last()
            && rift_state(world, last).is_some_and(|s| s != DragonRiftState::Finished)
        {
            if let Some(mut d) = world.get_mut::<Dragon>(uid) {
                d.rift_accumulator = 0.0;
            }
            continue;
        }
        if !world.is_mob_dead(uid)
            && let Some(mut d) = world.get_mut::<Dragon>(uid)
        {
            d.rift_accumulator += dt;
        }
        let Some(comp) = dragon(world, uid) else {
            continue;
        };
        if comp.rift_accumulator < comp.rift_max_accumulator {
            continue;
        }
        roar(world, uid, true);
        if let Some(at) = world.coordinates(uid)
            && let Ok(smoke) = world.spawn_attached(&comp.smoke_prototype, at)
            && let Some((duration, spread)) = world
                .get::<crate::smoke::Smoke>(smoke)
                .map(|s| (s.duration, s.spread_amount))
        {
            let mut solution = comp.smoke_solution.clone();
            crate::smoke::start_smoke(world, smoke, &mut solution, duration, spread);
        }
        crate::gibbing::gib(world, uid, true);
    }
}

/// Призыв разлома (`OnSpawnRift`).
fn on_spawn_rift(world: &mut World, uid: Entity, event: &mut ActionEvent) {
    if event.kind != SPAWN_RIFT_EVENT {
        return;
    }
    let Some(comp) = dragon(world, uid) else {
        return;
    };
    if comp.weakened() {
        popup(world, uid, "carp-rift-weakened", &[]);
        return;
    }
    if comp.rifts.len() >= RIFTS_ALLOWED {
        popup(world, uid, "carp-rift-max", &[]);
        return;
    }
    if let Some(&last) = comp.rifts.last()
        && rift_state(world, last).is_some_and(|s| s != DragonRiftState::Finished)
    {
        popup(world, uid, "carp-rift-duplicate", &[]);
        return;
    }
    let Some(grid) = world
        .get::<Transform>(uid)
        .and_then(Transform::grid)
        .filter(|g| world.get::<astrocore_map::MapGrid>(*g).is_some())
    else {
        popup(world, uid, "carp-rift-anchor", &[]);
        return;
    };
    let Some(here) = world.map_coordinates(uid) else {
        return;
    };
    let mut rifts: Vec<Entity> = world
        .query_filtered::<Entity, bevy_ecs::query::With<DragonRift>>()
        .iter(world)
        .collect();
    rifts.sort();
    for rift in rifts {
        let Some(there) = world.map_coordinates(rift) else {
            continue;
        };
        if there.map == here.map && there.position.distance(here.position) <= RIFT_RANGE {
            let range = LocArg::from(f64::from(RIFT_RANGE));
            popup(world, uid, "carp-rift-proximity", &[("proximity", range)]);
            return;
        }
    }
    for cell in crate::turf::tiles_in_circle(world, grid, here, RIFT_TILE_RADIUS, false) {
        if !crate::turf::is_space_at(world, grid, cell) {
            continue;
        }
        let radius = LocArg::from(f64::from(RIFT_TILE_RADIUS));
        popup(
            world,
            uid,
            "carp-rift-space-proximity",
            &[("proximity", radius)],
        );
        return;
    }
    let Some(at) = world.snap_to_grid_or_map(here) else {
        return;
    };
    let Ok(rift) = world.spawn_attached(&comp.rift_prototype, at) else {
        return;
    };
    if let Some(mut d) = world.get_mut::<Dragon>(uid) {
        d.rifts.push(rift);
    }
    if let Some(mut r) = world.get_mut::<DragonRift>(rift) {
        r.dragon = Some(uid);
    }
    // Как в SS14: событие не помечается обработанным — задержка действия не начинается.
}

/// Цель «разломы» разума дракона.
fn carp_rifts_objective(world: &World, uid: Entity) -> Option<Entity> {
    let mind = crate::mind::mind_of(world, uid)?;
    world
        .get::<crate::mind::Mind>(mind)?
        .objectives
        .iter()
        .copied()
        .find(|o| world.get::<CarpRiftsCondition>(*o).is_some())
}

/// Убрать разломы (`DeleteRifts`); `reset_role` — обнулить заряженные в цели.
pub fn delete_rifts(world: &mut World, uid: Entity, reset_role: bool) {
    let Some(rifts) = world
        .get_mut::<Dragon>(uid)
        .map(|mut d| std::mem::take(&mut d.rifts))
    else {
        return;
    };
    for rift in rifts {
        world.queue_delete(rift);
    }
    if !reset_role {
        return;
    }
    if let Some(objective) = carp_rifts_objective(world, uid)
        && let Some(mut c) = world.get_mut::<CarpRiftsCondition>(objective)
    {
        c.rifts_charged = 0;
    }
}

/// Разлом зарядился (`RiftCharged`).
pub fn rift_charged(world: &mut World, uid: Entity) {
    if world.get::<Dragon>(uid).is_none() {
        return;
    }
    if let Some(objective) = carp_rifts_objective(world, uid)
        && let Some(mut c) = world.get_mut::<CarpRiftsCondition>(objective)
    {
        c.rifts_charged += 1;
    }
}

/// Разлом разрушен (`RiftDestroyed`): дракон ослаблен.
pub fn rift_destroyed(world: &mut World, uid: Entity) {
    let Some(mut comp) = world.get_mut::<Dragon>(uid) else {
        return;
    };
    comp.weakened_accumulator = comp.weakened_duration;
    refresh_movement_speed_modifiers(world, uid);
    popup(world, uid, "carp-rift-destroyed", &[]);
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<Dragon, MapInit>(|world, uid, _| {
        roar(world, uid, false);
        let Some(proto) = world
            .get::<Dragon>(uid)
            .map(|d| d.spawn_rift_action.clone())
        else {
            return;
        };
        let action = world.add_action(uid, &proto, None);
        if let Some(mut d) = world.get_mut::<Dragon>(uid) {
            d.spawn_rift_action_entity = action;
        }
    });
    world.subscribe::<Dragon, ComponentRemove>(|world, uid, _| delete_rifts(world, uid, false));
    // Карпы не нападают на зомби-дракона (`OnZombified`).
    world.subscribe::<Dragon, crate::zombies::components::EntityZombified>(|world, uid, _| {
        if let Some(faction) = world.get::<Dragon>(uid).map(|d| d.faction.clone()) {
            crate::npc_faction::add_faction(world, uid, &faction, true);
        }
    });
    world.subscribe::<Dragon, ActionEvent>(on_spawn_rift);
    world.subscribe::<Dragon, RefreshMovementSpeedModifiers>(|world, uid, event| {
        if world.get::<Dragon>(uid).is_some_and(Dragon::weakened) {
            event.modify_speed(0.5, 0.5);
        }
    });
    world.subscribe::<Dragon, MobStateChanged>(|world, uid, event| {
        if event.new_state != MobState::Dead {
            return;
        }
        if let Some(sound) = world.get::<Dragon>(uid).and_then(|d| d.sound_death.clone()) {
            world.play_entity(&sound, uid, None);
        }
        delete_rifts(world, uid, false);
    });
}
