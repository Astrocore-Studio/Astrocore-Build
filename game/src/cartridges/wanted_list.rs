//! Список разыскиваемых: записи станции КПК с ненулевым статусом безопасности или с
//! историей проступков — общая запись, статус, причина, кто поставил, история; обновляется
//! при смене статуса и истории. Образец — `CriminalRecordsSystem` (`OnRecordChanged`,
//! `OnHistoryAdded`, `OnHistoryRemoved`, `UpdateReaderUi`), `WantedListCartridgeComponent`,
//! `WantedListUiState`, `WantedRecord` SS14 @ 2f4a2aad.
//!
//! Как в SS14: без станции у КПК состояние не отправляется.

use astrocore_ecs::EventWorldExt;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::cartridge_loader::{Cartridge, CartridgeUiReady, update_cartridge_ui_state};
use crate::criminal_records::{
    CrimeHistory, CriminalHistoryAdded, CriminalHistoryRemoved, CriminalRecord,
    CriminalRecordChanged, SecurityStatus,
};
use crate::station_records::{GeneralStationRecord, StationRecordKey};

/// Программа «Список разыскиваемых» (`WantedListCartridgeComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WantedListCartridge {}

/// Человек в списке (`WantedRecord`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WantedRecord {
    pub target_info: GeneralStationRecord,
    pub status: SecurityStatus,
    pub reason: Option<String>,
    pub initiator: Option<String>,
    pub history: Vec<CrimeHistory>,
}

/// Состояние окна (`WantedListUiState`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WantedListUiState {
    pub records: Vec<WantedRecord>,
}

/// Обновить окно программы (`UpdateReaderUi`).
fn update_reader_ui(world: &mut World, program: Entity, loader: Entity) {
    let Some(station) = crate::stations::owning_station(world, program) else {
        return;
    };
    let records = wanted_records(world, station);
    update_cartridge_ui_state(world, loader, program, &WantedListUiState { records });
}

/// Люди станции со статусом или историей.
pub fn wanted_records(world: &mut World, station: Entity) -> Vec<WantedRecord> {
    crate::station_records::records_of_type::<CriminalRecord>(world, station)
        .into_iter()
        .filter(|(_, r)| r.status != SecurityStatus::None || !r.history.is_empty())
        .map(|(id, r)| {
            let key = StationRecordKey { id, station };
            let general = crate::station_records::record::<GeneralStationRecord>(world, key)
                .unwrap_or_default();
            WantedRecord {
                target_info: general,
                status: r.status,
                reason: r.reason,
                initiator: r.initiator_name,
                history: r.history,
            }
        })
        .collect()
}

/// Записи изменились — обновить все списки в загрузчиках (`StateChanged`).
fn state_changed(world: &mut World) {
    let mut programs: Vec<(Entity, Option<Entity>)> = world
        .query_filtered::<(Entity, &Cartridge), bevy_ecs::query::With<WantedListCartridge>>()
        .iter(world)
        .map(|(e, c)| (e, c.loader_uid))
        .collect();
    programs.sort();
    for (program, loader) in programs {
        if let Some(loader) = loader {
            update_reader_ui(world, program, loader);
        }
    }
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<WantedListCartridge, CartridgeUiReady>(|world, program, event| {
        update_reader_ui(world, program, event.loader);
    });
    world.subscribe_broadcast::<CriminalRecordChanged>(|world, _| state_changed(world));
    world.subscribe_broadcast::<CriminalHistoryAdded>(|world, _| state_changed(world));
    world.subscribe_broadcast::<CriminalHistoryRemoved>(|world, _| state_changed(world));
}
