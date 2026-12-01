//! Номер бомбы и её коды на бумаге: при появлении бомба получает номер в имени («… (NT-…)»),
//! бумага с кодами — код одной случайной бомбы своей станции, а команда ЦК рассылает коды
//! по факсам, принимающим их, с печатью ЦК и объявлением. Образец — `NukeLabelSystem`,
//! `NukeCodePaperSystem` SS14 @ 2f4a2aad.
//!
//! Как в SS14: на бумаге с `allNukesAvailable` проверка станции снимается; без станции
//! бомба подходит, только если она появилась на той же карте и гриде, — но и тогда её
//! станция должна совпасть (условие `A && B || C`).

use astrocore_ecs::MetaData;
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::Transform;
use astrocore_math::Color;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{Nuke, NukeCodePaper, NukeLabel};
use super::system::random_number_string;
use crate::examine::loc;
use crate::fax::{FaxMachine, FaxPrintout};
use crate::paper::StampDisplayInfo;

/// Номер в имени бомбы (`NukeLabelSystem.OnMapInit`).
pub(super) fn on_label_map_init(world: &mut World, entity: Entity) {
    let Some(label) = world.get::<NukeLabel>(entity).cloned() else {
        return;
    };
    let serial = random_number_string(world, label.serial_length);
    let text = loc(world, &label.prefix, &[("serial", LocArg::from(serial))]);
    let name = format!("{} ({text})", world.entity_name(entity));
    if let Some(mut meta) = world.get_mut::<MetaData>(entity) {
        meta.name = Some(name);
    }
}

/// Бумага с кодами при появлении (`SetupPaper`).
pub(super) fn on_paper_map_init(world: &mut World, paper: Entity) {
    let Some(component) = world.get::<NukeCodePaper>(paper).cloned() else {
        return;
    };
    if let Some(content) = relative_nuke_code(world, paper, None, component.all_nukes_available) {
        crate::paper::set_content(world, paper, &content);
    }
}

/// Код бомбы для сущности (`TryGetRelativeNukeCode`): первая из перемешанных бомб, что
/// появилась на её станции.
fn relative_nuke_code(
    world: &mut World,
    entity: Entity,
    station: Option<Entity>,
    only_current_station: bool,
) -> Option<String> {
    let transform = world.get::<Transform>(entity)?;
    let place = (transform.map(), transform.grid());
    let owning_station = station.or_else(|| crate::stations::owning_station(world, entity));
    let mut nukes: Vec<(Entity, Nuke)> = world
        .query::<(Entity, &Nuke)>()
        .iter(world)
        .map(|(e, n)| (e, n.clone()))
        .collect();
    nukes.sort_by_key(|(e, _)| *e);
    crate::random::shuffle(world, &mut nukes);
    let (nuke, component) = nukes.into_iter().find(|(_, nuke)| {
        let same_place = match (place.0, nuke.origin_map_grid) {
            (Some(map), Some(origin)) => origin == (map, place.1),
            _ => false,
        };
        only_current_station
            || !(owning_station.is_none() && !same_place || nuke.origin_station != owning_station)
    })?;
    let line = loc(
        world,
        "nuke-codes-list",
        &[
            ("name", LocArg::from(world.entity_name(nuke))),
            ("code", LocArg::from(component.code)),
        ],
    );
    Some(format!("{}\n{line}", loc(world, "nuke-codes-message", &[])))
}

/// Разослать коды по факсам станции (`SendNukeCodes`).
pub fn send_nuke_codes(world: &mut World, station: Entity) -> bool {
    if world.get::<crate::stations::StationData>(station).is_none() {
        return false;
    }
    let faxes: Vec<Entity> = world
        .query::<(Entity, &FaxMachine)>()
        .iter(world)
        .filter(|(_, fax)| fax.receive_nuke_codes)
        .map(|(e, _)| e)
        .collect();
    let mut was_sent = false;
    for fax in faxes {
        let Some(content) = relative_nuke_code(world, fax, Some(station), false) else {
            continue;
        };
        let printout = FaxPrintout {
            content,
            name: loc(world, "nuke-codes-fax-paper-name", &[]),
            stamp_state: Some("paper_stamp-centcom".into()),
            stamped_by: vec![StampDisplayInfo {
                stamped_name: loc(world, "stamp-component-stamped-name-centcom", &[]),
                stamped_color: Color::from_hex("#BB3232").unwrap_or(Color::WHITE),
            }],
            ..FaxPrintout::default()
        };
        crate::fax::receive(world, fax, printout);
        was_sent = true;
    }
    if was_sent {
        let text = loc(world, "nuke-component-announcement-send-codes", &[]);
        crate::chat::dispatch_station_announcement(
            world,
            station,
            &text,
            None,
            true,
            Some("#FF0000".to_owned()),
        );
    }
    was_sent
}
