//! Превращение генокрада: действие открывает окно выбора облика; выбранная личность
//! после задержки переносит на генокрада внешность, компоненты (по настройкам
//! клонирования), имя и описание; лишнюю личность можно выбросить из окна. Образец —
//! `ChangelingTransformSystem` (с `.UI`) SS14 @ 2f4a2aad.
//!
//! Как в SS14: в форму ужаса — сразу, без задержки; без ручного выброса прежняя личность
//! выбрасывается сама; хранилище пустеет, если у новой личности его нет.
//! Отличие: окно — список кнопок, а не круговое меню; личности в сообщениях окна — номер
//! сущности копии.

use astrocore_audio::AudioWorldExt;
use astrocore_ecs::{ComponentRemove, EventWorldExt, LifecycleWorldExt, MapInit, MetaData};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::ContainerWorldExt;
use astrocore_ui::{BoundUiMessage, InterfaceData, UiWorldExt, UserInterface};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{
    AfterChangelingTransform, BeforeChangelingTransform, ChangelingAttemptTransform,
    ChangelingAttemptTransformInto, ChangelingGainedOrUpdatedIdentity, ChangelingIdentity,
    ChangelingStoredIdentity, ChangelingTransform, ChangelingTransformIdentityDrop,
    ChangelingTransformIdentitySelect, ChangelingTransformUiState, ChangelingUnremovableIdentity,
    TRANSFORM_EVENT, TRANSFORM_UI_KEY, TRANSFORM_UI_KIND, TransformDoAfter, TransformIdentityEntry,
};
use super::identity::{data_from_identity, drop_stored_identity, safe_identity_count};
use crate::actions::{ActionEvent, ActionsWorldExt};
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::do_after::{DoAfterArgs, DoAfterDone, DoAfterWorldExt};
use crate::examine::loc;
use crate::popups::{PopupType, PopupWorldExt};

/// Состояние окна выбора облика (`ChangelingTransformBoundUserInterface.Update`).
pub fn ui_state(world: &mut World, ling: Entity) -> ChangelingTransformUiState {
    let Some(comp) = world.get::<ChangelingIdentity>(ling).cloned() else {
        return ChangelingTransformUiState::default();
    };
    let can_drop = safe_identity_count(world, ling) > 1;
    let identities = comp
        .consumed_identities
        .iter()
        .filter_map(|data| {
            let identity = data.identity?;
            let current = comp.current_identity == Some(identity);
            Some(TransformIdentityEntry {
                identity: identity.to_bits(),
                name: world.entity_name(identity),
                job: data.original_job.clone(),
                current,
                droppable: !current
                    && world
                        .get::<ChangelingUnremovableIdentity>(identity)
                        .is_none(),
            })
        })
        .collect();
    ChangelingTransformUiState {
        identities,
        can_drop,
    }
}

/// Обновить окно.
pub fn update_ui(world: &mut World, ling: Entity) {
    if world.get::<ChangelingTransform>(ling).is_none() {
        return;
    }
    let state = ui_state(world, ling);
    world.set_ui_state(ling, TRANSFORM_UI_KEY, &state);
}

/// Копия генокрада по номеру из окна.
fn own_identity(world: &World, ling: Entity, bits: u64) -> Option<Entity> {
    let identity = Entity::try_from_bits(bits)?;
    data_from_identity(world, ling, identity).map(|_| identity)
}

fn log(world: &mut World, ling: Entity, target: Entity, verb: &str, impact: LogImpact) {
    let session = world
        .get::<ChangelingStoredIdentity>(target)
        .and_then(|s| s.original_session)
        .map(|s| format!(" ({})", world.entity_name(s)))
        .unwrap_or_default();
    let text = format!(
        "{} {verb} \"{}\"{session}",
        world.entity_name(ling),
        world.entity_name(target)
    );
    add_admin_log(world, LogType::Action, impact, &text, &[], &[]);
}

/// Выбран облик (`OnTransformSelected`).
fn on_select(world: &mut World, ling: Entity, bits: u64) {
    let Some(target) = own_identity(world, ling, bits) else {
        return;
    };
    if world
        .get::<ChangelingIdentity>(ling)
        .is_some_and(|c| c.current_identity == Some(target))
    {
        return;
    }
    let mut attempt = ChangelingAttemptTransform {
        cancelled: false,
        reason: None,
        identity: target,
    };
    world.raise(ling, &mut attempt);
    if attempt.cancelled {
        if let Some(reason) = attempt.reason {
            world.popup_entity_for(&reason, ling, ling, PopupType::Large);
        }
        return;
    }
    let mut into = ChangelingAttemptTransformInto {
        cancelled: false,
        reason: None,
        changeling: ling,
    };
    world.raise(target, &mut into);
    if into.cancelled {
        if let Some(reason) = into.reason {
            world.popup_entity_for(&reason, ling, ling, PopupType::Large);
        }
        return;
    }
    transform_into(world, ling, target);
}

/// Выброшен облик (`OnTransformDrop`).
fn on_drop(world: &mut World, ling: Entity, bits: u64) {
    let Some(target) = own_identity(world, ling, bits) else {
        return;
    };
    if !world
        .get::<ChangelingTransform>(ling)
        .is_some_and(|c| c.manual_drop)
    {
        return;
    }
    if world
        .get::<ChangelingIdentity>(ling)
        .is_some_and(|c| c.current_identity == Some(target))
        || world.get::<ChangelingUnremovableIdentity>(target).is_some()
    {
        return;
    }
    let text = loc(
        world,
        "changeling-transform-bui-drop-identity-entity-popup",
        &[("entity", LocArg::from(world.entity_name(target)))],
    );
    world.popup_entity_for(&text, ling, ling, PopupType::Large);
    drop_stored_identity(world, ling, target);
    update_ui(world, ling);
}

/// Начать превращение (`TransformInto`).
pub fn transform_into(world: &mut World, ling: Entity, target: Entity) {
    let Some(comp) = world.get::<ChangelingTransform>(ling).cloned() else {
        return;
    };
    if world
        .get::<super::components::ChangelingHorror>(target)
        .is_some()
    {
        transform_into_now(world, ling, target);
        return;
    }
    let user = [("user", LocArg::from(world.entity_name(ling)))];
    let own = loc(world, "changeling-transform-attempt-self", &user);
    let others = loc(world, "changeling-transform-attempt-others", &user);
    world.popup_entity_split(&own, &others, ling, ling, PopupType::MediumCaution);
    if let Some(sound) = &comp.transform_attempt_noise {
        world.play_entity(sound, ling, None);
    }
    log(
        world,
        ling,
        target,
        "begun an attempt to transform into",
        LogImpact::Medium,
    );
    let mut args = DoAfterArgs::new(ling, comp.transform_windup, Some(target), None, Some(ling));
    args.require_can_interact = false;
    args.distance_threshold = None;
    world.try_start_do_after(args, TransformDoAfter);
}

/// Превратиться сейчас (`TransformIntoNow`).
pub fn transform_into_now(world: &mut World, ling: Entity, target: Entity) {
    let Some(comp) = world.get::<ChangelingTransform>(ling).cloned() else {
        return;
    };
    let Some(settings) = crate::cloning_settings::settings(world, &comp.transform_cloning_settings)
    else {
        return;
    };
    world.raise(
        ling,
        &mut BeforeChangelingTransform {
            stored_identity: target,
        },
    );
    crate::cloning::copy_appearance_from(world, target, ling);
    crate::cloning_settings::clone_components(world, target, ling, &settings);
    log(
        world,
        ling,
        target,
        "successfully transformed into",
        LogImpact::High,
    );
    // Как в SS14: без событий переименования — карта документа не меняется.
    let name = world.entity_name(target);
    let description = world
        .get::<MetaData>(target)
        .and_then(|m| m.description.clone());
    if let Some(mut meta) = world.get_mut::<MetaData>(ling) {
        meta.name = Some(name);
        meta.description = description;
    }
    let old = world.get_mut::<ChangelingIdentity>(ling).and_then(|mut c| {
        let old = c.current_identity;
        c.current_identity = Some(target);
        old
    });
    world.raise(
        ling,
        &mut AfterChangelingTransform {
            stored_identity: target,
            previous_identity: old,
        },
    );
    if let Some(old) = old
        && !comp.manual_drop
    {
        drop_stored_identity(world, ling, old);
    }
    update_ui(world, ling);
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<ChangelingTransform, MapInit>(|world, ling, _| {
        let Some(proto) = world
            .get::<ChangelingTransform>(ling)
            .and_then(|c| c.changeling_transform_action.clone())
        else {
            return;
        };
        let action = world.add_action(ling, &proto, None);
        if let Some(mut c) = world.get_mut::<ChangelingTransform>(ling) {
            c.changeling_transform_action_entity = action;
        }
        world.ensure_comp::<UserInterface>(ling);
        if let Some(mut ui) = world.get_mut::<UserInterface>(ling) {
            ui.interfaces.insert(
                TRANSFORM_UI_KEY.to_owned(),
                InterfaceData {
                    kind: TRANSFORM_UI_KIND.to_owned(),
                    interaction_range: 0.0,
                },
            );
        }
    });
    world.subscribe::<ChangelingTransform, ComponentRemove>(|world, ling, _| {
        if let Some(action) = world
            .get::<ChangelingTransform>(ling)
            .and_then(|c| c.changeling_transform_action_entity)
        {
            world.remove_action(ling, action);
        }
    });
    world.subscribe::<ChangelingTransform, ActionEvent>(|world, ling, event| {
        if event.kind != TRANSFORM_EVENT {
            return;
        }
        if world.get::<UserInterface>(ling).is_none()
            || world.get::<ChangelingIdentity>(ling).is_none()
        {
            return;
        }
        if !world.ui_open_for(ling, TRANSFORM_UI_KEY, event.performer) {
            world.open_ui(ling, TRANSFORM_UI_KEY, event.performer);
            update_ui(world, ling);
        }
    });
    world.subscribe::<ChangelingTransform, BoundUiMessage<ChangelingTransformIdentitySelect>>(
        |world, ling, event| on_select(world, ling, event.message.identity),
    );
    world.subscribe::<ChangelingTransform, BoundUiMessage<ChangelingTransformIdentityDrop>>(
        |world, ling, event| on_drop(world, ling, event.message.identity),
    );
    world.subscribe::<ChangelingTransform, DoAfterDone<TransformDoAfter>>(|world, ling, event| {
        event.handled = true;
        if event.cancelled {
            return;
        }
        if let Some(target) = event.target {
            transform_into_now(world, ling, target);
        }
    });
    world.subscribe::<ChangelingTransform, ChangelingGainedOrUpdatedIdentity>(|world, ling, _| {
        update_ui(world, ling);
    });
    // Хранилище пустеет, если у новой личности его нет (`StorageBeforeTransform`).
    world.subscribe::<crate::storage::Storage, BeforeChangelingTransform>(|world, ling, event| {
        if world
            .get::<crate::storage::Storage>(event.stored_identity)
            .is_some()
        {
            return;
        }
        world.empty_container(ling, crate::storage::STORAGE_CONTAINER);
    });
}
