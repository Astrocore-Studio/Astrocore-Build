//! Манифест экипажа: список экипажа станции по общим записям — имя, должность, значок и
//! прототип должности; пересобирается при создании, изменении и удалении записи и
//! сортируется по весам должностей для показа, затем по имени. Образец —
//! `CrewManifestSystem` (`BuildCrewManifest`, `GetCrewManifest`), `CrewManifestEntries`,
//! `CrewManifestEntry`, `JobUIComparer` SS14 @ 2f4a2aad.
//!
//! Как в SS14: у должности без веса порядок с любой другой — по имени; запись без
//! прототипа должности — раньше остальных; без собранного манифеста — пустое имя станции.
//! Нет пока: окна манифеста (`CrewManifestEui`), кнопки в лобби и в КПК
//! (`CrewManifestViewer`), команды `crewmanifest`.

use std::cmp::Ordering;
use std::collections::HashMap;

use astrocore_loc::EntityNameWorldExt;
use astrocore_prototypes::Prototypes;
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::station_records::{
    GeneralRecordCreated, GeneralStationRecord, RecordModified, RecordRemoved,
};

/// Строка манифеста (`CrewManifestEntry`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CrewManifestEntry {
    pub name: String,
    pub job_title: String,
    pub job_icon: String,
    pub job_prototype: String,
}

/// Манифест (`CrewManifestEntries`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CrewManifestEntries {
    pub entries: Vec<CrewManifestEntry>,
}

/// Собранные манифесты станций (`_cachedEntries`).
#[derive(Resource, Debug, Default)]
struct CachedManifests(HashMap<Entity, CrewManifestEntries>);

/// Сравнение должностей для показа (`JobUIComparer.Compare`).
fn compare_jobs(
    weights: &std::collections::BTreeMap<String, i32>,
    x: Option<&str>,
    y: Option<&str>,
) -> Ordering {
    match (x, y) {
        (x, y) if x == y => Ordering::Equal,
        (_, None) => Ordering::Greater,
        (None, _) => Ordering::Less,
        (Some(x), Some(y)) => {
            let (Some(xw), Some(yw)) = (weights.get(x), weights.get(y)) else {
                return Ordering::Equal;
            };
            yw.cmp(xw).then_with(|| x.cmp(y))
        }
    }
}

/// Собрать манифест станции (`BuildCrewManifest`).
fn build_crew_manifest(world: &mut World, station: Entity) {
    let records = crate::station_records::records_of_type::<GeneralStationRecord>(world, station);
    let mut sorted: Vec<(Option<String>, CrewManifestEntry)> = records
        .into_iter()
        .map(|(_, record)| {
            let job = world
                .get_resource::<Prototypes>()
                .and_then(|p| p.resolved_node("job", &record.job_prototype))
                .map(|_| record.job_prototype.clone());
            (
                job,
                CrewManifestEntry {
                    name: record.name,
                    job_title: record.job_title,
                    job_icon: record.job_icon,
                    job_prototype: record.job_prototype,
                },
            )
        })
        .collect();
    if let Some(weights) = crate::station_records::job_ui_weights(world, station) {
        sorted.sort_by(|a, b| {
            compare_jobs(&weights, a.0.as_deref(), b.0.as_deref())
                .then_with(|| a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase()))
        });
    }
    let entries = CrewManifestEntries {
        entries: sorted.into_iter().map(|(_, e)| e).collect(),
    };
    world
        .get_resource_or_insert_with(CachedManifests::default)
        .0
        .insert(station, entries);
}

/// Манифест станции и её имя (`GetCrewManifest`).
pub fn crew_manifest(world: &World, station: Entity) -> (String, Option<CrewManifestEntries>) {
    let cached = world
        .get_resource::<CachedManifests>()
        .and_then(|c| c.0.get(&station).cloned());
    match cached {
        Some(entries) => (world.entity_name(station), Some(entries)),
        None => (String::new(), None),
    }
}

pub fn install(world: &mut World, side: Side) {
    if !side.is_server() {
        return;
    }
    use astrocore_ecs::EventWorldExt;
    world.init_resource::<CachedManifests>();
    world.subscribe_broadcast::<GeneralRecordCreated>(|world, event| {
        let station = event.key.station;
        build_crew_manifest(world, station);
    });
    world.subscribe_broadcast::<RecordModified>(|world, event| {
        let station = event.key.station;
        build_crew_manifest(world, station);
    });
    world.subscribe_broadcast::<RecordRemoved>(|world, event| {
        let station = event.key.station;
        build_crew_manifest(world, station);
    });
    world.subscribe_broadcast::<crate::game_ticker::RoundRestartCleanup>(|world, _| {
        world.resource_mut::<CachedManifests>().0.clear();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jobs_sort_by_weight_then_id_and_unknown_first() {
        let weights = [("Captain".to_owned(), 10), ("Engineer".to_owned(), 0)]
            .into_iter()
            .collect();
        assert_eq!(
            compare_jobs(&weights, Some("Captain"), Some("Engineer")),
            Ordering::Less
        );
        assert_eq!(
            compare_jobs(&weights, None, Some("Engineer")),
            Ordering::Less
        );
        assert_eq!(
            compare_jobs(&weights, Some("Clown"), Some("Captain")),
            Ordering::Equal
        );
        let mut world = crate::testing::world_with("");
        let station = world.spawn_empty().id();
        assert_eq!(crew_manifest(&world, station), (String::new(), None));
    }
}
