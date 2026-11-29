//! Админ-факс: команда `faxui` (право `FUN`) открывает окно со списком всех факсов (имя и
//! адрес); администратор пишет название листа, подпись печати, текст, выбирает печать, её
//! цвет и запрет правки — лист печатается на выбранном факсе как входящий от неизвестного.
//! Образец — `AdminFaxEui` (сервера и клиента), `AdminFaxEuiState`, `AdminFaxEntry`,
//! `AdminFaxEuiMsg`, `FaxUiCommand` SS14 @ 2f4a2aad.
//!
//! Нет пока: «Следовать» за факсом призраком — вместе со следованием (`FollowerSystem`).

use std::collections::HashSet;

use astrocore_console::{ConsoleCommand, ConsoleShell, ConsoleWorldExt};
use astrocore_ecs::EventWorldExt;
use astrocore_math::Color;
use astrocore_net::{NetEntities, NetEntity, NetEventWorldExt, NetTarget, PlayerDisconnected};
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::device_network::{DeviceNetwork, address_of};
use crate::fax::{FaxMachine, FaxPrintout};
use crate::paper::StampDisplayInfo;

/// Факс в списке (`AdminFaxEntry`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AdminFaxEntry {
    pub uid: NetEntity,
    pub name: String,
    pub address: String,
}

/// Сообщения окна (`AdminFaxEuiState`, `AdminFaxEuiMsg`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum AdminFaxMessage {
    /// Сервер: факсы при открытии.
    State { entries: Vec<AdminFaxEntry> },
    /// Клиент: следовать за факсом.
    Follow { target_fax: NetEntity },
    /// Клиент: напечатать лист на факсе.
    Send {
        target: NetEntity,
        letter: AdminFaxLetter,
    },
    /// Клиент: окно закрыто.
    Close,
}

/// Лист от администратора (`AdminFaxEuiMsg.Send` без адресата).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AdminFaxLetter {
    pub title: String,
    pub from: String,
    pub content: String,
    pub stamp_state: String,
    pub stamp_color: Color,
    pub locked: bool,
}

/// Сессии с открытым окном. Ресурс сервера.
#[derive(Resource, Debug, Default)]
pub struct AdminFaxWindows(pub HashSet<Entity>);

/// Все факсы с сетью устройств (`GetNewState`).
pub fn entries(world: &mut World) -> Vec<AdminFaxEntry> {
    let faxes: Vec<(Entity, String, NetEntity)> = world
        .query::<(Entity, &FaxMachine, &DeviceNetwork, &NetEntity)>()
        .iter(world)
        .map(|(entity, fax, _, net)| (entity, fax.fax_name.clone(), *net))
        .collect();
    faxes
        .into_iter()
        .map(|(entity, name, uid)| AdminFaxEntry {
            uid,
            name,
            address: address_of(world, entity),
        })
        .collect()
}

/// Открыть окно (`FaxUiCommand`, `Opened`).
pub fn open(world: &mut World, session: Entity) {
    world
        .get_resource_or_insert_with(AdminFaxWindows::default)
        .0
        .insert(session);
    let entries = entries(world);
    world.send_net_event(
        NetTarget::Session(session),
        &AdminFaxMessage::State { entries },
    );
}

/// Лист от администратора (`AdminFaxEuiMsg.Send`): подпись — одна печать нужного цвета.
pub fn send(world: &mut World, fax: Entity, letter: &AdminFaxLetter) {
    let printout = FaxPrintout {
        name: letter.title.clone(),
        label: None,
        content: letter.content.clone(),
        prototype_id: String::new(),
        stamp_state: Some(letter.stamp_state.clone()),
        stamped_by: vec![StampDisplayInfo {
            stamped_name: letter.from.clone(),
            stamped_color: letter.stamp_color,
        }],
        locked: letter.locked,
        sender_fax_name: None,
    };
    crate::fax::receive(world, fax, printout);
}

/// Сообщение окна от клиента (`HandleMessage`).
pub fn handle_message(world: &mut World, session: Entity, message: &AdminFaxMessage) {
    let open = world
        .get_resource::<AdminFaxWindows>()
        .is_some_and(|w| w.0.contains(&session));
    if !open {
        return;
    }
    match message {
        AdminFaxMessage::Close => {
            world.resource_mut::<AdminFaxWindows>().0.remove(&session);
        }
        // Следования пока нет.
        AdminFaxMessage::Follow { .. } | AdminFaxMessage::State { .. } => {}
        AdminFaxMessage::Send { target, letter } => {
            let Some(fax) = world
                .get_resource::<NetEntities>()
                .and_then(|n| n.entity(*target))
            else {
                return;
            };
            if world.get::<FaxMachine>(fax).is_none() {
                return;
            }
            send(world, fax, letter);
        }
    }
}

/// Окно админ-факса на клиенте.
#[derive(Resource, Debug, Clone)]
pub struct AdminFaxWindow {
    pub open: bool,
    pub entries: Vec<AdminFaxEntry>,
    pub selected_fax: Option<usize>,
    pub title: String,
    pub from: String,
    pub content: String,
    /// Печати — состояния `paper_stamp-*` набора канцелярии.
    pub stamps: Vec<String>,
    pub selected_stamp: Option<usize>,
    /// Цвет печати текстом `#RRGGBB`.
    pub color: String,
    pub locked: bool,
    pub focus: Option<AdminFaxField>,
    pub version: u64,
}

impl Default for AdminFaxWindow {
    fn default() -> Self {
        Self {
            open: false,
            entries: Vec::new(),
            selected_fax: None,
            title: String::new(),
            from: String::new(),
            content: String::new(),
            stamps: Vec::new(),
            selected_stamp: None,
            // Цвет по умолчанию окна SS14.
            color: "#BB3232".into(),
            locked: false,
            focus: None,
            version: 0,
        }
    }
}

/// Поле ввода окна.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdminFaxField {
    Title,
    From,
    Content,
    Color,
}

impl AdminFaxWindow {
    pub fn field_mut(&mut self, field: AdminFaxField) -> &mut String {
        match field {
            AdminFaxField::Title => &mut self.title,
            AdminFaxField::From => &mut self.from,
            AdminFaxField::Content => &mut self.content,
            AdminFaxField::Color => &mut self.color,
        }
    }

    /// Готовое к отправке (`SendMessage`): факс и печать выбраны, название и текст не пусты.
    pub fn send_message(&self) -> Option<AdminFaxMessage> {
        let target = self.entries.get(self.selected_fax?)?.uid;
        let stamp_state = self.stamps.get(self.selected_stamp?)?.clone();
        if self.title.is_empty() || self.content.is_empty() {
            return None;
        }
        let stamp_color = Color::from_hex(self.color.trim()).unwrap_or(Color::rgba(
            0xBB as f32 / 255.0,
            0x32 as f32 / 255.0,
            0x32 as f32 / 255.0,
            1.0,
        ));
        Some(AdminFaxMessage::Send {
            target,
            letter: AdminFaxLetter {
                title: self.title.clone(),
                from: self.from.clone(),
                content: self.content.clone(),
                stamp_state,
                stamp_color,
                locked: self.locked,
            },
        })
    }
}

/// Набор с печатями (`StampsRsiPath`).
pub const STAMPS_RSI: &str = "/Textures/Objects/Misc/bureaucracy.rsi";

fn stamps(world: &World) -> Vec<String> {
    world
        .get_resource::<astrocore_resources::Resources>()
        .and_then(|r| r.rsi_meta(STAMPS_RSI).ok())
        .map(|meta| {
            meta.states
                .iter()
                .map(|s| s.name.clone())
                .filter(|name| name.starts_with("paper_stamp-"))
                .collect()
        })
        .unwrap_or_default()
}

/// Клиент: пришло состояние — окно открывается (`HandleState`, `Opened`).
pub fn receive_message(world: &mut World, message: &AdminFaxMessage) {
    let AdminFaxMessage::State { entries } = message else {
        return;
    };
    let stamps = stamps(world);
    let mut window = world.get_resource_or_insert_with(AdminFaxWindow::default);
    window.open = true;
    // Первые пункты выбраны, как в выпадающем списке.
    window.selected_fax = (!entries.is_empty()).then_some(0);
    window.entries = entries.clone();
    window.selected_stamp = (!stamps.is_empty()).then_some(0);
    window.stamps = stamps;
    window.version += 1;
}

/// Клиент: закрыть окно.
pub fn close(world: &mut World) {
    let mut window = world.get_resource_or_insert_with(AdminFaxWindow::default);
    window.open = false;
    window.focus = None;
    window.version += 1;
    world.send_net_event_to_server(&AdminFaxMessage::Close);
}

fn faxui_command(world: &mut World, shell: &mut ConsoleShell, _args: &[String]) {
    let Some(session) = shell.player else {
        shell.write_error("Команда только для игрока.");
        return;
    };
    open(world, session);
}

pub fn install(world: &mut World, side: Side) {
    world.register_net_event::<AdminFaxMessage>();
    if !side.is_server() {
        world.init_resource::<AdminFaxWindow>();
        world.subscribe_net_event::<AdminFaxMessage>(|world, event| {
            let message = event.event.clone();
            receive_message(world, &message);
        });
        return;
    }
    world.init_resource::<AdminFaxWindows>();
    world.register_command(ConsoleCommand {
        name: "faxui",
        description: "Открыть админ-факс.",
        help: "faxui",
        execute: faxui_command,
        complete: None,
    });
    world.subscribe_net_event::<AdminFaxMessage>(|world, event| {
        let Some(session) = event.session else {
            return;
        };
        let message = event.event.clone();
        handle_message(world, session, &message);
    });
    world.subscribe_broadcast::<PlayerDisconnected>(|world, event| {
        let session = event.session;
        world.resource_mut::<AdminFaxWindows>().0.remove(&session);
    });
}

#[cfg(test)]
mod tests;
