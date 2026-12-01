//! Смена облика хамелеона: имя, описание, вид предмета и одежды берутся из выбранного
//! прототипа; глагол открывает окно выбора; импульс электромагнита меняет облик на
//! случайный, а пока вещь выключена — ещё и непрерывно. Образец —
//! `SharedChameleonClothingSystem` (`UpdateVisuals`, `OnVerb`, `OnEmpPulse`),
//! `ChameleonClothingSystem` сервера SS14 @ 2f4a2aad.
//!
//! Как в SS14: при появлении облик ставится принудительно; повторный выбор того же облика
//! ничего не делает; ID-карта не меняет имя и описание; глагол недоступен, если вещь
//! заперта.
//! Нет пока: блокировки опознания (`IdentityBlocker` — нет системы опознания), отметки
//! контрабанды (`ContrabandSystem`), переноса данных внешнего вида (`AppendData`).

use astrocore_ecs::{EventWorldExt, GameTime, MapInit, MetaData};
use astrocore_prototypes::Prototypes;
use astrocore_ui::{BoundUiMessage, UiWorldExt};
use bevy_ecs::entity::Entity;
use bevy_ecs::query::With;
use bevy_ecs::world::World;

use super::components::{
    CHAMELEON_UI_KEY, ChameleonClothing, ChameleonPrototypeSelected, ChameleonUiState,
};
use super::variants::{is_valid_target, random_valid_prototype};
use crate::access::IdCard;
use crate::emp::{EmpDisabled, EmpPulse};
use crate::examine::loc;
use crate::inventory::{Clothing, Equipped, Unequipped};
use crate::item::Item;
use crate::verbs::{GetVerbs, Verb, VerbKind};

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

/// Скопировать облик прототипа (`UpdateVisuals`).
fn update_visuals(world: &mut World, uid: Entity, proto_id: &str) {
    let Some(proto) = world
        .get_resource::<Prototypes>()
        .and_then(|p| p.entity(proto_id))
        .cloned()
    else {
        return;
    };
    if world.get::<IdCard>(uid).is_none()
        && let Some(mut meta) = world.get_mut::<MetaData>(uid)
    {
        meta.name = Some(proto.name.clone().unwrap_or_default());
        meta.description = Some(proto.description.clone().unwrap_or_default());
    }
    let other_item = proto
        .component("Item")
        .and_then(|c| astrocore_data::from_node::<Item>(&c.node).ok());
    if let Some(other) = other_item
        && let Some(mut item) = world.get_mut::<Item>(uid)
    {
        item.sprite = other.sprite;
        item.inhand_visuals = other.inhand_visuals;
        item.held_prefix = other.held_prefix;
    }
    let other_clothing = proto
        .component("Clothing")
        .and_then(|c| astrocore_data::from_node::<Clothing>(&c.node).ok());
    if let Some(other) = other_clothing
        && let Some(mut clothing) = world.get_mut::<Clothing>(uid)
    {
        clothing.clothing_visuals = other.clothing_visuals;
        clothing.equipped_prefix = other.equipped_prefix;
        clothing.sprite = other.sprite;
    }
}

fn update_ui(world: &mut World, uid: Entity) {
    let Some(comp) = world.get::<ChameleonClothing>(uid).cloned() else {
        return;
    };
    let state = ChameleonUiState {
        slot: comp.slot,
        selected_id: comp.default,
        required_tag: comp.require_tag,
    };
    world.set_ui_state(uid, CHAMELEON_UI_KEY, &state);
}

/// Выбрать облик (`SetSelectedPrototype`).
pub fn set_selected_prototype(
    world: &mut World,
    uid: Entity,
    proto_id: Option<&str>,
    force_update: bool,
    validate: bool,
) {
    let Some(comp) = world.get::<ChameleonClothing>(uid).cloned() else {
        return;
    };
    if comp.default.as_deref() == proto_id && !force_update {
        return;
    }
    let Some(proto_id) = proto_id.filter(|id| !id.is_empty()) else {
        return;
    };
    let valid = {
        let Some(proto) = world
            .get_resource::<Prototypes>()
            .and_then(|p| p.entity(proto_id))
        else {
            return;
        };
        !validate || is_valid_target(proto, comp.slot, comp.require_tag.as_deref())
    };
    if !valid {
        return;
    }
    if let Some(mut c) = world.get_mut::<ChameleonClothing>(uid) {
        c.default = Some(proto_id.to_owned());
    }
    update_visuals(world, uid, proto_id);
    update_ui(world, uid);
}

/// Случайный облик.
fn randomize(world: &mut World, uid: Entity) {
    let Some(comp) = world.get::<ChameleonClothing>(uid).cloned() else {
        return;
    };
    let pick = random_valid_prototype(world, comp.slot, comp.require_tag.as_deref());
    set_selected_prototype(world, uid, pick.as_deref(), false, true);
}

fn on_verb(world: &mut World, uid: Entity, event: &mut GetVerbs) {
    if event.kind != VerbKind::Interaction
        || !event.can_access
        || !event.can_interact
        || crate::lock::is_locked(world, uid)
    {
        return;
    }
    if !world
        .get::<ChameleonClothing>(uid)
        .is_some_and(|c| c.show_verb)
    {
        return;
    }
    let user = event.user;
    let text = loc(world, "chameleon-component-verb-text", &[]);
    let mut verb = Verb::new(VerbKind::Interaction, text, move |world| {
        if world.ui_open_for(uid, CHAMELEON_UI_KEY, user) {
            world.close_ui(uid, CHAMELEON_UI_KEY, user);
        } else {
            world.open_ui(uid, CHAMELEON_UI_KEY, user);
            update_ui(world, uid);
        }
    });
    verb.icon = Some("/Textures/Interface/VerbIcons/settings.svg.192dpi.png".into());
    event.verbs.push(verb);
}

fn on_emp(world: &mut World, uid: Entity, event: &mut EmpPulse) {
    let Some(comp) = world.get::<ChameleonClothing>(uid).cloned() else {
        return;
    };
    if !comp.affected_by_emp {
        return;
    }
    if comp.emp_continuous {
        let next = now(world) + 1.0 / f64::from(comp.emp_change_intensity);
        if let Some(mut c) = world.get_mut::<ChameleonClothing>(uid) {
            c.next_emp_change = next;
        }
    }
    randomize(world, uid);
    event.affected = true;
    event.disabled = true;
}

/// Непрерывная смена облика под импульсом (`ChameleonClothingSystem.Update`).
pub fn update(world: &mut World) {
    let time = now(world);
    let mut due: Vec<Entity> = world
        .query_filtered::<(Entity, &ChameleonClothing), With<EmpDisabled>>()
        .iter(world)
        .filter(|(_, c)| c.emp_continuous && time >= c.next_emp_change)
        .map(|(e, _)| e)
        .collect();
    due.sort();
    for uid in due {
        randomize(world, uid);
        if let Some(mut c) = world.get_mut::<ChameleonClothing>(uid) {
            c.next_emp_change += 1.0 / f64::from(c.emp_change_intensity);
        }
    }
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<ChameleonClothing, MapInit>(|world, uid, _| {
        let default = world
            .get::<ChameleonClothing>(uid)
            .and_then(|c| c.default.clone());
        set_selected_prototype(world, uid, default.as_deref(), true, true);
    });
    world.subscribe::<ChameleonClothing, Equipped>(|world, uid, event| {
        if event.item != uid {
            return;
        }
        if let Some(mut c) = world.get_mut::<ChameleonClothing>(uid) {
            c.user = Some(event.wearer);
        }
    });
    world.subscribe::<ChameleonClothing, Unequipped>(|world, uid, event| {
        if event.item != uid {
            return;
        }
        if let Some(mut c) = world.get_mut::<ChameleonClothing>(uid) {
            c.user = None;
        }
    });
    world.subscribe::<ChameleonClothing, GetVerbs>(on_verb);
    world.subscribe::<ChameleonClothing, EmpPulse>(on_emp);
    world.subscribe::<ChameleonClothing, BoundUiMessage<ChameleonPrototypeSelected>>(
        |world, uid, event| {
            let id = event.message.selected_id.clone();
            set_selected_prototype(world, uid, Some(&id), false, true);
        },
    );
}
