//! Телепорт действием: в выбранную точку, если там не мешает твёрдое; можно отцепиться от
//! тащащего и бросить тащимое. Образец — `TeleportActionSystem`, `TeleportActionEvent`
//! SS14 @ 2f4a2aad.
//!
//! Отличие: занятость точки проверяется по рамкам твёрдых фикстур (широкая фаза), а не по
//! точной форме.

use astrocore_ecs::EventWorldExt;
use astrocore_map::{MapCoordinates, MapWorldExt, TransformWorldExt};
use astrocore_math::Box2;
use astrocore_physics::{Fixtures, Physics, PhysicsWorldExt};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use crate::Side;
use crate::actions::ActionEvent;
use crate::examine::loc;
use crate::popups::{PopupType, PopupWorldExt};
use crate::pulling::PullingWorldExt;

/// Действие телепорта (`TeleportActionEvent`).
pub const TELEPORT_ACTION_EVENT: &str = "TeleportActionEvent";

/// Мешает ли твёрдое в точке (`IsDestinationBlocked`).
pub fn is_destination_blocked(world: &World, user: Entity, target: MapCoordinates) -> bool {
    let (Some(physics), Some(fixtures)) = (world.get::<Physics>(user), world.get::<Fixtures>(user))
    else {
        return false;
    };
    // Robust: тело твёрдое, если твёрдая хоть одна фикстура (`Hard`).
    if !physics.can_collide || !fixtures.fixtures.values().any(|f| f.hard) {
        return false;
    }
    let Some(map) = world.map_entity(target.map) else {
        return false;
    };
    let root = world.find_grid_at(target).unwrap_or(map);
    let Some(root_transform) = world.world_transform(root) else {
        return false;
    };
    let local = root_transform.to_local(target.position);
    for fixture in fixtures.fixtures.values().filter(|f| f.hard) {
        let pose = astrocore_physics::Pose {
            position: local,
            rotation: astrocore_math::Angle::ZERO,
        };
        let bounds: Box2 = fixture.shape.at(&pose).aabb();
        for other in world.entities_intersecting(root, target.z, bounds) {
            if other == user {
                continue;
            }
            let hard = world.get::<Physics>(other).is_some_and(|p| p.can_collide);
            let collides = world.get::<Fixtures>(other).is_some_and(|f| {
                f.fixtures
                    .values()
                    .any(|o| o.hard && o.should_collide(fixture))
            });
            if hard && collides {
                return true;
            }
        }
    }
    false
}

/// Телепортироваться (`TryTeleport`).
pub fn try_teleport(
    world: &mut World,
    user: Entity,
    target: MapCoordinates,
    stop_being_pulled: bool,
    stop_pulling: bool,
) -> bool {
    if world.map_entity(target.map).is_none() {
        return false;
    }
    if is_destination_blocked(world, user, target) {
        let text = loc(world, "teleport-action-popup-blocked", &[]);
        world.popup_entity_for(&text, user, user, PopupType::Small);
        return false;
    }
    if stop_being_pulled && world.is_pulled(user) {
        world.try_stop_pull(user, None);
    }
    if stop_pulling && let Some(pulled) = world.pulling_of(user) {
        world.try_stop_pull(pulled, None);
    }
    let Some(destination) = world.snap_to_grid_or_map(target) else {
        return false;
    };
    world.set_coordinates(user, destination, None).is_ok()
}

pub fn install(world: &mut World, side: Side) {
    if !side.is_server() {
        return;
    }
    world.subscribe_broadcast::<ActionEvent>(|world, event| {
        if event.handled || event.kind != TELEPORT_ACTION_EVENT {
            return;
        }
        let Some(target) = event.coordinates else {
            return;
        };
        let flag = |key: &str| crate::entity_effects::flag(&event.data, key).unwrap_or(false);
        let (stop_pulled, stop_pulling) = (flag("stopBeingPulled"), flag("stopPulling"));
        event.handled = try_teleport(world, event.performer, target, stop_pulled, stop_pulling);
    });
}
