//! Разлом карпов: заряжается, на половине объявляет о себе станции и показывается на
//! картах, раз в полминуты выпускает карпов; заряженный — неуязвим. Сломанный или
//! сорванный с якоря во время зарядки ослабляет дракона. Образец — `DragonRiftSystem`
//! сервера и `DragonSystem` клиента (цвет по состоянию) SS14 @ 2f4a2aad.
//!
//! Как в SS14: карпы выходят и у заряженного разлома.
//! Нет пока: окраски карпов под дракона (`RandomSpriteComponent`), следования карпов за
//! драконом (ИИ NPC, `NPCBlackboard.FollowTarget`).

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{ComponentRemove, EventWorldExt, GameTime, LifecycleWorldExt};
use astrocore_loc::LocArg;
use astrocore_map::SpawnWorldExt;
use astrocore_map::{AnchorStateChanged, TransformWorldExt};
use astrocore_math::Color;
use astrocore_net::{AppearanceWorldExt, NetTarget};
use astrocore_prototypes::Prototypes;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{Dragon, DragonRift, DragonRiftState, RIFT_STATE_VISUALS};
use super::system::{rift_charged, rift_destroyed};
use crate::examine::{Examined, loc};

/// Звук объявления о разломе.
const NOTICE_SOUND: &str = "/Audio/Misc/notice1.ogg";

fn set_state(world: &mut World, rift: Entity, state: DragonRiftState) {
    if let Some(mut r) = world.get_mut::<DragonRift>(rift) {
        r.state = state;
    }
    world.set_appearance(rift, RIFT_STATE_VISUALS, state.name());
}

/// Разлом наполовину заряжен: объявление и метка на картах.
fn announce(world: &mut World, rift: Entity) {
    let location = world
        .map_coordinates(rift)
        .map(|at| crate::ghost::nearest_beacon_string(world, at))
        .map(|s| crate::examine::strip_markup(&s))
        .unwrap_or_default();
    let message = loc(
        world,
        "carp-rift-warning",
        &[("location", LocArg::from(location))],
    );
    crate::chat::dispatch_global_announcement(
        world,
        &message,
        None,
        false,
        Some(Color::rgba(1.0, 0.0, 0.0, 1.0).to_hex()),
    );
    world.play_global(&SoundSpecifier::path(NOTICE_SOUND), NetTarget::All);
    if let Some(mut beacon) = world.get_mut::<crate::ghost::NavMapBeacon>(rift) {
        beacon.enabled = true;
    }
}

/// Карпы из разлома.
fn spawn_carps(world: &mut World, rift: Entity, comp: &DragonRift) {
    if world.get_resource::<Prototypes>().is_none() {
        return;
    }
    let spawns = world.resource_scope(|world, prototypes: bevy_ecs::world::Mut<Prototypes>| {
        crate::container_fill::table_spawns(
            &comp.spawn,
            &prototypes,
            &mut crate::random::random(world),
        )
    });
    let Some(at) = world.coordinates(rift) else {
        return;
    };
    for prototype in spawns {
        let _ = world.spawn_attached(&prototype, at);
    }
}

/// Зарядка и выпуск карпов (`Update`).
pub fn update(world: &mut World) {
    let dt = world.resource::<GameTime>().frame_time();
    let mut rifts: Vec<Entity> = world
        .query_filtered::<Entity, bevy_ecs::query::With<DragonRift>>()
        .iter(world)
        .collect();
    rifts.sort();
    for rift in rifts {
        let Some(comp) = world.get::<DragonRift>(rift).cloned() else {
            continue;
        };
        if comp.state != DragonRiftState::Finished && comp.accumulator >= comp.max_accumulator {
            if let Some(dragon) = comp.dragon {
                rift_charged(world, dragon);
            }
            if let Some(mut r) = world.get_mut::<DragonRift>(rift) {
                r.accumulator = r.max_accumulator;
            }
            world.remove_comp::<crate::damage::Damageable>(rift);
            set_state(world, rift, DragonRiftState::Finished);
        } else if comp.state != DragonRiftState::Finished
            && let Some(mut r) = world.get_mut::<DragonRift>(rift)
        {
            r.accumulator += dt;
        }
        let almost = {
            let Some(mut r) = world.get_mut::<DragonRift>(rift) else {
                continue;
            };
            r.spawn_accumulator += dt;
            r.state < DragonRiftState::AlmostFinished && r.accumulator > r.max_accumulator / 2.0
        };
        if almost {
            set_state(world, rift, DragonRiftState::AlmostFinished);
            announce(world, rift);
        }
        let ready = {
            let Some(mut r) = world.get_mut::<DragonRift>(rift) else {
                continue;
            };
            let ready = r.spawn_accumulator > r.spawn_cooldown;
            if ready {
                r.spawn_accumulator -= r.spawn_cooldown;
            }
            ready.then(|| r.clone())
        };
        if let Some(comp) = ready {
            spawn_carps(world, rift, &comp);
        }
    }
}

/// Процент зарядки при осмотре (`OnExamined`).
fn on_examined(world: &mut World, rift: Entity, event: &mut Examined) {
    let Some(comp) = world.get::<DragonRift>(rift) else {
        return;
    };
    let percentage = (comp.accumulator / comp.max_accumulator * 100.0).round();
    let text = loc(
        world,
        "carp-rift-examine",
        &[("percentage", LocArg::from(f64::from(percentage)))],
    );
    event.push_markup(text, 0);
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<DragonRift, Examined>(on_examined);
    // Сорванный с якоря во время зарядки исчезает (`OnAnchorChange`).
    world.subscribe::<DragonRift, AnchorStateChanged>(|world, rift, event| {
        if !event.anchored
            && world
                .get::<DragonRift>(rift)
                .is_some_and(|r| r.state == DragonRiftState::Charging)
        {
            world.queue_delete(rift);
        }
    });
    // Разлом пропал — дракон ослаблен (`OnShutdown`).
    world.subscribe::<DragonRift, ComponentRemove>(|world, rift, _| {
        let Some(dragon) = world.get::<DragonRift>(rift).and_then(|r| r.dragon) else {
            return;
        };
        if world.get::<Dragon>(dragon).is_none_or(Dragon::weakened) {
            return;
        }
        rift_destroyed(world, dragon);
    });
}
