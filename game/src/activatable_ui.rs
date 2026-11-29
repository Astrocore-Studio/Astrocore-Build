//! Интерфейс устройства открывается взаимодействием: «использовать» рядом (E, клик рукой)
//! или использование в руке. Образец — `Content.Shared/UserInterface/ActivatableUISystem.cs`
//! SS14 @ 2f4a2aad.

use astrocore_ecs::{EventWorldExt, GameWorldExt, RegistryWorldExt};
use astrocore_net::{Actor, NetRegistryWorldExt};
use astrocore_ui::{UiWorldExt, UserInterface};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::action_blocker::ActionBlockerWorldExt;
use crate::interaction::{ActivateInWorld, UseInHand};

fn yes() -> bool {
    true
}

/// Интерфейс сущности открывается взаимодействием. В данных — компонент `ActivatableUI`.
#[derive(Component, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivatableUi {
    /// Ключ интерфейса в компоненте `UserInterface`.
    pub key: String,
    /// Открывается только из рук.
    #[serde(default)]
    pub in_hands_only: bool,
    /// Интерфейс открыт только у одного игрока.
    #[serde(default)]
    pub single_user: bool,
    /// Только через глагол, не взаимодействием.
    #[serde(default)]
    pub verb_only: bool,
    /// Нужны сложные действия (руки): животные и призраки не открывают.
    #[serde(default = "yes")]
    pub requires_complex: bool,
    /// Только у админов.
    #[serde(default)]
    pub admin_only: bool,
    /// Подпись глагола: ключ сообщения.
    #[serde(default = "verb_text")]
    pub verb_text: String,
}

fn verb_text() -> String {
    "ui-verb-toggle-open".to_owned()
}

/// Окно открывается только при питании, без питания закрывается
/// (`ActivatableUIRequiresPowerComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivatableUiRequiresPower {}

/// Можно ли открыть окно (`ActivatableUIOpenAttemptEvent`). Поднимается на сущности окна.
#[derive(Debug, Clone, Copy)]
pub struct ActivatableUiOpenAttempt {
    pub user: Entity,
    pub cancelled: bool,
}

/// Окно открылось (`AfterActivatableUIOpenEvent`). На сущности окна.
#[derive(Debug, Clone, Copy)]
pub struct AfterActivatableUiOpen {
    pub user: Entity,
}

/// Окно сейчас откроется (`BeforeActivatableUIOpenEvent`): системы обновляют его состояние.
/// На сущности окна.
#[derive(Debug, Clone, Copy)]
pub struct BeforeActivatableUiOpen {
    pub user: Entity,
}

/// Закрыть окно у всех (`ActivatableUISystem.CloseAll`).
pub fn close_all(world: &mut World, target: Entity) {
    if let Some(key) = world.get::<ActivatableUi>(target).map(|a| a.key.clone()) {
        world.close_ui_for_all(target, &key);
    }
}

pub fn toggle_ui(world: &mut World, user: Entity, target: Entity) -> bool {
    let Some(activatable) = world.get::<ActivatableUi>(target).cloned() else {
        return false;
    };
    // Интерфейс открывается только игроку: у сущности должна быть сессия.
    if world.get::<Actor>(user).is_none() || activatable.admin_only {
        return false;
    }
    if !world.can_interact(user, Some(target)) {
        return false;
    }
    if world.ui_open_for(target, &activatable.key, user) {
        return world.close_ui(target, &activatable.key, user);
    }
    // `ActivatableUIOpenAttemptEvent`: другие системы могут запретить (панель закрыта).
    let mut attempt = ActivatableUiOpenAttempt {
        user,
        cancelled: false,
    };
    world.raise(target, &mut attempt);
    if attempt.cancelled {
        return false;
    }
    let busy = activatable.single_user
        && world
            .get::<UserInterface>(target)
            .is_some_and(|ui| !ui.actors(&activatable.key).is_empty());
    if busy {
        return false;
    }
    world.raise(target, &mut BeforeActivatableUiOpen { user });
    let opened = world.open_ui(target, &activatable.key, user);
    if opened {
        world.raise(target, &mut AfterActivatableUiOpen { user });
    }
    opened
}

pub(crate) fn install(world: &mut World, side: crate::Side) {
    world.add_plugin(astrocore_ui::UiPlugin);
    world.register_data_component_as::<ActivatableUi>("ActivatableUI");
    world.register_net_serde::<ActivatableUi>();
    world.register_data_component_as::<ActivatableUiRequiresPower>("ActivatableUIRequiresPower");
    if !side.is_server() {
        return;
    }
    // Без питания окно не открыть и открытое закрывается (`ActivatableUIRequiresPowerSystem`).
    world.subscribe::<ActivatableUiRequiresPower, ActivatableUiOpenAttempt>(
        |world, entity, event| {
            if event.cancelled || crate::power::is_powered(world, entity) {
                return;
            }
            let name = astrocore_loc::EntityNameWorldExt::entity_name(world, entity);
            let text = crate::examine::loc(
                world,
                "base-computer-ui-component-not-powered",
                &[("machine", name.into())],
            );
            crate::popups::PopupWorldExt::popup_entity_for(
                world,
                &text,
                event.user,
                event.user,
                crate::popups::PopupType::Small,
            );
            event.cancelled = true;
        },
    );
    world.subscribe::<ActivatableUiRequiresPower, crate::power::PowerChanged>(
        |world, entity, event| {
            if !event.powered {
                close_all(world, entity);
            }
        },
    );
    world.subscribe::<ActivatableUi, ActivateInWorld>(|world, entity, event| {
        let Some(activatable) = world.get::<ActivatableUi>(entity).cloned() else {
            return;
        };
        if event.handled
            || activatable.verb_only
            || activatable.in_hands_only
            || (activatable.requires_complex && !event.complex)
        {
            return;
        }
        event.handled = toggle_ui(world, event.user, entity);
    });
    // Глагол «Открыть» (`ActivatableUISystem.AddVerb`).
    world.subscribe::<ActivatableUi, crate::verbs::GetVerbs>(|world, entity, event| {
        let Some(activatable) = world.get::<ActivatableUi>(entity).cloned() else {
            return;
        };
        if event.kind != crate::verbs::VerbKind::Activation
            || !event.can_access
            || !event.can_interact
            || activatable.in_hands_only
            || (activatable.requires_complex && !event.can_complex_interact)
        {
            return;
        }
        let user = event.user;
        let text = crate::examine::loc(world, &activatable.verb_text, &[]);
        event.verbs.push(crate::verbs::Verb::new(
            crate::verbs::VerbKind::Activation,
            text,
            move |world| {
                toggle_ui(world, user, entity);
            },
        ));
    });
    world.subscribe::<ActivatableUi, UseInHand>(|world, entity, event| {
        let Some(activatable) = world.get::<ActivatableUi>(entity).cloned() else {
            return;
        };
        if event.handled || activatable.verb_only {
            return;
        }
        if activatable.requires_complex && !world.can_complex_interact(event.user) {
            return;
        }
        event.handled = toggle_ui(world, event.user, entity);
    });
}
