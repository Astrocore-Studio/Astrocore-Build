//! Подтверждаемые действия: первое нажатие только взводит действие и предупреждает, второе
//! — не раньше чем через `confirmDelay` и не позже `primeTime` после — выполняет его.
//! Для опасных необратимых действий (стазис и последний шанс генокрада). Образец —
//! `ConfirmableActionSystem`, `ConfirmableActionComponent` SS14 @ 2f4a2aad.
//!
//! Как в SS14: нажатие во время задержки отменяется без сообщения; включённое действие
//! можно не подтверждать (`confirmWhenToggled: false`); по истечении `primeTime` действие
//! снова не взведено. Время — секунды.

use astrocore_ecs::{EventWorldExt, GameTime, GameWorldExt, RegistryWorldExt, Update};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::actions::{Action, ActionAttempt};
use crate::examine::loc;
use crate::popups::{PopupType, PopupWorldExt};

/// Действие с подтверждением (`ConfirmableActionComponent`). Время — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfirmableAction {
    /// Предупреждение при взводе.
    #[serde(default)]
    pub popup: String,
    /// Когда можно подтвердить; `None` — не взведено.
    #[serde(default)]
    pub next_confirm: Option<f64>,
    /// Когда взвод сбросится.
    #[serde(default)]
    pub next_unprime: Option<f64>,
    #[serde(default = "one")]
    pub confirm_delay: f64,
    #[serde(default = "five")]
    pub prime_time: f64,
    #[serde(default = "yes")]
    pub confirm_when_untoggled: bool,
    #[serde(default = "yes")]
    pub confirm_when_toggled: bool,
}

fn one() -> f64 {
    1.0
}
fn five() -> f64 {
    5.0
}
fn yes() -> bool {
    true
}

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

/// Попытка выполнить (`OnAttempt`).
fn on_attempt(world: &mut World, action: Entity, event: &mut ActionAttempt) {
    if event.cancelled {
        return;
    }
    let Some(comp) = world.get::<ConfirmableAction>(action).cloned() else {
        return;
    };
    if let Some(a) = world.get::<Action>(action) {
        if a.toggled && !comp.confirm_when_toggled {
            return;
        }
        if !a.toggled && !comp.confirm_when_untoggled {
            return;
        }
    }
    let time = now(world);
    let Some(confirm) = comp.next_confirm else {
        // Взвести и отменить.
        if let Some(mut c) = world.get_mut::<ConfirmableAction>(action) {
            c.next_confirm = Some(time + c.confirm_delay);
            c.next_unprime = Some(time + c.confirm_delay + c.prime_time);
        }
        let text = loc(world, &comp.popup, &[]);
        world.popup_entity_for(&text, event.user, event.user, PopupType::LargeCaution);
        event.cancelled = true;
        return;
    };
    if time < confirm {
        event.cancelled = true;
        return;
    }
    unprime(world, action);
}

fn unprime(world: &mut World, action: Entity) {
    if let Some(mut c) = world.get_mut::<ConfirmableAction>(action) {
        c.next_confirm = None;
        c.next_unprime = None;
    }
}

/// Сброс взвода по времени (`Update`).
pub fn update(world: &mut World) {
    let time = now(world);
    let expired: Vec<Entity> = world
        .query::<(Entity, &ConfirmableAction)>()
        .iter(world)
        .filter(|(_, c)| c.next_unprime.is_some_and(|t| time >= t))
        .map(|(e, _)| e)
        .collect();
    for action in expired {
        unprime(world, action);
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<ConfirmableAction>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<ConfirmableAction, ActionAttempt>(on_attempt);
    world.add_game_systems(Update, update);
}

#[cfg(test)]
mod tests;
