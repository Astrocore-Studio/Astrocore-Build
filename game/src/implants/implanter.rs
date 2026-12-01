//! Имплантер: вживляет имплант из своего слота (себе — сразу, другому — с задержкой) и в
//! режиме извлечения вынимает выбранный имплант; при неудаче извлечения ранит
//! пользователя. Образец — `SharedImplanterSystem`, `ImplanterComponent` SS14 @ 2f4a2aad.
//!
//! Как в SS14: после вживления многоразовый имплантер переходит в режим извлечения,
//! после извлечения — во вживление (если имплант не постоянный); одинаковый имплант
//! второй раз не вживить, если имплантер это не разрешает; использование в руке в
//! режиме извлечения открывает выбор импланта. Отличие: в сообщениях — имя, а не
//! опознанная личность (системы опознания пока нет).

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{ComponentInit, EventWorldExt, MapInit, MetaData, RegistryWorldExt};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::{ContainerWorldExt, EntInsertedIntoContainer};
use astrocore_net::AppearanceWorldExt;
use astrocore_ui::{BoundUiMessage, UiWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use super::subdermal::{IMPLANT_SLOT, SubdermalImplant, can_remove, ensure_implanted};
use crate::damage::{DamageSpecifier, DamageableWorldExt};
use crate::do_after::{DoAfterArgs, DoAfterDone, DoAfterWorldExt};
use crate::examine::{Examined, loc};
use crate::interaction::{AfterInteract, UseInHand};
use crate::item_slots::{ItemSlot, add_item_slot, slot_item};
use crate::popups::{PopupType, PopupWorldExt};
use crate::whitelist::{EntityWhitelist, check_both};

/// Слот импланта в имплантере (`ImplanterSlotId`).
pub const IMPLANTER_SLOT: &str = "implanter_slot";
/// Ключ окна выбора импланта (`DeimplantUiKey.Key`).
pub const DEIMPLANT_UI_KEY: &str = "enum.DeimplantUiKey.Key";
/// Вид: в имплантере есть имплант (`ImplanterVisuals.Full`).
pub const VISUALS_FULL: &str = "enum.ImplanterVisuals.Full";
/// Вид: только вживляет (`ImplanterImplantOnlyVisuals.ImplantOnly`).
pub const VISUALS_IMPLANT_ONLY: &str = "enum.ImplanterImplantOnlyVisuals.ImplantOnly";

/// Режим (`ImplanterToggleMode`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImplanterToggleMode {
    #[default]
    Inject,
    Draw,
}

fn five() -> f64 {
    5.0
}
fn twenty_five() -> f64 {
    25.0
}
fn splat() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Effects/Fluids/splat.ogg")
}

/// Имплантер (`ImplanterComponent`).
#[derive(Component, Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Implanter {
    #[serde(default)]
    pub whitelist: Option<EntityWhitelist>,
    #[serde(default)]
    pub blacklist: Option<EntityWhitelist>,
    #[serde(default)]
    pub implant: Option<String>,
    #[serde(default = "five")]
    pub implant_time: f64,
    #[serde(default = "twenty_five")]
    pub draw_time: f64,
    #[serde(default)]
    pub implant_only: bool,
    #[serde(default)]
    pub current_mode: ImplanterToggleMode,
    /// Название и описание импланта внутри (`ImplantData`).
    #[serde(skip)]
    pub implant_data: (String, String),
    #[serde(default)]
    pub allow_multiple_implants: bool,
    #[serde(default)]
    pub implanter_slot: ItemSlot,
    #[serde(default)]
    pub allow_deimplant_all: bool,
    #[serde(default)]
    pub deimplant_whitelist: Vec<String>,
    #[serde(default)]
    pub deimplant_failure_damage: DamageSpecifier,
    #[serde(default)]
    pub deimplant_chosen: Option<String>,
    #[serde(default = "splat")]
    pub implanter_draw_fail_sound: SoundSpecifier,
}

/// Вживление с задержкой (`ImplantEvent`).
#[derive(Debug, Clone, Copy)]
pub struct ImplantDoAfter;

/// Извлечение с задержкой (`DrawEvent`).
#[derive(Debug, Clone, Copy)]
pub struct DrawDoAfter;

/// Можно ли вживить (`AddImplantAttemptEvent`). На цели.
#[derive(Debug, Clone, Copy)]
pub struct AddImplantAttempt {
    pub user: Entity,
    pub target: Entity,
    pub implant: Entity,
    pub implanter: Entity,
    pub cancelled: bool,
}

/// Выбрать извлекаемый имплант (`DeimplantChangeVerbMessage`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeimplantChangeVerbMessage {
    pub implant: String,
}

/// Состояние окна выбора: прототипы для извлечения и выбранный.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DeimplantUiState {
    pub implants: Vec<String>,
    pub chosen: Option<String>,
}

fn prototype_of(world: &World, entity: Entity) -> Option<String> {
    world
        .get::<MetaData>(entity)
        .and_then(|m| m.prototype.as_deref().map(str::to_owned))
}

fn implanter(world: &World, entity: Entity) -> Option<Implanter> {
    world.get::<Implanter>(entity).cloned()
}

/// Такой же имплант уже вживлён (`CheckSameImplant`).
pub fn check_same_implant(world: &World, target: Entity, implant: Entity) -> bool {
    let prototype = prototype_of(world, implant);
    super::subdermal::implants_of(world, target)
        .into_iter()
        .any(|i| prototype_of(world, i) == prototype)
}

/// Имплант из слота, если его можно вживить (`CanImplant`); `Err(Some)` — имплант есть,
/// но нельзя.
pub fn can_implant(
    world: &mut World,
    user: Entity,
    target: Entity,
    implanter_entity: Entity,
) -> Result<Entity, Option<Entity>> {
    let Some(comp) = implanter(world, implanter_entity) else {
        return Err(None);
    };
    let Some(implant) = slot_item(world, implanter_entity, IMPLANTER_SLOT) else {
        return Err(None);
    };
    let Some(implant_comp) = world.get::<SubdermalImplant>(implant).cloned() else {
        return Err(None);
    };
    if !check_both(
        world,
        target,
        comp.blacklist.as_ref(),
        comp.whitelist.as_ref(),
    ) || !check_both(
        world,
        target,
        implant_comp.blacklist.as_ref(),
        implant_comp.whitelist.as_ref(),
    ) {
        return Err(Some(implant));
    }
    let mut attempt = AddImplantAttempt {
        user,
        target,
        implant,
        implanter: implanter_entity,
        cancelled: false,
    };
    world.raise(target, &mut attempt);
    if attempt.cancelled {
        Err(Some(implant))
    } else {
        Ok(implant)
    }
}

/// Вид имплантера (`ChangeOnImplantVisualizer`).
fn update_visuals(world: &mut World, entity: Entity) {
    let Some(comp) = implanter(world, entity) else {
        return;
    };
    let full = slot_item(world, entity, IMPLANTER_SLOT).is_some();
    world.set_appearance(entity, VISUALS_FULL, full);
    if comp.current_mode == ImplanterToggleMode::Inject && comp.implant_only {
        world.set_appearance(entity, VISUALS_IMPLANT_ONLY, true);
    }
}

fn set_mode(world: &mut World, entity: Entity, mode: ImplanterToggleMode) {
    if let Some(mut comp) = world.get_mut::<Implanter>(entity) {
        comp.current_mode = mode;
    }
    update_visuals(world, entity);
}

/// Вживить (`Implant`).
pub fn implant(world: &mut World, user: Entity, target: Entity, implanter_entity: Entity) {
    let Ok(implant) = can_implant(world, user, target, implanter_entity) else {
        return;
    };
    let Some(comp) = implanter(world, implanter_entity) else {
        return;
    };
    if !comp.allow_multiple_implants && check_same_implant(world, target, implant) {
        let args = [
            ("implant", LocArg::from(world.entity_arg(implant))),
            ("target", LocArg::from(world.entity_name(target))),
        ];
        let text = loc(world, "implanter-component-implant-already", &args);
        world.popup_entity_for(&text, target, user, PopupType::Small);
        return;
    }
    ensure_implanted(world, target);
    let _ = world.remove_from_container(implant, None);
    if let Err(error) = world.insert_into_container(implant, target, IMPLANT_SLOT) {
        eprintln!("имплант не вживлён: {error:?}");
    }
    if comp.current_mode == ImplanterToggleMode::Inject && !comp.implant_only {
        set_mode(world, implanter_entity, ImplanterToggleMode::Draw);
    } else {
        set_mode(world, implanter_entity, ImplanterToggleMode::Inject);
    }
    crate::forensics::transfer_dna(world, implanter_entity, target, true);
}

fn start(world: &mut World, implanter_entity: Entity, user: Entity, target: Entity, draw: bool) {
    let Some(comp) = implanter(world, implanter_entity) else {
        return;
    };
    let delay = if draw {
        comp.draw_time
    } else {
        comp.implant_time
    };
    let mut args = DoAfterArgs::new(
        user,
        delay,
        Some(target),
        Some(implanter_entity),
        Some(implanter_entity),
    );
    args.break_on_damage = true;
    args.break_on_move = true;
    args.need_hand = true;
    let started = if draw {
        world.try_start_do_after(args, DrawDoAfter)
    } else {
        world.try_start_do_after(args, ImplantDoAfter)
    };
    if started == crate::do_after::DoAfterStart::Refused {
        return;
    }
    let text = loc(world, "injector-component-needle-injecting-user", &[]);
    world.popup_entity_for(&text, target, user, PopupType::Small);
    if user != target {
        let key = if draw {
            "implanter-component-draw-target"
        } else {
            "implanter-component-implanting-target"
        };
        let name = LocArg::from(world.entity_name(user));
        let text = loc(world, key, &[("user", name)]);
        world.popup_entity_for(&text, user, target, PopupType::Small);
    }
}

fn permanent_failure_popup(world: &mut World, implant: Entity, target: Entity, user: Entity) {
    let args = [
        ("implant", LocArg::from(world.entity_name(implant))),
        ("target", LocArg::from(world.entity_name(target))),
    ];
    let text = loc(world, "implanter-draw-failed-permanent", &args);
    world.popup_entity_for(&text, target, user, PopupType::Small);
}

fn draw_into_implanter(
    world: &mut World,
    implanter_entity: Entity,
    target: Entity,
    implant: Entity,
) {
    let _ = world.remove_from_container(implant, None);
    let _ = world.insert_into_container(implant, implanter_entity, IMPLANTER_SLOT);
    crate::forensics::transfer_dna(world, implanter_entity, target, true);
}

fn catastrophic_failure(world: &mut World, implanter_entity: Entity, user: Entity) {
    let Some(comp) = implanter(world, implanter_entity) else {
        return;
    };
    world.change_damage(
        user,
        &comp.deimplant_failure_damage,
        true,
        true,
        Some(implanter_entity),
    );
    let name = LocArg::from(world.entity_name(user));
    let text = loc(
        world,
        "implanter-draw-failed-catastrophically",
        &[("user", name)],
    );
    world.popup_entity_for(&text, user, user, PopupType::MediumCaution);
    world.play_entity(&comp.implanter_draw_fail_sound, implanter_entity, None);
}

/// Извлечь (`Draw`).
pub fn draw(world: &mut World, implanter_entity: Entity, user: Entity, target: Entity) {
    let Some(comp) = implanter(world, implanter_entity) else {
        return;
    };
    if world.container(implanter_entity, IMPLANTER_SLOT).is_none() {
        return;
    }
    if world.container(target, IMPLANT_SLOT).is_none() {
        catastrophic_failure(world, implanter_entity, user);
        return;
    }
    let implants = super::subdermal::implants_of(world, target);
    let mut permanent = false;
    let to_implant_mode = |world: &mut World, permanent: bool| {
        if comp.current_mode == ImplanterToggleMode::Draw && !comp.implant_only && !permanent {
            set_mode(world, implanter_entity, ImplanterToggleMode::Inject);
        }
    };
    if comp.allow_deimplant_all {
        for implant in implants {
            let Some(implant_comp) = world.get::<SubdermalImplant>(implant).cloned() else {
                continue;
            };
            if !can_remove(world, implant) {
                permanent_failure_popup(world, implant, target, user);
                permanent = implant_comp.permanent;
                continue;
            }
            draw_into_implanter(world, implanter_entity, target, implant);
            permanent = implant_comp.permanent;
            break;
        }
        to_implant_mode(world, permanent);
        return;
    }
    // Как в SS14: подходит последний совпавший с выбором имплант.
    let mut found = None;
    for implant in implants {
        let Some(implant_comp) = world.get::<SubdermalImplant>(implant) else {
            continue;
        };
        let chosen = comp.deimplant_chosen.as_deref();
        let override_match = chosen == implant_comp.drawable_proto_id_override.as_deref();
        let prototype = prototype_of(world, implant);
        if override_match || (prototype.is_some() && chosen == prototype.as_deref()) {
            found = Some(implant);
        }
    }
    let Some(implant) = found else {
        catastrophic_failure(world, implanter_entity, user);
        return;
    };
    let permanent = world
        .get::<SubdermalImplant>(implant)
        .is_some_and(|c| c.permanent);
    if can_remove(world, implant) {
        draw_into_implanter(world, implanter_entity, target, implant);
    } else {
        permanent_failure_popup(world, implant, target, user);
    }
    to_implant_mode(world, permanent);
}

fn on_after_interact(world: &mut World, entity: Entity, event: &mut AfterInteract) {
    let Some(target) = event.target else {
        return;
    };
    if !event.can_reach || event.handled {
        return;
    }
    let Some(comp) = implanter(world, entity) else {
        return;
    };
    if !check_both(
        world,
        target,
        comp.blacklist.as_ref(),
        comp.whitelist.as_ref(),
    ) {
        return;
    }
    if comp.current_mode == ImplanterToggleMode::Draw && !comp.implant_only {
        start(world, entity, event.user, target, true);
    } else {
        match can_implant(world, event.user, target, entity) {
            Err(None) => return,
            Err(Some(implant)) => {
                let args = [
                    ("implant", LocArg::from(world.entity_arg(implant))),
                    ("target", LocArg::from(world.entity_name(target))),
                ];
                let text = loc(world, "implanter-component-implant-failed", &args);
                world.popup_entity_for(&text, target, event.user, PopupType::Small);
                event.handled = true;
                return;
            }
            Ok(_) if event.user == target => implant(world, target, target, entity),
            Ok(_) => start(world, entity, event.user, target, false),
        }
    }
    event.handled = true;
}

/// Окно выбора импланта (`TryOpenUi`).
fn toggle_deimplant_ui(world: &mut World, entity: Entity, user: Entity) {
    let Some(comp) = implanter(world, entity) else {
        return;
    };
    if world.ui_open_for(entity, DEIMPLANT_UI_KEY, user) {
        world.close_ui(entity, DEIMPLANT_UI_KEY, user);
    } else {
        world.open_ui(entity, DEIMPLANT_UI_KEY, user);
    }
    let chosen = comp
        .deimplant_chosen
        .clone()
        .or_else(|| comp.deimplant_whitelist.first().cloned());
    if let Some(mut c) = world.get_mut::<Implanter>(entity) {
        c.deimplant_chosen = chosen.clone();
    }
    let state = DeimplantUiState {
        implants: comp.deimplant_whitelist,
        chosen,
    };
    world.set_ui_state(entity, DEIMPLANT_UI_KEY, &state);
}

pub(super) fn register(world: &mut World) {
    world.register_data_component::<Implanter>();
    world.subscribe::<Implanter, ComponentInit>(|world, entity, _| {
        let Some(comp) = implanter(world, entity) else {
            return;
        };
        let mut slot = comp.implanter_slot;
        if comp.implant.is_some() {
            slot.starting_item = comp.implant;
        }
        add_item_slot(world, entity, IMPLANTER_SLOT, slot);
    });
}

pub(super) fn install(world: &mut World) {
    world.register_ui_message::<DeimplantChangeVerbMessage>();
    world.subscribe::<Implanter, MapInit>(|world, entity, _| {
        if let Some(mut comp) = world.get_mut::<Implanter>(entity)
            && comp.deimplant_chosen.is_none()
        {
            comp.deimplant_chosen = comp.deimplant_whitelist.first().cloned();
        }
        update_visuals(world, entity);
    });
    world.subscribe::<Implanter, EntInsertedIntoContainer>(|world, entity, event| {
        if &*event.container != IMPLANTER_SLOT {
            return;
        }
        let name = world.entity_name(event.entity);
        let description = world
            .get::<MetaData>(event.entity)
            .and_then(|m| m.description.clone())
            .unwrap_or_default();
        if let Some(mut comp) = world.get_mut::<Implanter>(entity) {
            comp.implant_data = (name, description);
        }
        update_visuals(world, entity);
    });
    world.subscribe::<Implanter, Examined>(|world, entity, event| {
        if !event.is_in_details_range || slot_item(world, entity, IMPLANTER_SLOT).is_none() {
            return;
        }
        let description = implanter(world, entity)
            .map(|c| c.implant_data.1)
            .unwrap_or_default();
        let text = loc(
            world,
            "implanter-contained-implant-text",
            &[("desc", LocArg::from(description))],
        );
        event.push_markup(text, 0);
    });
    world.subscribe::<Implanter, AfterInteract>(on_after_interact);
    world.subscribe::<Implanter, UseInHand>(|world, entity, event| {
        if implanter(world, entity).is_some_and(|c| c.current_mode == ImplanterToggleMode::Draw) {
            toggle_deimplant_ui(world, entity, event.user);
        }
    });
    world.subscribe::<Implanter, BoundUiMessage<DeimplantChangeVerbMessage>>(
        |world, entity, event| {
            let chosen = event.message.implant.clone();
            let Some(mut comp) = world.get_mut::<Implanter>(entity) else {
                return;
            };
            comp.deimplant_chosen = Some(chosen.clone());
            let state = DeimplantUiState {
                implants: comp.deimplant_whitelist.clone(),
                chosen: Some(chosen),
            };
            world.set_ui_state(entity, DEIMPLANT_UI_KEY, &state);
        },
    );
    world.subscribe::<Implanter, DoAfterDone<ImplantDoAfter>>(|world, entity, event| {
        if event.cancelled || event.handled {
            return;
        }
        let Some(target) = event.target else {
            return;
        };
        implant(world, event.user, target, entity);
        event.handled = true;
    });
    world.subscribe::<Implanter, DoAfterDone<DrawDoAfter>>(|world, entity, event| {
        if event.cancelled || event.handled {
            return;
        }
        let Some(target) = event.target else {
            return;
        };
        draw(world, entity, event.user, target);
        event.handled = true;
    });
}
