//! Итоги раунда оперативников: исход и условия, где остался диск (у кого — с должностью и
//! игроком, или в каких контейнерах), список оперативников. Образец —
//! `ServerNukeopsRuleSystem.AppendRoundEndText`, `GetDiskCarrierData` SS14 @ 2f4a2aad.
//!
//! Как в SS14: подъём по контейнерам останавливается на первом владельце с разумом;
//! должность носителя — по первой роли разума, иначе по должности разума, по записи
//! станции на карте или по ID-карте; у носителя без разума ищется разум с тем же именем.

use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::{ContainerWorldExt, Transform, TransformWorldExt};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{NukeopsRule, WinCondition};
use crate::examine::loc;
use crate::game_ticker::RoundEndTextAppend;
use crate::mind::{Mind, MindContainer};
use crate::nuke::NukeDisk;
use astrocore_loc::remove_markup;

/// Имя, должность и игрок носителя диска (`GetDiskCarrierData`).
fn disk_carrier_data(world: &mut World, carrier: Entity) -> (String, String, String) {
    let name = world.entity_name(carrier);
    let mut job = loc(world, "job-name-unknown", &[]);
    let mut username = "unknown".to_owned();
    let mind = crate::mind::mind_of(world, carrier).or_else(|| {
        let mut minds: Vec<(Entity, Option<String>)> = world
            .query::<(Entity, &Mind)>()
            .iter(world)
            .map(|(e, m)| (e, m.character_name.clone()))
            .collect();
        minds.sort_by_key(|(e, _)| *e);
        minds
            .into_iter()
            .find(|(_, n)| n.as_deref() == Some(name.as_str()))
            .map(|(e, _)| e)
    });
    if let Some(mind) = mind {
        if let Some(user) = world.get::<Mind>(mind).and_then(|m| m.user_id)
            && let Some(player) = world
                .resource::<crate::game_ticker::GameTicker>()
                .player_names
                .get(&user)
        {
            username = player.clone();
        }
        // Роль или должность бывает неизвестна (например, после «сделать ролью призрака»).
        if let Some(role) = crate::roles::mind_get_all_role_info(world, mind).first() {
            job = loc(world, &role.name, &[]);
            return (name, job, username);
        }
        if let Some(job_name) = crate::roles::mind_try_get_job_name(world, Some(mind)) {
            return (name, job_name, username);
        }
    }
    // Запись станции.
    let station = world
        .get::<Transform>(carrier)
        .and_then(Transform::map)
        .and_then(|map| crate::stations::station_in_map(world, map));
    if let Some(station) = station
        && let Some(id) = crate::station_records::record_by_name(world, station, &name)
        && let Some(record) =
            crate::station_records::record::<crate::station_records::GeneralStationRecord>(
                world,
                crate::station_records::StationRecordKey { id, station },
            )
    {
        return (name, record.job_title, username);
    }
    // ID-карта.
    if let Some(title) = crate::access::find_id_card(world, carrier)
        .and_then(|card| world.get::<crate::access::IdCard>(card)?.job_title.clone())
    {
        job = title;
    }
    (name, job, username)
}

/// Где диск: у носителя или в контейнерах, и у какого маяка.
fn disk_location(world: &mut World, disk: Entity) -> String {
    let mut text = loc(world, "nukeops-disk-location-title", &[]);
    let mut containers = Vec::new();
    let mut carried_by_mob = false;
    let mut parent = disk;
    while !carried_by_mob {
        let Some(owner) = world.containing_container(parent).map(|c| c.owner) else {
            break;
        };
        if world.get::<MindContainer>(owner).is_some() {
            carried_by_mob = true;
        }
        containers.push(world.entity_name(owner));
        parent = owner;
    }
    let location = world
        .map_coordinates(disk)
        .map(|at| remove_markup(&crate::nav_map::nearest_beacon_string(world, at)))
        .unwrap_or_default();
    if carried_by_mob {
        let (name, job, user) = disk_carrier_data(world, parent);
        text += &loc(
            world,
            "nukeops-disk-carried-by",
            &[
                ("name", LocArg::from(name)),
                ("job", LocArg::from(job)),
                ("user", LocArg::from(user)),
                ("location", LocArg::from(location)),
            ],
        );
        return text;
    }
    if !containers.is_empty() {
        let mut hierarchy = String::new();
        let count = containers.len();
        for (i, item) in containers.into_iter().enumerate() {
            hierarchy = loc(
                world,
                "storage-hierarchy-list",
                &[
                    ("item", LocArg::from(item)),
                    ("existing-text", LocArg::from(hierarchy)),
                    ("items-left", LocArg::from(count - i - 1)),
                ],
            );
        }
        text += &hierarchy;
    }
    text += " ";
    text += &location;
    text
}

/// Итоги правила (`AppendRoundEndText`).
pub(super) fn append_round_end_text(
    world: &mut World,
    rule: Entity,
    event: &mut RoundEndTextAppend,
) {
    let Some(comp) = world.get::<NukeopsRule>(rule).cloned() else {
        return;
    };
    event.add_line(&loc(world, &comp.win_type.loc_key(), &[]));
    for condition in &comp.win_conditions {
        event.add_line(&loc(world, &condition.loc_key(), &[]));
    }
    // Где диск — если бомба не взорвалась и не взведена.
    if comp.win_conditions.iter().any(|c| {
        matches!(
            c,
            WinCondition::NukeDiskOnCentCom | WinCondition::NukeDiskNotOnCentCom
        )
    }) {
        let mut disks: Vec<Entity> = world
            .query_filtered::<Entity, bevy_ecs::query::With<NukeDisk>>()
            .iter(world)
            .collect();
        disks.sort();
        for disk in disks {
            if world.get::<Transform>(disk).is_none() {
                continue;
            }
            let line = disk_location(world, disk);
            event.add_line(&line);
        }
    }
    event.add_line(&loc(world, "nukeops-list-start", &[]));
    for (mind, name) in crate::antag_selection::antag_identities(world, rule) {
        let user = crate::antag_selection::antag_username(world, mind);
        event.add_line(&loc(
            world,
            "nukeops-list-name-user",
            &[("name", LocArg::from(name)), ("user", LocArg::from(user))],
        ));
    }
    event.add_line("");
}
