//! Пересылка событий носителя его действиям: смена состояния тела, попытка стать
//! призраком (и захват тела слизнем генокрада — `crate::changeling`). Образец —
//! `SharedActionsSystem.Relay`, `ActionRelayedEvent<T>` SS14 @ 2f4a2aad.
//!
//! Как в SS14: пересылка идёт по действиям по порядку, изменённое событие возвращается
//! носителю.

use astrocore_ecs::EventWorldExt;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use crate::Side;
use crate::actions::{Actions, ActionsWorldExt};
use crate::ghost::GhostAttempt;
use crate::mobs::MobStateChanged;

/// Событие носителя, пересланное действию (`ActionRelayedEvent<T>`). На действии.
#[derive(Debug, Clone)]
pub struct ActionRelayed<T> {
    pub args: T,
}

/// Переслать действиям носителя и вернуть изменённое событие (`RelayEvent`).
pub fn relay_to_actions<T: Clone + Send + Sync + 'static>(
    world: &mut World,
    performer: Entity,
    args: &mut T,
) {
    let mut relay = ActionRelayed { args: args.clone() };
    for action in world.actions_of(performer) {
        world.raise(action, &mut relay);
    }
    *args = relay.args;
}

pub fn install(world: &mut World, side: Side) {
    if !side.is_server() {
        return;
    }
    world.subscribe::<Actions, MobStateChanged>(|world, uid, event| {
        relay_to_actions(world, uid, event);
    });
    world.subscribe::<Actions, GhostAttempt>(|world, uid, event| {
        relay_to_actions(world, uid, event);
    });
}
