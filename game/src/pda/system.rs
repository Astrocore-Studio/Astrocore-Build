//! КПК на сервере: владелец (имя с карты или персонажа), станция и уровень тревоги,
//! состояние окна, кнопки окна (звонок, аплинк, замок аплинка). Образец — `SharedPdaSystem`,
//! `PdaSystem` сервера, `PdaUpdateState`, `PdaMessagesUi` SS14 @ 2f4a2aad.
//!
//! Как в SS14: при вставке карты имя владельца берётся с карты; данные станции
//! обновляются при каждом обновлении окна; кнопка аплинка снова проверяет, что он
//! открыт; закрыть аплинк — сбросить удалённый магазин и закрыть его окно.
//! Состояние окна — с программами загрузчика (без загрузчика окна нет), обёрнутое в
//! состояние хозяина загрузчика (ADR-0025); уведомление программы — звонок и строка в чат
//! держащему КПК. Нет пока: фонарика, инструмента, переименования владельца,
//! ИИ-ассистента (`PaiSlot`), вида вставленной карты.

use astrocore_ecs::{EventWorldExt, LifeStage, MetaData};
use astrocore_loc::EntityNameWorldExt;
use astrocore_map::{ContainerWorldExt, EntInsertedIntoContainer, EntRemovedFromContainer};
use astrocore_ui::{BoundUiMessage, BoundUiOpened, UiWorldExt};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use super::ringer::{RingerUplink, lock_uplink, toggle_ringer_ui};
use crate::access::{IdCard, PDA_ID_SLOT, PDA_PEN_SLOT, Pda};
use crate::alert_level::{AlertLevel, AlertLevelChanged, alert_level_prototype};
use crate::cartridge_loader::{
    CartridgeLoader, CartridgeLoaderNotificationSent, CartridgeLoaderUiChanged,
    CartridgeLoaderUiState, LoaderUiState, loader_ui_state,
};
use crate::store::{RemoteStore, get_store};

/// Ключ окна КПК (`PdaUiKey.Key`).
pub const PDA_UI_KEY: &str = "enum.PdaUiKey.Key";

/// Владелец и карта в окне (`PdaIdInfoText`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PdaIdInfoText {
    pub actual_owner_name: Option<String>,
    pub id_owner: Option<String>,
    pub job_title: Option<String>,
    pub station_alert_level: Option<String>,
    pub station_alert_color: Option<String>,
}

/// Состояние окна КПК (`PdaUpdateState`): программы — как у загрузчика
/// (`CartridgeLoaderUiState`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PdaUpdateState {
    pub loader: CartridgeLoaderUiState,
    pub flashlight_enabled: bool,
    pub has_pen: bool,
    pub has_pai: bool,
    pub pda_owner_info: PdaIdInfoText,
    pub station_name: Option<String>,
    pub has_uplink: bool,
    pub can_play_music: bool,
    pub address: Option<String>,
}

/// Обновить окно (`PdaRequestUpdateInterfaceMessage`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct PdaRequestUpdateInterfaceMessage;
/// Фонарик (`PdaToggleFlashlightMessage`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct PdaToggleFlashlightMessage;
/// Окно звонка (`PdaShowRingtoneMessage`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct PdaShowRingtoneMessage;
/// Окно аплинка (`PdaShowUplinkMessage`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct PdaShowUplinkMessage;
/// Закрыть аплинк (`PdaLockUplinkMessage`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct PdaLockUplinkMessage;
/// Инструмент (`PdaShowMusicMessage`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct PdaShowMusicMessage;

/// Задать владельца (`SetOwner`).
pub fn set_owner(world: &mut World, pda: Entity, owner: Entity, name: &str) {
    if let Some(mut comp) = world.get_mut::<Pda>(pda) {
        comp.owner_name = Some(name.to_owned());
        comp.pda_owner = Some(owner);
    }
    update_pda_ui(world, pda);
}

/// Открытый магазин КПК (`TryGetUnlockedStore`).
pub fn unlocked_store(world: &mut World, pda: Entity) -> Option<Entity> {
    if !world.get::<RingerUplink>(pda).is_some_and(|u| u.unlocked) {
        return None;
    }
    get_store(world, pda)
}

/// Станция и уровень тревоги (`UpdateStationName`, `UpdateAlertLevel`).
fn update_station(world: &mut World, pda: Entity) {
    let station = crate::stations::owning_station(world, pda);
    let name = station.map(|s| world.entity_name(s));
    let level = station
        .and_then(|s| world.get::<AlertLevel>(s))
        .map(|a| a.current_alert_level.clone());
    let color = level
        .as_deref()
        .and_then(|l| alert_level_prototype(world, l))
        .map(|p| p.color.to_hex());
    let Some(mut comp) = world.get_mut::<Pda>(pda) else {
        return;
    };
    comp.station_name = name;
    if let Some(level) = level {
        comp.station_alert_level = Some(level);
        if color.is_some() {
            comp.station_alert_color = color;
        }
    }
}

/// Состояние окна КПК (`UpdatePdaUi`): без загрузчика программ состояния нет.
pub fn pda_state(world: &mut World, pda: Entity) -> Option<PdaUpdateState> {
    world.get::<Pda>(pda)?;
    let has_uplink = unlocked_store(world, pda).is_some();
    update_station(world, pda);
    world.get::<CartridgeLoader>(pda)?;
    let loader = loader_ui_state(world, pda);
    let comp = world.get::<Pda>(pda)?.clone();
    let id = comp
        .contained_id
        .and_then(|c| world.get::<IdCard>(c))
        .cloned();
    let address = world
        .get::<crate::device_network::DeviceNetwork>(pda)
        .map(|_| crate::device_network::address_of(world, pda));
    Some(PdaUpdateState {
        loader,
        flashlight_enabled: comp.flashlight_on,
        has_pen: crate::item_slots::slot_item(world, pda, PDA_PEN_SLOT).is_some(),
        has_pai: false,
        pda_owner_info: PdaIdInfoText {
            actual_owner_name: comp.owner_name,
            id_owner: id.as_ref().and_then(|i| i.full_name.clone()),
            job_title: id.as_ref().and_then(|i| i.job_title.clone()),
            station_alert_level: comp.station_alert_level,
            station_alert_color: comp.station_alert_color,
        },
        station_name: comp.station_name,
        has_uplink,
        can_play_music: false,
        address,
    })
}

/// Обновить окно КПК (`UpdatePdaUi`).
pub fn update_pda_ui(world: &mut World, pda: Entity) {
    let has_ui = world
        .get::<astrocore_ui::UserInterface>(pda)
        .is_some_and(|ui| ui.interfaces.contains_key(PDA_UI_KEY));
    if !has_ui {
        return;
    }
    if let Some(state) = pda_state(world, pda) {
        world.set_ui_state(pda, PDA_UI_KEY, &LoaderUiState::Host(state));
    }
}

fn update_all(world: &mut World) {
    let all: Vec<Entity> = world
        .query::<(Entity, &Pda)>()
        .iter(world)
        .map(|(e, _)| e)
        .collect();
    for pda in all {
        update_pda_ui(world, pda);
    }
}

/// Открыть аплинк (`PdaShowUplinkMessage`).
fn show_uplink(world: &mut World, pda: Entity, actor: Entity) {
    let Some(store) = unlocked_store(world, pda) else {
        return;
    };
    if store == pda {
        crate::store::toggle_ui(world, actor, store, None);
        return;
    }
    if let Some(mut remote) = world.get_mut::<RemoteStore>(pda) {
        remote.store = Some(store);
    }
    crate::store::toggle_ui(world, actor, store, Some(pda));
}

/// Закрыть аплинк (`PdaLockUplinkMessage`).
fn lock(world: &mut World, pda: Entity) {
    if world.get::<RingerUplink>(pda).is_none() {
        return;
    }
    if let Some(mut remote) = world.get_mut::<RemoteStore>(pda) {
        remote.store = None;
    }
    lock_uplink(world, pda);
    update_pda_ui(world, pda);
}

/// Уведомление программы (`OnNotification`): звонок и строка в чат тому, кто держит КПК.
fn on_notification(world: &mut World, pda: Entity, event: &CartridgeLoaderNotificationSent) {
    super::ringer::play_ringtone(world, pda);
    let Some(holder) = world.containing_container(pda).map(|c| c.owner) else {
        return;
    };
    let Some(session) = world.get::<astrocore_net::Actor>(holder).map(|a| a.session) else {
        return;
    };
    let message = crate::examine::escape_text(&event.message);
    let wrapped = crate::examine::loc(
        world,
        "pda-notification-message",
        &[
            ("header", astrocore_loc::LocArg::from(event.header.clone())),
            ("message", astrocore_loc::LocArg::from(message.clone())),
        ],
    );
    crate::chat::chat_message_to_one(
        world,
        crate::chat::ChatChannel::NOTIFICATIONS,
        &message,
        &wrapped,
        None,
        false,
        session,
        None,
    );
}

fn is_terminating(world: &World, entity: Entity) -> bool {
    world
        .get::<MetaData>(entity)
        .is_some_and(|m| m.stage >= LifeStage::Terminating)
}

pub(super) fn install(world: &mut World) {
    world.register_ui_message::<PdaRequestUpdateInterfaceMessage>();
    world.register_ui_message::<PdaToggleFlashlightMessage>();
    world.register_ui_message::<PdaShowRingtoneMessage>();
    world.register_ui_message::<PdaShowUplinkMessage>();
    world.register_ui_message::<PdaLockUplinkMessage>();
    world.register_ui_message::<PdaShowMusicMessage>();
    // Карта вставлена: владелец — с карты (`OnItemInserted`).
    world.subscribe::<Pda, EntInsertedIntoContainer>(|world, pda, event| {
        if &*event.container == PDA_ID_SLOT
            && let Some(mut comp) = world.get_mut::<Pda>(pda)
        {
            comp.contained_id = Some(event.entity);
        }
        let contained = world.get::<Pda>(pda).and_then(|p| p.contained_id);
        let name = contained
            .and_then(|c| world.get::<IdCard>(c))
            .map(|i| i.full_name.clone());
        if let (Some(name), Some(mut comp)) = (name, world.get_mut::<Pda>(pda)) {
            comp.owner_name = name;
        }
        update_pda_ui(world, pda);
    });
    world.subscribe::<Pda, EntRemovedFromContainer>(|world, pda, event| {
        if &*event.container != PDA_ID_SLOT && &*event.container != PDA_PEN_SLOT {
            return;
        }
        if is_terminating(world, pda) {
            return;
        }
        if &*event.container == PDA_ID_SLOT
            && let Some(mut comp) = world.get_mut::<Pda>(pda)
        {
            comp.contained_id = None;
        }
        update_pda_ui(world, pda);
    });
    world.subscribe_broadcast::<AlertLevelChanged>(|world, _| update_all(world));
    world.subscribe::<Pda, CartridgeLoaderUiChanged>(|world, pda, _| update_pda_ui(world, pda));
    world.subscribe::<Pda, CartridgeLoaderNotificationSent>(|world, pda, event| {
        let event = event.clone();
        on_notification(world, pda, &event);
    });
    world.subscribe::<Pda, BoundUiOpened>(|world, pda, event| {
        if event.key == PDA_UI_KEY {
            update_pda_ui(world, pda);
        }
    });
    world.subscribe::<Pda, BoundUiMessage<PdaRequestUpdateInterfaceMessage>>(
        |world, pda, event| {
            if event.key == PDA_UI_KEY {
                update_pda_ui(world, pda);
            }
        },
    );
    world.subscribe::<Pda, BoundUiMessage<PdaShowRingtoneMessage>>(|world, pda, event| {
        if event.key == PDA_UI_KEY {
            toggle_ringer_ui(world, pda, event.actor);
        }
    });
    world.subscribe::<Pda, BoundUiMessage<PdaShowUplinkMessage>>(|world, pda, event| {
        if event.key == PDA_UI_KEY {
            show_uplink(world, pda, event.actor);
        }
    });
    world.subscribe::<Pda, BoundUiMessage<PdaLockUplinkMessage>>(|world, pda, event| {
        if event.key == PDA_UI_KEY {
            lock(world, pda);
        }
    });
}
