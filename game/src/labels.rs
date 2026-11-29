//! Этикетки: текст на предмете (банки, бутылки, таблетки), приписанный к имени («кружка
//! (вода)»). Этикетка из прототипа задаётся ключом локализации и переводится при появлении;
//! пустой текст снимает этикетку; при осмотре этикетка читается. Бумажная этикетка — слот для
//! листа бумаги, текст которого виден при осмотре. Ручной этикетировщик клеит заданный текст
//! (до 50 знаков) щелчком или глаголом и снимает этикетку глаголом. Образец — `LabelSystem`,
//! `LabelComponent`, `PaperLabelComponent`, `PaperLabelTypeComponent`,
//! `SharedHandLabelerSystem`, `HandLabelerComponent`, `HandLabelerLabelChangedMessage` SS14 @
//! 2f4a2aad.
//!
//! Разметка в тексте игрока не действует: в SS14 он экранируется, у нас скобки разметки
//! убираются при показе.

use astrocore_ecs::{
    ComponentInit, ComponentRemove, ComponentShutdown, EventWorldExt, MapInit, RegistryWorldExt,
};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::{EntInsertedIntoContainer, EntRemovedFromContainer};
use astrocore_net::{AppearanceWorldExt, NetRegistryWorldExt};
use astrocore_ui::{BoundUiMessage, BoundUiOpened, UiWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::examine::{Examined, loc};
use crate::interaction::AfterInteract;
use crate::item_slots::ItemSlot;
use crate::name_modifier::RefreshNameModifiers;
use crate::paper::Paper;
use crate::popups::{PopupType, PopupWorldExt};
use crate::verbs::{GetVerbs, Verb, VerbKind};
use crate::whitelist::{EntityWhitelist, check_both};

/// Контейнер бумажной этикетки (`LabelSystem.ContainerName`).
pub const PAPER_LABEL_SLOT: &str = "paper_label";
/// Ключ окна этикетировщика (`HandLabelerUiKey.Key`).
pub const HAND_LABELER_UI_KEY: &str = "enum.HandLabelerUiKey.Key";
/// Ключи вида бумажной этикетки (`PaperLabelVisuals`).
pub const HAS_LABEL: &str = "enum.PaperLabelVisuals.HasLabel";
pub const LABEL_TYPE: &str = "enum.PaperLabelVisuals.LabelType";

fn yes() -> bool {
    true
}

/// Этикетка (`LabelComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Label {
    #[serde(default)]
    pub current_label: Option<String>,
    #[serde(default)]
    pub localized_label: Option<String>,
    #[serde(default = "yes")]
    pub examinable: bool,
}

/// Слот бумажной этикетки (`PaperLabelComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaperLabel {
    #[serde(default)]
    pub label_slot: ItemSlot,
}

fn paper_type() -> String {
    "Paper".into()
}

/// Вид бумаги для этикетки (`PaperLabelTypeComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaperLabelType {
    #[serde(default = "paper_type")]
    pub paper_type: String,
}

fn fifty() -> usize {
    50
}

/// Ручной этикетировщик (`HandLabelerComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandLabeler {
    #[serde(default)]
    pub assigned_label: String,
    #[serde(default = "fifty")]
    pub max_label_chars: usize,
    #[serde(default)]
    pub whitelist: Option<EntityWhitelist>,
    #[serde(default)]
    pub blacklist: Option<EntityWhitelist>,
}

/// Состояние окна этикетировщика (`HandLabelerComponentState`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HandLabelerUiState {
    pub assigned_label: String,
    pub max_label_chars: usize,
}

/// Новый текст этикетировщика (`HandLabelerLabelChangedMessage`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HandLabelerLabelChanged {
    pub label: String,
}

/// Наклеить этикетку; пустой текст — снять (`Label`).
pub fn label(world: &mut World, entity: Entity, text: Option<&str>) {
    let Some(text) = text.filter(|t| !t.is_empty()) else {
        remove_label(world, entity);
        return;
    };
    match world.get_mut::<Label>(entity) {
        Some(mut component) => component.current_label = Some(text.to_owned()),
        None => {
            world.entity_mut(entity).insert(Label {
                current_label: Some(text.to_owned()),
                localized_label: None,
                examinable: true,
            });
        }
    }
    crate::name_modifier::refresh_name_modifiers(world, entity);
}

/// Снять этикетку (`RemoveLabel`); `true` — была.
pub fn remove_label(world: &mut World, entity: Entity) -> bool {
    let removed = world.entity_mut(entity).take::<Label>().is_some();
    if removed {
        crate::name_modifier::refresh_name_modifiers(world, entity);
    }
    removed
}

/// Текст этикетки (`GetLabelText`).
pub fn label_text(world: &World, entity: Entity) -> Option<String> {
    world.get::<Label>(entity)?.current_label.clone()
}

/// Есть ли этикетка (`HasLabel`).
pub fn has_label(world: &World, entity: Entity) -> bool {
    world.get::<Label>(entity).is_some()
}

fn plain(text: &str) -> String {
    text.replace(['[', ']'], "")
}

fn update_paper_label_appearance(world: &mut World, entity: Entity) {
    let item = crate::item_slots::slot_item(world, entity, PAPER_LABEL_SLOT);
    world.set_appearance(entity, HAS_LABEL, item.is_some());
    if let Some(kind) =
        item.and_then(|i| world.get::<PaperLabelType>(i).map(|t| t.paper_type.clone()))
    {
        world.set_appearance(entity, LABEL_TYPE, kind);
    }
}

fn on_paper_label_examined(world: &mut World, entity: Entity, event: &mut Examined) {
    let Some(item) = crate::item_slots::slot_item(world, entity, PAPER_LABEL_SLOT) else {
        return;
    };
    if !event.is_in_details_range {
        let text = loc(world, "comp-paper-label-has-label-cant-read", &[]);
        event.push_markup(text, 0);
        return;
    }
    let Some(content) = world.get::<Paper>(item).map(|p| p.content.clone()) else {
        return;
    };
    if content.trim().is_empty() {
        let text = loc(world, "comp-paper-label-has-label-blank", &[]);
        event.push_markup(text, 0);
        return;
    }
    let text = loc(world, "comp-paper-label-has-label", &[]);
    event.push_markup(text, 0);
    event.push_markup(content.trim_end().to_owned(), 0);
}

/// Наклеить текст этикетировщика (`AddLabelTo`): пустой — снять.
fn add_label_to(world: &mut World, labeler: Entity, user: Entity, target: Entity) {
    let Some(text) = world
        .get::<HandLabeler>(labeler)
        .map(|h| h.assigned_label.clone())
    else {
        return;
    };
    if text.is_empty() {
        remove_label_from(world, labeler, user, target);
        return;
    }
    label(world, target, Some(&text));
    let message = loc(world, "hand-labeler-successfully-applied", &[]);
    world.popup_entity_for(&message, user, user, PopupType::Small);
    let log = format!(
        "{} labeled {} with {}",
        world.entity_name(user),
        world.entity_name(target),
        world.entity_name(labeler)
    );
    add_admin_log(world, LogType::Action, LogImpact::Low, &log, &[], &[]);
}

/// Снять этикетку этикетировщиком (`RemoveLabelFrom`).
fn remove_label_from(world: &mut World, labeler: Entity, user: Entity, target: Entity) {
    if !has_label(world, target) {
        return;
    }
    label(world, target, None);
    let message = loc(world, "hand-labeler-successfully-removed", &[]);
    world.popup_entity_for(&message, user, user, PopupType::Small);
    let log = format!(
        "{} removed label from {} with {}",
        world.entity_name(user),
        world.entity_name(target),
        world.entity_name(labeler)
    );
    add_admin_log(world, LogType::Action, LogImpact::Low, &log, &[], &[]);
}

fn allowed(world: &World, labeler: Entity, target: Entity) -> bool {
    world
        .get::<HandLabeler>(labeler)
        .is_some_and(|h| check_both(world, target, h.blacklist.as_ref(), h.whitelist.as_ref()))
}

fn update_labeler_ui(world: &mut World, labeler: Entity) {
    let Some(component) = world.get::<HandLabeler>(labeler).cloned() else {
        return;
    };
    let state = HandLabelerUiState {
        assigned_label: component.assigned_label,
        max_label_chars: component.max_label_chars,
    };
    world.set_ui_state(labeler, HAND_LABELER_UI_KEY, &state);
}

fn on_labeler_verbs(world: &mut World, labeler: Entity, event: &mut GetVerbs) {
    if event.kind != VerbKind::Utility || !event.can_access {
        return;
    }
    let target = event.target;
    if !allowed(world, labeler, target) {
        return;
    }
    let user = event.user;
    let assigned = world
        .get::<HandLabeler>(labeler)
        .map(|h| h.assigned_label.clone())
        .unwrap_or_default();
    // Глагол «наклеить» — только с текстом.
    if !assigned.is_empty() {
        let text = loc(world, "hand-labeler-add-label-text", &[]);
        event
            .verbs
            .push(Verb::new(VerbKind::Utility, text, move |world| {
                add_label_to(world, labeler, user, target);
            }));
    }
    // «Снять» — если есть что.
    if has_label(world, target) {
        let text = loc(world, "hand-labeler-remove-label-text", &[]);
        let mut verb = Verb::new(VerbKind::Utility, text, move |world| {
            remove_label_from(world, labeler, user, target);
        });
        verb.priority = -1;
        event.verbs.push(verb);
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Label>();
    world.register_net_serde::<Label>();
    world.register_data_component::<PaperLabel>();
    world.register_data_component::<PaperLabelType>();
    world.register_data_component::<HandLabeler>();
    world.register_ui_message::<HandLabelerLabelChanged>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<Label, MapInit>(|world, entity, _| {
        if let Some(key) = world
            .get::<Label>(entity)
            .and_then(|l| l.localized_label.clone())
        {
            let text = loc(world, &key, &[]);
            if let Some(mut component) = world.get_mut::<Label>(entity) {
                component.current_label = Some(text);
            }
        }
        crate::name_modifier::refresh_name_modifiers(world, entity);
    });
    world.subscribe::<Label, ComponentShutdown>(|world, entity, event| {
        if event.entity_stage != astrocore_ecs::LifeStage::Terminating {
            crate::name_modifier::refresh_name_modifiers(world, entity);
        }
    });
    world.subscribe::<Label, Examined>(|world, entity, event| {
        let Some(component) = world.get::<Label>(entity).cloned() else {
            return;
        };
        let Some(text) = component.current_label.filter(|_| component.examinable) else {
            return;
        };
        let line = loc(
            world,
            "hand-labeler-has-label",
            &[("label", plain(&text).into())],
        );
        event.push_markup(line, 0);
    });
    world.subscribe::<Label, RefreshNameModifiers>(|world, entity, event| {
        let Some(text) = world
            .get::<Label>(entity)
            .and_then(|l| l.current_label.clone())
            .filter(|t| !t.is_empty())
        else {
            return;
        };
        event.add_modifier(
            "comp-label-format",
            0,
            vec![("label".to_owned(), LocArg::from(plain(&text)))],
        );
    });
    world.subscribe::<PaperLabel, ComponentInit>(|world, entity, _| {
        let Some(slot) = world
            .get::<PaperLabel>(entity)
            .map(|p| p.label_slot.clone())
        else {
            return;
        };
        crate::item_slots::add_item_slot(world, entity, PAPER_LABEL_SLOT, slot);
        update_paper_label_appearance(world, entity);
    });
    world.subscribe::<PaperLabel, ComponentRemove>(|world, entity, _| {
        crate::item_slots::remove_item_slot(world, entity, PAPER_LABEL_SLOT);
    });
    world.subscribe::<PaperLabel, EntInsertedIntoContainer>(|world, entity, event| {
        if *event.container == *PAPER_LABEL_SLOT {
            update_paper_label_appearance(world, entity);
        }
    });
    world.subscribe::<PaperLabel, EntRemovedFromContainer>(|world, entity, event| {
        if *event.container == *PAPER_LABEL_SLOT {
            update_paper_label_appearance(world, entity);
        }
    });
    world.subscribe::<PaperLabel, Examined>(on_paper_label_examined);
    world.subscribe::<HandLabeler, AfterInteract>(|world, labeler, event| {
        let Some(target) = event.target else {
            return;
        };
        if !event.can_reach || !allowed(world, labeler, target) {
            return;
        }
        add_label_to(world, labeler, event.user, target);
    });
    world.subscribe::<HandLabeler, GetVerbs>(on_labeler_verbs);
    world.subscribe::<HandLabeler, Examined>(|world, labeler, event| {
        if !event.is_in_details_range {
            return;
        }
        let assigned = world
            .get::<HandLabeler>(labeler)
            .map(|h| h.assigned_label.clone())
            .unwrap_or_default();
        let text = if assigned.is_empty() {
            loc(world, "hand-labeler-examine-blank", &[])
        } else {
            loc(
                world,
                "hand-labeler-examine-label-text",
                &[("label-text", plain(&assigned).into())],
            )
        };
        event.push_markup(text, 0);
    });
    world.subscribe::<HandLabeler, BoundUiOpened>(|world, labeler, _| {
        update_labeler_ui(world, labeler);
    });
    world.subscribe::<HandLabeler, BoundUiMessage<HandLabelerLabelChanged>>(
        |world, labeler, event| {
            let actor = event.actor;
            let text = event.message.label.trim().to_owned();
            let assigned = {
                let Some(mut component) = world.get_mut::<HandLabeler>(labeler) else {
                    return;
                };
                let limit = component.max_label_chars;
                component.assigned_label = text.chars().take(limit).collect();
                component.assigned_label.clone()
            };
            update_labeler_ui(world, labeler);
            let log = format!(
                "{} set {} to apply label \"{assigned}\"",
                world.entity_name(actor),
                world.entity_name(labeler)
            );
            add_admin_log(world, LogType::Action, LogImpact::Low, &log, &[], &[]);
        },
    );
}

#[cfg(test)]
mod tests;
