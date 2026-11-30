//! Факс: лист (или другое пропускаемое) вставляют в лоток — 1,88 с затягивания, слот заперт;
//! поиск других факсов по беспроводной сети устройств (пинг — ответ с именем), отправка
//! выбранному адресату с припиской отправителя, копия, печать файла; принятое и копии
//! печатаются по очереди по 2,3 с, после отправки или копии — 5 с перерыва; без питания
//! затягивание прерывается и лист выпадает, слот заперт; отвёртка — переименовать (до 20
//! знаков, имя не должно повторять известное); факс ЦК сообщает администраторам о входящих;
//! живое в лотке при «Отправить» или «Копировать» получает урон. Образец — `FaxSystem`,
//! `FaxMachineComponent`, `FaxPrintout`, `FaxableObjectComponent`, `FaxecuteComponent`,
//! `FaxecuteSystem`, `FaxUiState`, сообщения окна, `FaxPingPayload`, `FaxPongPayload`,
//! `FaxPrintPayload`, `FaxMachineVisuals` SS14 @ 2f4a2aad.
//!
//! Взломанный электромагнитом факс пингует как синдикат, отвечает на пинги синдиката и может
//! взять занятое имя.
//!
//! Нет пока: приёма кодов ядерной бомбы (`ReceiveNukeCodes`) — вместе с бомбой.

use std::collections::VecDeque;

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{
    ComponentInit, ComponentRemove, EventWorldExt, GameTime, GameWorldExt, MapInit, MetaData,
    RegistryWorldExt, Update,
};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::{
    EntInsertedIntoContainer, EntRemovedFromContainer, SpawnWorldExt, TransformWorldExt,
};
use astrocore_net::{Actor, AppearanceWorldExt, NetTarget};
use astrocore_prototypes::Prototypes;
use astrocore_ui::{BoundUiMessage, BoundUiOpened, UiWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::damage::{DamageSpecifier, DamageableWorldExt};
use crate::device_network::{DeviceNetworkPacket, address_of, address_string, send_packet};
use crate::emag::{EmagType, GotEmagged, check_flag, interaction_applies};
use crate::examine::loc;
use crate::interaction::InteractUsing;
use crate::item_slots::ItemSlot;
use crate::paper::{Paper, StampDisplayInfo};
use crate::popups::{PopupType, PopupWorldExt};
use crate::power::{ApcPowerReceiver, PowerChanged};
use crate::tools::ToolWorldExt;

/// Ключ окна (`FaxUiKey.Key`).
pub const UI_KEY: &str = "enum.FaxUiKey.Key";
/// Вид факса (`FaxMachineVisuals.VisualState`): `Normal`, `Inserting`, `Printing`.
pub const VISUAL_STATE: &str = "enum.FaxMachineVisuals.VisualState";
/// Состояние спрайта затягивания. В SS14 — сетевое поле `FaxMachineComponent.InsertingState`,
/// здесь — значение внешнего вида.
pub const INSERTING_STATE: &str = "enum.FaxMachineVisuals.InsertingState";
/// Слот листа (`PaperSlotId`).
pub const PAPER_SLOT: &str = "Paper";
/// Предел длины этикетки файла (`FaxFileMessageValidation.MaxLabelSize`).
pub const MAX_LABEL_SIZE: usize = 50;
/// Предел текста файла (`FaxFileMessageValidation.MaxContentSize`).
pub const MAX_CONTENT_SIZE: usize = 10000;
/// Предел имени факса.
const MAX_NAME: usize = 20;

fn unknown() -> String {
    "Unknown".into()
}

fn inserting() -> String {
    "inserting".into()
}

fn yes() -> bool {
    true
}

fn print_sound() -> Option<SoundSpecifier> {
    Some(SoundSpecifier::path("/Audio/Machines/printer.ogg"))
}

fn send_sound() -> Option<SoundSpecifier> {
    Some(SoundSpecifier::path(
        "/Audio/Machines/high_tech_confirm.ogg",
    ))
}

fn send_timeout() -> f32 {
    5.0
}

fn insertion_time() -> f32 {
    // На 0,02 меньше анимации — как в SS14.
    1.88
}

fn printing_time() -> f32 {
    2.3
}

fn paper() -> String {
    "Paper".into()
}

fn office_paper() -> String {
    "PaperOffice".into()
}

fn sender_info() -> String {
    "fax-machine-sender-info".into()
}

/// Лист к печати (`FaxPrintout`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FaxPrintout {
    pub name: String,
    #[serde(default)]
    pub label: Option<String>,
    pub content: String,
    #[serde(default)]
    pub prototype_id: String,
    #[serde(default)]
    pub stamp_state: Option<String>,
    #[serde(default)]
    pub stamped_by: Vec<StampDisplayInfo>,
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub sender_fax_name: Option<String>,
}

/// Факс (`FaxMachineComponent`). Времена — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FaxMachine {
    #[serde(rename = "name", default = "unknown")]
    pub fax_name: String,
    #[serde(default = "inserting")]
    pub inserting_state: String,
    #[serde(rename = "destinationAddress", default)]
    pub destination_fax_address: Option<i32>,
    #[serde(rename = "destinationName", default)]
    pub destination_fax_name: Option<String>,
    pub paper_slot: ItemSlot,
    #[serde(default = "yes")]
    pub response_pings: bool,
    #[serde(default)]
    pub notify_admins: bool,
    #[serde(default)]
    pub receive_nuke_codes: bool,
    #[serde(default = "print_sound")]
    pub print_sound: Option<SoundSpecifier>,
    #[serde(default = "send_sound")]
    pub send_sound: Option<SoundSpecifier>,
    /// Известные факсы: адрес → имя, в порядке ответа.
    #[serde(skip)]
    pub known_faxes: Vec<(i32, String)>,
    #[serde(default)]
    pub printing_queue: VecDeque<FaxPrintout>,
    #[serde(default)]
    pub send_timeout_remaining: f32,
    #[serde(default = "send_timeout")]
    pub send_timeout: f32,
    #[serde(default)]
    pub inserting_time_remaining: f32,
    #[serde(skip, default = "insertion_time")]
    pub insertion_time: f32,
    #[serde(default)]
    pub printing_time_remaining: f32,
    #[serde(skip, default = "printing_time")]
    pub printing_time: f32,
    #[serde(default = "paper")]
    pub print_paper_id: String,
    #[serde(default = "office_paper")]
    pub print_office_paper_id: String,
    #[serde(default = "yes")]
    pub add_sender_info: bool,
    #[serde(default = "sender_info")]
    pub sender_info: String,
}

impl FaxMachine {
    fn known(&self, address: i32) -> Option<&str> {
        self.known_faxes
            .iter()
            .find(|(a, _)| *a == address)
            .map(|(_, name)| name.as_str())
    }
}

/// Что можно вставить в факс и как он это затягивает (`FaxableObjectComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FaxableObject {
    #[serde(default = "inserting")]
    pub inserting_state: String,
}

/// Урон живому в лотке (`FaxecuteComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Faxecute {
    pub damage: DamageSpecifier,
}

/// Состояние окна (`FaxUiState`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FaxUiState {
    pub device_name: String,
    /// Адрес → имя.
    pub available_peers: Vec<(i32, String)>,
    pub destination_address: Option<i32>,
    pub is_paper_inserted: bool,
    pub can_send: bool,
    pub can_copy: bool,
}

/// Напечатать файл (`FaxFileMessage`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FaxFileMessage {
    pub label: Option<String>,
    pub content: String,
    pub office_paper: bool,
}

/// «Копировать» (`FaxCopyMessage`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FaxCopyMessage;

/// «Отправить» (`FaxSendMessage`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FaxSendMessage;

/// «Обновить» (`FaxRefreshMessage`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FaxRefreshMessage;

/// Выбран адресат (`FaxDestinationMessage`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FaxDestinationMessage {
    pub address: i32,
}

/// Поиск факсов (`FaxPingPayload`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FaxPingPayload {
    pub is_syndicate: bool,
}

/// Ответ на поиск (`FaxPongPayload`).
#[derive(Debug, Clone, PartialEq)]
pub struct FaxPongPayload {
    pub fax_name: String,
}

/// Лист адресату (`FaxPrintPayload`).
#[derive(Debug, Clone, PartialEq)]
pub struct FaxPrintPayload {
    pub data: FaxPrintout,
}

fn fax(world: &World, entity: Entity) -> Option<FaxMachine> {
    world.get::<FaxMachine>(entity).cloned()
}

fn paper_item(world: &World, entity: Entity) -> Option<Entity> {
    crate::item_slots::slot_item(world, entity, PAPER_SLOT)
}

fn log(world: &mut World, text: &str) {
    add_admin_log(world, LogType::Action, LogImpact::Low, text, &[], &[]);
}

/// Обрезать до `max` знаков (`text[..Math.Min(...)]`).
fn truncate(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// Время раунда как `TimeSpan.ToString()`: `чч:мм:сс`, больше суток — `д.чч:мм:сс`.
pub fn format_round_time(seconds: u64) -> String {
    let days = seconds / 86_400;
    let hours = seconds / 3600 % 24;
    let minutes = seconds / 60 % 60;
    let secs = seconds % 60;
    if days > 0 {
        format!("{days}.{hours:02}:{minutes:02}:{secs:02}")
    } else {
        format!("{hours:02}:{minutes:02}:{secs:02}")
    }
}

/// Вид факса (`UpdateAppearance`).
fn update_appearance(world: &mut World, entity: Entity) {
    let faxable = paper_item(world, entity)
        .and_then(|item| world.get::<FaxableObject>(item))
        .map(|f| f.inserting_state.clone());
    {
        let Some(mut component) = world.get_mut::<FaxMachine>(entity) else {
            return;
        };
        if let Some(state) = faxable {
            component.inserting_state = state;
        }
    }
    let Some(component) = fax(world, entity) else {
        return;
    };
    world.set_appearance(entity, INSERTING_STATE, component.inserting_state.as_str());
    let state = if component.inserting_time_remaining > 0.0 {
        "Inserting"
    } else if component.printing_time_remaining > 0.0 {
        "Printing"
    } else {
        "Normal"
    };
    world.set_appearance(entity, VISUAL_STATE, state);
}

/// Состояние окна (`UpdateUserInterface`).
pub fn update_ui(world: &mut World, entity: Entity) {
    let Some(component) = fax(world, entity) else {
        return;
    };
    let inserted = paper_item(world, entity).is_some();
    let can_copy = inserted
        && component.send_timeout_remaining <= 0.0
        && component.inserting_time_remaining <= 0.0;
    let state = FaxUiState {
        device_name: component.fax_name.clone(),
        available_peers: component.known_faxes.clone(),
        destination_address: component.destination_fax_address,
        is_paper_inserted: inserted,
        can_send: can_copy && component.destination_fax_address.is_some(),
        can_copy,
    };
    world.set_ui_state(entity, UI_KEY, &state);
}

/// Задать адресата, не проверяя, что он есть (`SetDestination`).
pub fn set_destination(world: &mut World, entity: Entity, address: i32) {
    {
        let Some(mut component) = world.get_mut::<FaxMachine>(entity) else {
            return;
        };
        // В SS14 неизвестный адрес бросает исключение; здесь имя просто не меняется.
        let Some(name) = component.known(address).map(str::to_owned) else {
            return;
        };
        component.destination_fax_address = Some(address);
        component.destination_fax_name = Some(name);
    }
    update_ui(world, entity);
}

/// Забыть известные факсы и спросить сеть заново (`Refresh`).
pub fn refresh(world: &mut World, entity: Entity) {
    {
        let Some(mut component) = world.get_mut::<FaxMachine>(entity) else {
            return;
        };
        component.destination_fax_address = None;
        component.known_faxes.clear();
    }
    let payload = FaxPingPayload {
        is_syndicate: check_flag(world, entity, EmagType::INTERACTION),
    };
    send_packet(world, entity, None, payload, None, None);
}

/// Напечатать файл (`PrintFile`). Перерыв не проверяется — как в SS14.
pub fn print_file(world: &mut World, entity: Entity, actor: Entity, message: &FaxFileMessage) {
    let Some(component) = fax(world, entity) else {
        return;
    };
    let prototype = if message.office_paper {
        component.print_office_paper_id.clone()
    } else {
        component.print_paper_id.clone()
    };
    let name = loc(world, "fax-machine-printed-paper-name", &[]);
    let printout = FaxPrintout {
        name: name.clone(),
        label: message.label.clone(),
        content: message.content.clone(),
        prototype_id: prototype,
        ..FaxPrintout::default()
    };
    if let Some(mut stored) = world.get_mut::<FaxMachine>(entity) {
        stored.printing_queue.push_back(printout);
        stored.send_timeout_remaining += stored.send_timeout;
    }
    update_ui(world, entity);
    let with_label = match &message.label {
        Some(label) => format!("{name} ({label})"),
        None => name,
    };
    let text = format!(
        "{} added print job to \"{}\" {} of {with_label}: {}",
        world.entity_name(actor),
        component.fax_name,
        world.entity_name(entity),
        message.content
    );
    log(world, &text);
}

/// Лист из лотка как распечатка: имя без приписок, этикетка, печати, запрет правки.
fn printout_of(
    world: &World,
    item: Entity,
    content: String,
    prototype: String,
    sender: Option<String>,
) -> Option<FaxPrintout> {
    let paper = world.get::<Paper>(item)?;
    Some(FaxPrintout {
        name: crate::name_modifier::base_name(world, item),
        label: world
            .get::<crate::labels::Label>(item)
            .and_then(|l| l.current_label.clone()),
        content,
        prototype_id: prototype,
        stamp_state: paper.stamp_state.clone(),
        stamped_by: paper.stamped_by.clone(),
        locked: paper.editing_disabled,
        sender_fax_name: sender,
    })
}

fn prototype_of(world: &World, entity: Entity) -> Option<String> {
    world
        .get::<MetaData>(entity)
        .and_then(|m| m.prototype.as_deref().map(str::to_owned))
}

/// Копия листа из лотка (`Copy`). Перерыв общий с отправкой.
pub fn copy(world: &mut World, entity: Entity, actor: Entity) {
    let Some(component) = fax(world, entity) else {
        return;
    };
    if component.send_timeout_remaining > 0.0 {
        return;
    }
    let Some(item) = paper_item(world, entity) else {
        return;
    };
    let Some(content) = world.get::<Paper>(item).map(|p| p.content.clone()) else {
        return;
    };
    let prototype = prototype_of(world, item).unwrap_or(component.print_paper_id.clone());
    let Some(printout) = printout_of(world, item, content, prototype, None) else {
        return;
    };
    let text = format!(
        "{} added copy job to \"{}\" {} of {}: {}",
        world.entity_name(actor),
        component.fax_name,
        world.entity_name(entity),
        world.entity_name(item),
        printout.content
    );
    if let Some(mut stored) = world.get_mut::<FaxMachine>(entity) {
        stored.printing_queue.push_back(printout);
        stored.send_timeout_remaining += stored.send_timeout;
    }
    // Звук отправки не играет — мешал бы звуку печати.
    update_ui(world, entity);
    log(world, &text);
}

/// Отправить лист выбранному факсу (`Send`).
pub fn send(world: &mut World, entity: Entity, actor: Entity) {
    let Some(component) = fax(world, entity) else {
        return;
    };
    if component.send_timeout_remaining > 0.0 {
        return;
    }
    let Some(item) = paper_item(world, entity) else {
        return;
    };
    let Some(destination) = component.destination_fax_address else {
        return;
    };
    let Some(fax_name) = component.known(destination).map(str::to_owned) else {
        return;
    };
    let Some(original) = world.get::<Paper>(item).map(|p| p.content.clone()) else {
        return;
    };
    let Some(prototype) = prototype_of(world, item) else {
        return;
    };
    let mut content = original.clone();
    if component.add_sender_info {
        let mut address = address_of(world, entity);
        if address.is_empty() {
            address = loc(world, "device-address-unknown", &[]);
        }
        let time = format_round_time(crate::game_ticker::round_duration(world).as_secs());
        let recipient = component
            .destination_fax_name
            .clone()
            .unwrap_or_else(|| loc(world, "fax-machine-popup-source-unknown", &[]));
        content.push('\n');
        content += &loc(
            world,
            &component.sender_info,
            &[
                ("sender_name", LocArg::from(component.fax_name.clone())),
                ("sender_addr", LocArg::from(address)),
                ("recipient_name", LocArg::from(recipient)),
                ("recipient_addr", LocArg::from(address_string(destination))),
                ("time", LocArg::from(time)),
            ],
        );
    }
    let Some(printout) = printout_of(
        world,
        item,
        content,
        prototype,
        Some(component.fax_name.clone()),
    ) else {
        return;
    };
    send_packet(
        world,
        entity,
        Some(destination),
        FaxPrintPayload { data: printout },
        None,
        None,
    );
    let text = format!(
        "{} sent fax from \"{}\" {} to \"{fax_name}\" ({}) of {}: {original}",
        world.entity_name(actor),
        component.fax_name,
        world.entity_name(entity),
        address_string(destination),
        world.entity_name(item),
    );
    log(world, &text);
    if let Some(mut stored) = world.get_mut::<FaxMachine>(entity) {
        stored.send_timeout_remaining += stored.send_timeout;
    }
    if let Some(sound) = &component.send_sound {
        world.play_entity(sound, entity, None);
    }
    update_ui(world, entity);
}

/// Принять лист в очередь печати (`Receive`).
pub fn receive(world: &mut World, entity: Entity, printout: FaxPrintout) {
    let Some(component) = fax(world, entity) else {
        return;
    };
    let fax_name = printout
        .sender_fax_name
        .clone()
        .unwrap_or_else(|| loc(world, "fax-machine-popup-source-unknown", &[]));
    let text = loc(
        world,
        "fax-machine-popup-received",
        &[("from", LocArg::from(fax_name.clone()))],
    );
    world.popup_entity(&text, entity, PopupType::Small);
    world.set_appearance(entity, VISUAL_STATE, "Printing");
    if component.notify_admins {
        notify_admins(world, &fax_name);
    }
    if let Some(mut stored) = world.get_mut::<FaxMachine>(entity) {
        stored.printing_queue.push_back(printout);
    }
}

/// Сообщить администраторам о входящем (`NotifyAdmins`).
fn notify_admins(world: &mut World, fax_name: &str) {
    let text = loc(
        world,
        "fax-machine-chat-notify",
        &[("fax", LocArg::from(fax_name.to_owned()))],
    );
    crate::chat::send_admin_announcement(world, &text);
    let mut sound = SoundSpecifier::path("/Audio/Machines/high_tech_confirm.ogg");
    let mut params = sound.params();
    params.volume += -8.0;
    sound = sound.with_params(params);
    for admin in crate::admin_manager::active_admins(world) {
        world.play_global(&sound, NetTarget::Session(admin));
    }
}

/// Напечатать следующий из очереди (`SpawnPaperFromQueue`).
fn spawn_paper_from_queue(world: &mut World, entity: Entity) {
    let Some(printout) = world
        .get_mut::<FaxMachine>(entity)
        .and_then(|mut c| c.printing_queue.pop_front())
    else {
        return;
    };
    let Some(component) = fax(world, entity) else {
        return;
    };
    let known = world
        .get_resource::<Prototypes>()
        .is_some_and(|p| p.entity(&printout.prototype_id).is_some());
    let prototype = if known {
        printout.prototype_id.clone()
    } else {
        component.print_paper_id.clone()
    };
    let Some(at) = world.coordinates(entity) else {
        return;
    };
    let Ok(printed) = world.spawn_attached(&prototype, at) else {
        return;
    };
    if world.get::<Paper>(printed).is_some() {
        crate::paper::set_content(world, printed, &printout.content);
        if let Some(state) = &printout.stamp_state {
            for stamp in &printout.stamped_by {
                crate::paper::try_stamp(world, printed, stamp.clone(), state);
            }
        }
        if let Some(mut paper) = world.get_mut::<Paper>(printed) {
            paper.editing_disabled = printout.locked;
        }
    }
    if let Some(mut meta) = world.get_mut::<MetaData>(printed) {
        meta.name = Some(printout.name.clone());
    }
    if let Some(label) = &printout.label {
        crate::labels::label(world, printed, Some(label));
    }
    let text = format!(
        "\"{}\" {} printed {}: {}",
        component.fax_name,
        world.entity_name(entity),
        world.entity_name(printed),
        printout.content
    );
    log(world, &text);
}

/// Живое в лотке получает урон (`FaxecuteSystem.Faxecute`).
pub fn faxecute(world: &mut World, entity: Entity) {
    let Some(item) = paper_item(world, entity) else {
        return;
    };
    let Some(damage) = world.get::<Faxecute>(entity).map(|f| f.damage.clone()) else {
        return;
    };
    world.change_damage(item, &damage, false, true, None);
    let target = LocArg::from(world.entity_arg(entity));
    let text = loc(world, "fax-machine-popup-error", &[("target", target)]);
    world.popup_entity(&text, entity, PopupType::LargeCaution);
}

fn has_mob_in_tray(world: &World, entity: Entity) -> bool {
    paper_item(world, entity)
        .is_some_and(|item| world.get::<crate::mobs::MobStateComponent>(item).is_some())
}

/// Переименовать отвёрткой (`OnInteractUsing`).
fn on_interact_using(world: &mut World, entity: Entity, event: &mut InteractUsing) {
    if event.handled {
        return;
    }
    let Some(session) = world.get::<Actor>(event.user).map(|a| a.session) else {
        return;
    };
    // Отвёртка: импульс уже занят связыванием устройств.
    if !world.has_quality(event.used, "Screwing") {
        return;
    }
    let user = event.user;
    let title = loc(world, "fax-machine-dialog-rename", &[]);
    let prompt = loc(world, "fax-machine-dialog-field-name", &[]);
    crate::quick_dialog::open_text_dialog(world, session, &title, &prompt, move |world, name| {
        rename(world, entity, user, name);
    });
    event.handled = true;
}

/// Новое имя из диалога.
pub fn rename(world: &mut World, entity: Entity, user: Entity, name: String) {
    let Some(component) = fax(world, entity) else {
        return;
    };
    if component.fax_name == name {
        return;
    }
    if name.chars().count() > MAX_NAME {
        let text = loc(world, "fax-machine-popup-name-long", &[]);
        world.popup_entity(&text, entity, PopupType::Small);
        return;
    }
    // Взломанному можно взять занятое имя.
    if component
        .known_faxes
        .iter()
        .any(|(_, known)| *known == name)
        && !check_flag(world, entity, EmagType::INTERACTION)
    {
        let text = loc(world, "fax-machine-popup-name-exist", &[]);
        world.popup_entity(&text, entity, PopupType::Small);
        return;
    }
    let text = format!(
        "{} renamed {} from \"{}\" to \"{name}\"",
        world.entity_name(user),
        world.entity_name(entity),
        component.fax_name
    );
    log(world, &text);
    if let Some(mut stored) = world.get_mut::<FaxMachine>(entity) {
        stored.fax_name = name;
    }
    let text = loc(world, "fax-machine-popup-name-set", &[]);
    world.popup_entity(&text, entity, PopupType::Small);
    update_ui(world, entity);
}

fn on_slot_changed(world: &mut World, entity: Entity, container: &str) {
    if container != PAPER_SLOT {
        return;
    }
    if paper_item(world, entity).is_some() {
        if let Some(mut component) = world.get_mut::<FaxMachine>(entity) {
            component.inserting_time_remaining = component.insertion_time;
        }
        crate::item_slots::set_lock(world, entity, PAPER_SLOT, true);
    }
    update_ui(world, entity);
}

/// Пропало или вернулось питание (`OnPowerChanged`).
fn on_power_changed(world: &mut World, entity: Entity, powered: bool) {
    let Some(component) = fax(world, entity) else {
        return;
    };
    let insert_interrupted = !powered && component.inserting_time_remaining > 0.0;
    let print_interrupted = !powered && component.printing_time_remaining > 0.0;
    if insert_interrupted {
        if let Some(mut stored) = world.get_mut::<FaxMachine>(entity) {
            stored.inserting_time_remaining = 0.0;
        }
        // Затянуть не успел — лист выпадает.
        crate::item_slots::set_lock(world, entity, PAPER_SLOT, false);
        crate::item_slots::try_eject_to_hands(world, entity, PAPER_SLOT, None);
    }
    if print_interrupted && let Some(mut stored) = world.get_mut::<FaxMachine>(entity) {
        stored.printing_time_remaining = 0.0;
    }
    if insert_interrupted || print_interrupted {
        update_appearance(world, entity);
    }
    crate::item_slots::set_lock(world, entity, PAPER_SLOT, !powered);
}

/// Печать, затягивание и перерыв (`Update`): только с питанием.
fn update(world: &mut World) {
    let dt = world.resource::<GameTime>().frame_time();
    let faxes: Vec<Entity> = world
        .query_filtered::<Entity, (
            bevy_ecs::query::With<FaxMachine>,
            bevy_ecs::query::With<ApcPowerReceiver>,
        )>()
        .iter(world)
        .collect();
    for entity in faxes {
        if !crate::power::is_powered(world, entity) {
            continue;
        }
        process_printing(world, entity, dt);
        process_inserting(world, entity, dt);
        process_send_timeout(world, entity, dt);
    }
}

fn process_printing(world: &mut World, entity: Entity, dt: f32) {
    let Some(component) = fax(world, entity) else {
        return;
    };
    if component.printing_time_remaining > 0.0 {
        let remaining = component.printing_time_remaining - dt;
        if let Some(mut stored) = world.get_mut::<FaxMachine>(entity) {
            stored.printing_time_remaining = remaining;
        }
        update_appearance(world, entity);
        if remaining <= 0.0 {
            spawn_paper_from_queue(world, entity);
            update_ui(world, entity);
        }
        return;
    }
    if !component.printing_queue.is_empty() {
        if let Some(mut stored) = world.get_mut::<FaxMachine>(entity) {
            stored.printing_time_remaining = stored.printing_time;
        }
        if let Some(sound) = &component.print_sound {
            world.play_entity(sound, entity, None);
        }
    }
}

fn process_inserting(world: &mut World, entity: Entity, dt: f32) {
    let remaining = {
        let Some(mut component) = world.get_mut::<FaxMachine>(entity) else {
            return;
        };
        if component.inserting_time_remaining <= 0.0 {
            return;
        }
        component.inserting_time_remaining -= dt;
        component.inserting_time_remaining
    };
    update_appearance(world, entity);
    if remaining <= 0.0 {
        crate::item_slots::set_lock(world, entity, PAPER_SLOT, false);
        update_ui(world, entity);
    }
}

fn process_send_timeout(world: &mut World, entity: Entity, dt: f32) {
    let ended = {
        let Some(mut component) = world.get_mut::<FaxMachine>(entity) else {
            return;
        };
        if component.send_timeout_remaining <= 0.0 {
            return;
        }
        component.send_timeout_remaining -= dt;
        component.send_timeout_remaining <= 0.0
    };
    if ended {
        update_ui(world, entity);
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<FaxMachine>();
    world.register_data_component::<FaxableObject>();
    world.register_data_component::<Faxecute>();
    world.register_ui_message::<FaxFileMessage>();
    world.register_ui_message::<FaxCopyMessage>();
    world.register_ui_message::<FaxSendMessage>();
    world.register_ui_message::<FaxRefreshMessage>();
    world.register_ui_message::<FaxDestinationMessage>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<FaxMachine, ComponentInit>(|world, entity, _| {
        let Some(slot) = world
            .get::<FaxMachine>(entity)
            .map(|f| f.paper_slot.clone())
        else {
            return;
        };
        crate::item_slots::add_item_slot(world, entity, PAPER_SLOT, slot);
        update_appearance(world, entity);
    });
    world.subscribe::<FaxMachine, ComponentRemove>(|world, entity, _| {
        crate::item_slots::remove_item_slot(world, entity, PAPER_SLOT);
    });
    // Все факсы карты узнают друг друга, чтобы новый не взял занятое имя.
    world.subscribe::<FaxMachine, MapInit>(|world, entity, _| refresh(world, entity));
    world.subscribe::<FaxMachine, EntInsertedIntoContainer>(|world, entity, event| {
        on_slot_changed(world, entity, &event.container);
    });
    world.subscribe::<FaxMachine, EntRemovedFromContainer>(|world, entity, event| {
        on_slot_changed(world, entity, &event.container);
    });
    world.subscribe::<FaxMachine, PowerChanged>(|world, entity, event| {
        on_power_changed(world, entity, event.powered);
    });
    world.subscribe::<FaxMachine, InteractUsing>(on_interact_using);
    world.subscribe::<FaxMachine, GotEmagged>(|world, entity, event| {
        if interaction_applies(world, entity, event) {
            event.handled = true;
        }
    });
    world.subscribe::<FaxMachine, DeviceNetworkPacket<FaxPingPayload>>(|world, entity, packet| {
        // Взломанный отвечает на пинг синдиката, даже если ответы выключены.
        let for_syndie =
            check_flag(world, entity, EmagType::INTERACTION) && packet.data.is_syndicate;
        if !for_syndie
            && !world
                .get::<FaxMachine>(entity)
                .is_some_and(|f| f.response_pings)
        {
            return;
        }
        let pong = FaxPongPayload {
            fax_name: world.get::<FaxMachine>(entity).unwrap().fax_name.clone(),
        };
        send_packet(world, entity, Some(packet.sender_address), pong, None, None);
    });
    world.subscribe::<FaxMachine, DeviceNetworkPacket<FaxPongPayload>>(|world, entity, packet| {
        {
            let Some(mut component) = world.get_mut::<FaxMachine>(entity) else {
                return;
            };
            let name = packet.data.fax_name.clone();
            match component
                .known_faxes
                .iter_mut()
                .find(|(a, _)| *a == packet.sender_address)
            {
                Some(known) => known.1 = name,
                None => component.known_faxes.push((packet.sender_address, name)),
            }
        }
        update_ui(world, entity);
    });
    world.subscribe::<FaxMachine, DeviceNetworkPacket<FaxPrintPayload>>(|world, entity, packet| {
        receive(world, entity, packet.data.data.clone());
    });
    world.subscribe::<FaxMachine, BoundUiOpened>(|world, entity, _| update_ui(world, entity));
    world.subscribe::<FaxMachine, BoundUiMessage<FaxFileMessage>>(|world, entity, event| {
        let message = FaxFileMessage {
            label: event
                .message
                .label
                .as_deref()
                .map(|l| truncate(l, MAX_LABEL_SIZE)),
            content: truncate(&event.message.content, MAX_CONTENT_SIZE),
            office_paper: event.message.office_paper,
        };
        print_file(world, entity, event.actor, &message);
    });
    world.subscribe::<FaxMachine, BoundUiMessage<FaxCopyMessage>>(|world, entity, event| {
        if has_mob_in_tray(world, entity) {
            faxecute(world, entity);
        } else {
            copy(world, entity, event.actor);
        }
    });
    world.subscribe::<FaxMachine, BoundUiMessage<FaxSendMessage>>(|world, entity, event| {
        if has_mob_in_tray(world, entity) {
            faxecute(world, entity);
        } else {
            send(world, entity, event.actor);
        }
    });
    world.subscribe::<FaxMachine, BoundUiMessage<FaxRefreshMessage>>(|world, entity, _| {
        refresh(world, entity);
    });
    world.subscribe::<FaxMachine, BoundUiMessage<FaxDestinationMessage>>(|world, entity, event| {
        set_destination(world, entity, event.message.address);
    });
    world.add_game_systems(Update, update);
}

#[cfg(test)]
mod tests;
