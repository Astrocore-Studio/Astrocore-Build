//! Клонер ДНК генокрада: пустой клонер берёт пробу у гуманоида (копия на карте-хранилище),
//! полный — вкалывает её другому гуманоиду: тот получает внешность, компоненты по
//! настройкам клонирования и имя; глаголом пробу можно сбросить. Образец —
//! `ChangelingClonerSystem`, `ChangelingClonerComponent` SS14 @ 2f4a2aad.
//!
//! Как в SS14: ДНК переносится на клонер и при заборе, и при уколе (до перезаписи);
//! одноразовый клонер становится использованным ещё до проверки копии.
//! Отличие: в сообщениях — имена, а не опознанные личности.
//! Нет пока: событий переименования (`raiseNameChangeEvents`) — имя меняется молча.

use astrocore_audio::AudioWorldExt;
use astrocore_ecs::{ComponentRemove, EventWorldExt, LifecycleWorldExt, MetaData};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_net::AppearanceWorldExt;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{
    CLONER_VISUALS, ChangelingCloner, ChangelingClonerState, ClonerDrawDoAfter, ClonerInjectDoAfter,
};
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::body::HumanoidProfile;
use crate::do_after::{DoAfterArgs, DoAfterDone, DoAfterStart, DoAfterWorldExt};
use crate::examine::{Examined, loc};
use crate::interaction::AfterInteract;
use crate::popups::{PopupType, PopupWorldExt};
use crate::verbs::{GetVerbs, Verb, VerbKind};

fn set_state(world: &mut World, cloner: Entity, state: ChangelingClonerState) {
    if let Some(mut c) = world.get_mut::<ChangelingCloner>(cloner) {
        c.state = state;
    }
    world.set_appearance(cloner, CLONER_VISUALS, state.name());
}

fn log(world: &mut World, text: String) {
    add_admin_log(world, LogType::Identity, LogImpact::Medium, &text, &[], &[]);
}

/// Начать забор или укол (`TryDraw`/`TryInject`).
fn try_start(
    world: &mut World,
    cloner: Entity,
    target: Entity,
    user: Entity,
    state: ChangelingClonerState,
) -> bool {
    let Some(comp) = world.get::<ChangelingCloner>(cloner).cloned() else {
        return false;
    };
    if comp.state != state || world.get::<HumanoidProfile>(target).is_none() {
        return false;
    }
    let mut args = DoAfterArgs::new(
        user,
        comp.do_after,
        Some(target),
        Some(cloner),
        Some(cloner),
    );
    args.break_on_damage = true;
    args.break_on_move = true;
    args.need_hand = true;
    let started = if state == ChangelingClonerState::Empty {
        world.try_start_do_after(args, ClonerDrawDoAfter)
    } else {
        world.try_start_do_after(args, ClonerInjectDoAfter)
    };
    if started == DoAfterStart::Refused {
        return false;
    }
    let verb = if state == ChangelingClonerState::Empty {
        "draw"
    } else {
        "inject"
    };
    let args = [
        ("user", LocArg::from(world.entity_name(user))),
        ("target", LocArg::from(world.entity_name(target))),
    ];
    let user_msg = loc(
        world,
        &format!("changeling-cloner-component-{verb}-user"),
        &args,
    );
    let target_msg = loc(
        world,
        &format!("changeling-cloner-component-{verb}-target"),
        &args,
    );
    world.popup_entity_for(&user_msg, target, user, PopupType::Small);
    if user != target {
        world.popup_entity_for(&target_msg, user, target, PopupType::LargeCaution);
    }
    true
}

/// Взять пробу (`Draw`).
pub fn draw(world: &mut World, cloner: Entity, target: Entity, user: Entity) {
    let Some(comp) = world.get::<ChangelingCloner>(cloner).cloned() else {
        return;
    };
    if comp.state != ChangelingClonerState::Empty || world.get::<HumanoidProfile>(target).is_none()
    {
        return;
    }
    let text = format!(
        "{} is using {} to draw DNA from {}.",
        world.entity_name(user),
        world.entity_name(cloner),
        world.entity_name(target)
    );
    log(world, text);
    let backup = super::identity::clone_to_paused_map(world, &comp.settings, target);
    if let Some(mut c) = world.get_mut::<ChangelingCloner>(cloner) {
        c.cloned_backup = backup;
    }
    if backup.is_none() {
        return;
    }
    set_state(world, cloner, ChangelingClonerState::Filled);
    if let Some(sound) = &comp.draw_sound {
        world.play_entity(sound, target, None);
    }
    crate::forensics::transfer_dna(world, cloner, target, true);
}

/// Вколоть пробу (`Inject`).
pub fn inject(world: &mut World, cloner: Entity, target: Entity, user: Entity) {
    let Some(comp) = world.get::<ChangelingCloner>(cloner).cloned() else {
        return;
    };
    if comp.state != ChangelingClonerState::Filled || world.get::<HumanoidProfile>(target).is_none()
    {
        return;
    }
    let Some(settings) = crate::cloning_settings::settings(world, &comp.settings) else {
        return;
    };
    if let Some(sound) = &comp.inject_sound {
        world.play_entity(sound, target, None);
    }
    crate::forensics::transfer_dna(world, cloner, target, true);
    if !comp.reusable {
        set_state(world, cloner, ChangelingClonerState::Spent);
    }
    let Some(backup) = comp.cloned_backup.filter(|b| world.get_entity(*b).is_ok()) else {
        return;
    };
    let text = format!(
        "{} is using {} to inject DNA into {} changing their identity to {}.",
        world.entity_name(user),
        world.entity_name(cloner),
        world.entity_name(target),
        world.entity_name(backup)
    );
    log(world, text);
    crate::cloning::copy_appearance_from(world, backup, target);
    crate::cloning_settings::clone_components(world, backup, target, &settings);
    let name = world.entity_name(backup);
    if let Some(mut meta) = world.get_mut::<MetaData>(target) {
        meta.name = Some(name);
    }
}

/// Сбросить пробу (`Reset`).
pub fn reset(world: &mut World, cloner: Entity, user: Option<Entity>) {
    let Some(backup) = world
        .get::<ChangelingCloner>(cloner)
        .map(|c| c.cloned_backup)
    else {
        return;
    };
    if let Some(backup) = backup {
        world.queue_delete(backup);
    }
    if let Some(mut c) = world.get_mut::<ChangelingCloner>(cloner) {
        c.cloned_backup = None;
    }
    set_state(world, cloner, ChangelingClonerState::Empty);
    if let Some(user) = user {
        let text = loc(world, "changeling-cloner-component-reset-popup", &[]);
        world.popup_entity_for(&text, user, user, PopupType::Small);
    }
}

fn on_get_verbs(world: &mut World, cloner: Entity, event: &mut GetVerbs) {
    if event.kind != VerbKind::Other
        || !event.can_interact
        || !event.can_access
        || world.get::<crate::hands::Hands>(event.user).is_none()
    {
        return;
    }
    let Some(comp) = world.get::<ChangelingCloner>(cloner).cloned() else {
        return;
    };
    if !comp.can_reset || comp.state == ChangelingClonerState::Spent {
        return;
    }
    let user = event.user;
    let text = loc(world, "changeling-cloner-component-reset-verb", &[]);
    let mut verb = Verb::new(VerbKind::Other, text, move |world| {
        reset(world, cloner, Some(user));
    });
    verb.disabled = comp.cloned_backup.is_none();
    verb.do_contact_interaction = Some(true);
    event.verbs.push(verb);
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<ChangelingCloner, ComponentRemove>(|world, cloner, _| {
        if let Some(backup) = world
            .get::<ChangelingCloner>(cloner)
            .and_then(|c| c.cloned_backup)
        {
            world.queue_delete(backup);
        }
    });
    world.subscribe::<ChangelingCloner, Examined>(|world, cloner, event| {
        if !event.is_in_details_range {
            return;
        }
        let Some(state) = world.get::<ChangelingCloner>(cloner).map(|c| c.state) else {
            return;
        };
        let key = match state {
            ChangelingClonerState::Empty => "changeling-cloner-component-empty",
            ChangelingClonerState::Filled => "changeling-cloner-component-filled",
            ChangelingClonerState::Spent => "changeling-cloner-component-spent",
        };
        event.push_markup(loc(world, key, &[]), 0);
    });
    world.subscribe::<ChangelingCloner, GetVerbs>(on_get_verbs);
    world.subscribe::<ChangelingCloner, AfterInteract>(|world, cloner, event| {
        let Some(target) = event.target.filter(|_| !event.handled && event.can_reach) else {
            return;
        };
        let Some(state) = world.get::<ChangelingCloner>(cloner).map(|c| c.state) else {
            return;
        };
        if state != ChangelingClonerState::Spent {
            event.handled |= try_start(world, cloner, target, event.user, state);
        }
    });
    world.subscribe::<ChangelingCloner, DoAfterDone<ClonerDrawDoAfter>>(|world, cloner, event| {
        if event.handled || event.cancelled {
            return;
        }
        let Some(target) = event.target else {
            return;
        };
        draw(world, cloner, target, event.user);
        event.handled = true;
    });
    world.subscribe::<ChangelingCloner, DoAfterDone<ClonerInjectDoAfter>>(
        |world, cloner, event| {
            if event.handled || event.cancelled {
                return;
            }
            let Some(target) = event.target else {
                return;
            };
            inject(world, cloner, target, event.user);
            event.handled = true;
        },
    );
}
