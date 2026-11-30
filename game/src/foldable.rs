//! Складывание: глагол «сложить» / «разложить» (у разложенного — приоритетнее, чтобы щелчок
//! складывал), нельзя в контейнере (если не разрешено) и на занятой клетке; сложенное не
//! открывается как хранилище и не принимает в себя; разложенное нельзя положить в контейнер
//! (если не разрешено); вид — `enum.FoldedVisuals.State`. Образец — `FoldableSystem`,
//! `FoldableComponent`, `FoldAttemptEvent`, `FoldedEvent` SS14 @ 2f4a2aad.
//!
//! Нет пока: отключения ремней у сложенного (`StrapSetEnabled`, `StrapAttemptEvent`) — вместе
//! с пристёгиванием; раскладывания на месте (`DeployFoldable`), складной одежды
//! (`FoldableClothing`).

use astrocore_ecs::{ComponentInit, EventWorldExt, RegistryWorldExt};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::{ContainerGettingInsertedAttempt, ContainerWorldExt, TileCoord, Transform};
use astrocore_net::AppearanceWorldExt;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::entity_storage::{EntityStorageInsertedIntoAttempt, StorageOpenAttempt};
use crate::examine::loc;
use crate::popups::{PopupType, PopupWorldExt};
use crate::verbs::{GetVerbs, Verb, VerbKind};

/// Вид сложенного (`FoldedVisuals.State`).
pub const FOLDED_VISUALS: &str = "enum.FoldedVisuals.State";

fn unfold_text() -> String {
    "unfold-verb".into()
}
fn fold_text() -> String {
    "fold-verb".into()
}

/// Складное (`FoldableComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Foldable {
    #[serde(default, rename = "folded")]
    pub is_folded: bool,
    #[serde(default)]
    pub can_fold_inside_container: bool,
    #[serde(default = "unfold_text")]
    pub unfold_verb_text: String,
    #[serde(default = "fold_text")]
    pub fold_verb_text: String,
}

/// Можно ли сложить (`FoldAttemptEvent`). На сущности.
#[derive(Debug, Clone, Copy, Default)]
pub struct FoldAttempt {
    pub cancelled: bool,
}

/// Сложено или разложено (`FoldedEvent`). На сущности.
#[derive(Debug, Clone, Copy)]
pub struct Folded {
    pub is_folded: bool,
    pub user: Option<Entity>,
}

/// Сложено ли (`IsFolded`): не складное — нет.
pub fn is_folded(world: &World, entity: Entity) -> bool {
    world.get::<Foldable>(entity).is_some_and(|f| f.is_folded)
}

/// Задать состояние (`SetFolded`).
pub fn set_folded(world: &mut World, entity: Entity, folded: bool, user: Option<Entity>) {
    if let Some(mut foldable) = world.get_mut::<Foldable>(entity) {
        foldable.is_folded = folded;
    }
    world.set_appearance(entity, FOLDED_VISUALS, folded);
    world.raise(
        entity,
        &mut Folded {
            is_folded: folded,
            user,
        },
    );
}

/// Можно ли переключить (`CanToggleFold`).
pub fn can_toggle_fold(world: &mut World, entity: Entity) -> bool {
    let Some(foldable) = world.get::<Foldable>(entity).cloned() else {
        return false;
    };
    // Ни в каком контейнере, если не разрешено.
    if world.containing_container(entity).is_some() && !foldable.can_fold_inside_container {
        return false;
    }
    if world.get::<astrocore_physics::Physics>(entity).is_none() {
        return false;
    }
    if let Some(transform) = world.get::<Transform>(entity)
        && let Some(grid) = transform.grid()
    {
        let cell = TileCoord::containing(transform.local_position(), transform.level());
        if !crate::anchorable::tile_free(world, entity, grid, cell) {
            return false;
        }
    }
    let mut attempt = FoldAttempt::default();
    world.raise(entity, &mut attempt);
    !attempt.cancelled
}

/// Сложить или разложить (`TrySetFolded`).
pub fn try_set_folded(
    world: &mut World,
    entity: Entity,
    state: bool,
    user: Option<Entity>,
) -> bool {
    if world
        .get::<Foldable>(entity)
        .is_none_or(|f| f.is_folded == state)
    {
        return false;
    }
    if !can_toggle_fold(world, entity) {
        return false;
    }
    set_folded(world, entity, state, user);
    true
}

/// Переключить (`TryToggleFold`): не вышло — сообщение.
pub fn try_toggle_fold(world: &mut World, entity: Entity, folder: Option<Entity>) -> bool {
    let folded = is_folded(world, entity);
    let result = try_set_folded(world, entity, !folded, folder);
    if !result && let Some(folder) = folder {
        let key = if folded {
            "foldable-unfold-fail"
        } else {
            "foldable-fold-fail"
        };
        let object = LocArg::from(world.entity_arg(entity));
        let text = loc(world, key, &[("object", object)]);
        world.popup_entity_for(&text, entity, folder, PopupType::Small);
    }
    result
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Foldable>();
    world.subscribe::<Foldable, StorageOpenAttempt>(|world, entity, event| {
        if is_folded(world, entity) {
            event.cancelled = true;
        }
    });
    world.subscribe::<Foldable, EntityStorageInsertedIntoAttempt>(|world, entity, event| {
        if is_folded(world, entity) {
            event.cancelled = true;
        }
    });
    world.subscribe::<Foldable, ContainerGettingInsertedAttempt>(|world, entity, event| {
        if world
            .get::<Foldable>(entity)
            .is_some_and(|f| !f.is_folded && !f.can_fold_inside_container)
        {
            event.cancelled = true;
        }
    });
    if !side.is_server() {
        return;
    }
    // Вид задаёт сервер.
    world.subscribe::<Foldable, ComponentInit>(|world, entity, _| {
        let folded = is_folded(world, entity);
        set_folded(world, entity, folded, None);
    });
    world.subscribe::<Foldable, GetVerbs>(|world, entity, event| {
        if event.kind != VerbKind::Alternative
            || !event.can_access
            || !event.can_interact
            || world.get::<crate::hands::Hands>(event.user).is_none()
        {
            return;
        }
        let Some(foldable) = world.get::<Foldable>(entity).cloned() else {
            return;
        };
        let user = event.user;
        let key = if foldable.is_folded {
            &foldable.unfold_verb_text
        } else {
            &foldable.fold_verb_text
        };
        let text = loc(world, key, &[]);
        let mut verb = Verb::new(VerbKind::Alternative, text, move |world| {
            try_toggle_fold(world, entity, Some(user));
        });
        verb.icon = Some("/Textures/Interface/VerbIcons/fold.svg.192dpi.png".into());
        // Разложенное по щелчку складывают, сложенное — берут.
        verb.priority = if foldable.is_folded { 0 } else { 2 };
        event.verbs.push(verb);
    });
}

#[cfg(test)]
mod tests;
