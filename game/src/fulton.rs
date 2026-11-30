//! Фултон: щелчок пачкой по разложенному маяку связывает её с ним (по сложенному — разрывает
//! связь); по незакреплённому предмету или закрепляемому вне контейнера — 3 с действия
//! (сдвинулся — прервано), тратится один фултон, на цели — шар; через 45 с цель переносится к
//! маяку (со сдвигом до 1,5), если маяк цел и не в контейнере; глаголом шар снимают, при
//! укладке в контейнер он пропадает; осмотр — сколько осталось. Отделённая стопка помнит маяк.
//! Образец — `SharedFultonSystem`, `FultonSystem` (сервера), `FultonComponent`,
//! `FultonedComponent`, `FultonBeaconComponent`, `FultonedDoAfterEvent` SS14 @ 2f4a2aad.
//!
//! Как в SS14: сообщения «нельзя» и «уже на шаре» уходят самой пачке — их никто не видит.
//!
//! Нет пока: анимации подъёма на клиенте (`FultonAnimationMessage`) — вместе с эффектами.

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{
    ComponentShutdown, ComponentStartup, EventWorldExt, GameTime, GameWorldExt, LifecycleWorldExt,
    RegistryWorldExt, Update,
};
use astrocore_loc::LocArg;
use astrocore_map::{
    ContainerWorldExt, EntGotInsertedIntoContainer, EntityCoordinates, SpawnWorldExt, Transform,
    TransformWorldExt,
};
use astrocore_math::Vec2;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::do_after::{DoAfterArgs, DoAfterDone, DoAfterWorldExt};
use crate::examine::{Examined, loc};
use crate::interaction::AfterInteract;
use crate::popups::{PopupType, PopupWorldExt};
use crate::stack::{StackSplit, StackWorldExt};
use crate::verbs::{GetVerbs, Verb, VerbKind};
use crate::whitelist::EntityWhitelist;

/// Шар над целью (`EffectProto`).
pub const EFFECT_PROTO: &str = "FultonEffect";

fn three() -> f64 {
    3.0
}
fn forty_five() -> f64 {
    45.0
}
fn yes() -> bool {
    true
}
fn whitelist() -> Option<EntityWhitelist> {
    Some(EntityWhitelist {
        components: Some(vec!["Item".into(), "Anchorable".into()]),
        ..EntityWhitelist::default()
    })
}
fn deploy() -> Option<SoundSpecifier> {
    Some(SoundSpecifier::path(
        "/Audio/Items/Mining/fultext_deploy.ogg",
    ))
}
fn launch() -> Option<SoundSpecifier> {
    Some(SoundSpecifier::path(
        "/Audio/Items/Mining/fultext_launch.ogg",
    ))
}
fn beep() -> Option<SoundSpecifier> {
    Some(SoundSpecifier::path("/Audio/Items/beep.ogg"))
}

/// Пачка фултонов (`FultonComponent`). Времена — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fulton {
    #[serde(
        default = "three",
        rename = "applyDuration",
        deserialize_with = "crate::signal_timer::seconds"
    )]
    pub apply_fulton_duration: f64,
    #[serde(skip)]
    pub beacon: Option<Entity>,
    #[serde(default = "yes")]
    pub removeable: bool,
    #[serde(
        default = "forty_five",
        rename = "duration",
        deserialize_with = "crate::signal_timer::seconds"
    )]
    pub fulton_duration: f64,
    #[serde(default = "whitelist")]
    pub whitelist: Option<EntityWhitelist>,
    #[serde(default = "deploy", rename = "soundFulton")]
    pub fulton_sound: Option<SoundSpecifier>,
}

/// Маяк (`FultonBeaconComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FultonBeacon {
    #[serde(default = "beep", rename = "soundLink")]
    pub link_sound: Option<SoundSpecifier>,
}

/// Цель на шаре (`FultonedComponent`). Времена — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fultoned {
    #[serde(skip)]
    pub effect: Option<Entity>,
    #[serde(skip)]
    pub beacon: Option<Entity>,
    #[serde(default = "forty_five")]
    pub fulton_duration: f64,
    #[serde(default)]
    pub next_fulton: f64,
    #[serde(default = "launch")]
    pub sound: Option<SoundSpecifier>,
    #[serde(default = "yes")]
    pub removeable: bool,
}

/// Действие «привязать шар» (`FultonedDoAfterEvent`).
#[derive(Debug, Clone, Copy)]
pub struct FultonedDoAfter;

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

fn popup(world: &mut World, key: &str, source: Entity, recipient: Entity) {
    let text = loc(world, key, &[]);
    world.popup_entity_for(&text, source, recipient, PopupType::Small);
}

/// Можно ли поднять (`CanFulton`): не закреплено и не в контейнере.
pub fn can_fulton(world: &World, entity: Entity) -> bool {
    !world
        .get::<Transform>(entity)
        .is_some_and(Transform::anchored)
        && world.containing_container(entity).is_none()
}

/// Можно ли привязать этой пачкой (`CanApplyFulton`).
fn can_apply_fulton(world: &World, target: Entity, fulton: &Fulton) -> bool {
    can_fulton(world, target)
        && fulton
            .whitelist
            .as_ref()
            .is_some_and(|w| w.is_valid(world, target))
}

fn on_interact(world: &mut World, fulton: Entity, event: &mut AfterInteract) {
    let Some(target) = event.target else {
        return;
    };
    if event.handled || !event.can_reach {
        return;
    }
    let user = event.user;
    let Some(component) = world.get::<Fulton>(fulton).cloned() else {
        return;
    };
    if let Some(beacon) = world.get::<FultonBeacon>(target).cloned() {
        if !crate::foldable::is_folded(world, target) {
            if let Some(mut stored) = world.get_mut::<Fulton>(fulton) {
                stored.beacon = Some(target);
            }
            if let Some(sound) = &beacon.link_sound {
                world.play_entity(sound, fulton, None);
            }
            popup(world, "fulton-linked", fulton, user);
        } else {
            if let Some(mut stored) = world.get_mut::<Fulton>(fulton) {
                stored.beacon = None;
            }
            popup(world, "fulton-folded", fulton, user);
        }
        return;
    }
    if component.beacon.is_none_or(|b| !world.is_alive(b)) {
        popup(world, "fulton-not-found", fulton, user);
        return;
    }
    if !can_apply_fulton(world, target, &component) {
        popup(world, "fulton-invalid", fulton, fulton);
        return;
    }
    if world.get::<Fultoned>(target).is_some() {
        popup(world, "fulton-fultoned", fulton, fulton);
        return;
    }
    event.handled = true;
    let mut args = DoAfterArgs::new(
        user,
        component.apply_fulton_duration,
        Some(target),
        Some(fulton),
        Some(fulton),
    );
    args.movement_threshold = 0.5;
    args.break_on_move = true;
    args.broadcast = true;
    args.need_hand = true;
    world.try_start_do_after(args, FultonedDoAfter);
}

fn on_do_after(world: &mut World, fulton: Entity, event: &mut DoAfterDone<FultonedDoAfter>) {
    if event.cancelled {
        return;
    }
    let Some(target) = event.target else {
        return;
    };
    let Some(component) = world.get::<Fulton>(fulton).cloned() else {
        return;
    };
    if !world.try_use_stack(fulton, 1) {
        return;
    }
    let time = now(world);
    world.add_comp(
        target,
        Fultoned {
            effect: None,
            beacon: component.beacon,
            fulton_duration: component.fulton_duration,
            next_fulton: time + component.fulton_duration,
            sound: launch(),
            removeable: component.removeable,
        },
    );
    if let Some(sound) = &component.fulton_sound {
        world.play_entity(sound, target, None);
    }
}

/// Снять шар (`Unfulton`).
fn unfulton(world: &mut World, entity: Entity) {
    if world.get::<Fultoned>(entity).is_some_and(|f| f.removeable) {
        world.remove_comp::<Fultoned>(entity);
    }
}

/// Перенести к маяку (`Fulton`).
fn fulton_now(world: &mut World, entity: Entity) {
    let Some(component) = world.get::<Fultoned>(entity).cloned() else {
        return;
    };
    if let Some(beacon) = component.beacon.filter(|b| world.is_alive(*b))
        && !world.is_in_container_or_nested(beacon)
        && can_fulton(world, entity)
        && let Some(beacon_parent) = world.parent(beacon)
        && let (Some(beacon_world), Some(parent_world)) = (
            world.world_transform(beacon),
            world.world_transform(beacon_parent),
        )
    {
        let (dx, dy) = crate::random::random(world).next_vector2(0.0, 1.5);
        let local = parent_world.to_local(beacon_world.position) + Vec2::new(dx, dy);
        let _ = world.set_coordinates(entity, EntityCoordinates::new(beacon_parent, local), None);
    }
    if let Some(sound) = &component.sound {
        world.play_entity(sound, entity, None);
    }
    world.remove_comp::<Fultoned>(entity);
}

fn update(world: &mut World) {
    let time = now(world);
    let due: Vec<Entity> = world
        .query::<(Entity, &Fultoned)>()
        .iter(world)
        .filter(|(_, f)| f.next_fulton <= time)
        .map(|(e, _)| e)
        .collect();
    for entity in due {
        fulton_now(world, entity);
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Fulton>();
    world.register_data_component::<FultonBeacon>();
    world.register_data_component::<Fultoned>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<Fulton, AfterInteract>(on_interact);
    world.subscribe::<Fulton, DoAfterDone<FultonedDoAfter>>(on_do_after);
    world.subscribe::<Fulton, StackSplit>(|world, fulton, event| {
        let beacon = world.get::<Fulton>(fulton).and_then(|f| f.beacon);
        if let Some(mut copy) = world.get_mut::<Fulton>(event.new_stack) {
            copy.beacon = beacon;
        }
    });
    world.subscribe::<Fultoned, EntGotInsertedIntoContainer>(|world, entity, _| {
        world.remove_comp::<Fultoned>(entity);
    });
    world.subscribe::<Fultoned, Examined>(|world, entity, event| {
        let Some(next) = world.get::<Fultoned>(entity).map(|f| f.next_fulton) else {
            return;
        };
        let remaining = next - now(world);
        let text = loc(
            world,
            "fulton-examine",
            &[("time", LocArg::from(format!("{remaining:.2}")))],
        );
        event.push_markup(text, 0);
    });
    world.subscribe::<Fultoned, GetVerbs>(|world, entity, event| {
        if event.kind != VerbKind::Interaction || !event.can_access || !event.can_interact {
            return;
        }
        let text = loc(world, "fulton-remove", &[]);
        event
            .verbs
            .push(Verb::new(VerbKind::Interaction, text, move |world| {
                unfulton(world, entity);
            }));
    });
    // Шар над целью, пока она на нём.
    world.subscribe::<Fultoned, ComponentStartup>(|world, entity, _| {
        if world
            .get::<Fultoned>(entity)
            .and_then(|f| f.effect)
            .is_some_and(|e| world.is_alive(e))
        {
            return;
        }
        let Ok(effect) =
            world.spawn_attached(EFFECT_PROTO, EntityCoordinates::new(entity, Vec2::ZERO))
        else {
            return;
        };
        if let Some(mut fultoned) = world.get_mut::<Fultoned>(entity) {
            fultoned.effect = Some(effect);
        }
    });
    world.subscribe::<Fultoned, ComponentShutdown>(|world, entity, _| {
        if let Some(effect) = world.get::<Fultoned>(entity).and_then(|f| f.effect) {
            world.delete_entity(effect);
        }
    });
    world.add_game_systems(Update, update);
}

#[cfg(test)]
mod tests;
