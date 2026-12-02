//! Доска работ утилизаторов: у станции ранги по числу выполненных работ (0 — мусорщик, 3,
//! 6 — выше, работ не осталось — высший); работы — задания карго групп открытых рангов, ещё не
//! выполненные; консоль печатает этикетку работы (раз в 5 с); проданный ящик с этикеткой и
//! всем нужным выполняет работу: награда — по долям выручки станции; новый ранг объявляется по
//! каналу снабжения и открывает свой рынок товаров карго. Ценовой сканер говорит о выполненной
//! работе. Образец — `SalvageJobBoardSystem`, `SalvageJobsDataComponent`, `SalvageRankDatum`,
//! `SalvageJobBoardConsoleComponent`, `JobBoardLabelComponent`, `SalvageJobBoardConsoleState`,
//! `JobBoardPrintLabelMessage` SS14 @ 2f4a2aad.
//!
//! Как в SS14: счёт награды (`rewardAccount`) не используется — награда идёт по долям; прогресс
//! последнего ранга считается до числа всех работ его групп.
//!
//! Нет пока: команды `jobboard:completeJob` (Toolshed) — вместе с Toolshed.

use std::collections::BTreeMap;

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_data::DataNode;
use astrocore_ecs::{EventWorldExt, GameTime, RegistryWorldExt};
use astrocore_loc::LocArg;
use astrocore_map::{SpawnWorldExt, TransformWorldExt};
use astrocore_prototypes::Prototypes;
use astrocore_ui::{BoundUiMessage, BoundUiOpened, UiWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::cargo::StationBankAccount;
use crate::cargo_bounty::cargo_bounty;
use crate::cargo_orders::{EntitySold, StationCargoOrderDatabase};
use crate::examine::loc;
use astrocore_loc::remove_markup;

/// Окно доски (`SalvageJobBoardUiKey.Key`).
pub const UI_KEY: &str = "enum.SalvageJobBoardUiKey.Key";
/// Канал объявлений рангов (`UnlockChannel`).
const UNLOCK_CHANNEL: &str = "Supply";

/// Ранг (`SalvageRankDatum`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SalvageRank {
    pub title: String,
    pub bounty_group: Option<String>,
    pub unlocked_market: Option<String>,
}

fn rank(node: &DataNode) -> SalvageRank {
    let text = |key: &str| node.get(key).and_then(DataNode::as_str).map(str::to_owned);
    SalvageRank {
        title: text("title").unwrap_or_default(),
        bounty_group: text("bountyGroup"),
        unlocked_market: text("unlockedMarket"),
    }
}

/// Работы станции (`SalvageJobsDataComponent`): ранги в данных как есть.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SalvageJobsData {
    #[serde(default)]
    pub rank_thresholds: Option<DataNode>,
    #[serde(default)]
    pub max_rank: Option<DataNode>,
    #[serde(default)]
    pub completed_jobs: Vec<String>,
    #[serde(default = "cargo")]
    pub reward_account: String,
}

fn cargo() -> String {
    "Cargo".into()
}

impl SalvageJobsData {
    /// Ранги по порогам (`RankThresholds`, по возрастанию).
    pub fn thresholds(&self) -> BTreeMap<i32, SalvageRank> {
        self.rank_thresholds
            .as_ref()
            .and_then(DataNode::as_map)
            .map(|map| {
                map.iter()
                    .filter_map(|(k, v)| Some((k.parse().ok()?, rank(v))))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Высший ранг (`MaxRank`).
    pub fn max(&self) -> SalvageRank {
        self.max_rank.as_ref().map(rank).unwrap_or_default()
    }
}

fn label_paper() -> String {
    "PaperSalvageJobLabel".into()
}
fn printer() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Machines/printer.ogg")
}
fn five() -> f64 {
    5.0
}

/// Консоль доски (`SalvageJobBoardConsoleComponent`). Времена — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SalvageJobBoardConsole {
    #[serde(default = "label_paper")]
    pub label_entity: String,
    #[serde(default = "printer")]
    pub print_sound: SoundSpecifier,
    #[serde(default)]
    pub next_print_time: f64,
    #[serde(default = "five", deserialize_with = "crate::signal_timer::seconds")]
    pub print_delay: f64,
}

/// Этикетка работы (`JobBoardLabelComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobBoardLabel {
    #[serde(default)]
    pub job_id: Option<String>,
}

/// Состояние окна (`SalvageJobBoardConsoleState`): ранг — строка локализации.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SalvageJobBoardConsoleState {
    pub title: String,
    pub progression: f32,
    pub available_jobs: Vec<String>,
}

/// Напечатать этикетку работы (`JobBoardPrintLabelMessage`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobBoardPrintLabel {
    pub job_id: String,
}

fn bounty_ids(world: &World) -> Vec<String> {
    world
        .get_resource::<Prototypes>()
        .map(|p| p.ids("cargoBounty").map(str::to_owned).collect())
        .unwrap_or_default()
}

/// Доступные работы (`GetAvailableJobs`): группы открытых рангов, ещё не выполненные.
pub fn available_jobs(world: &World, data: &SalvageJobsData) -> Vec<String> {
    let completed = data.completed_jobs.len() as i32;
    let groups: Vec<String> = data
        .thresholds()
        .into_iter()
        .filter(|(threshold, _)| completed >= *threshold)
        .filter_map(|(_, rank)| rank.bounty_group)
        .collect();
    bounty_ids(world)
        .into_iter()
        .filter(|id| !data.completed_jobs.contains(id))
        .filter(|id| cargo_bounty(world, id).is_some_and(|b| groups.contains(&b.group)))
        .collect()
}

/// Прогресс ранга `[0, 1]` (`GetRankProgression`).
pub fn rank_progression(world: &World, data: &SalvageJobsData) -> f32 {
    let thresholds: Vec<(i32, SalvageRank)> = data.thresholds().into_iter().collect();
    if thresholds.len() <= 1 {
        return 1.0;
    }
    let completed = data.completed_jobs.len() as i32;
    for i in (0..thresholds.len()).rev() {
        let low = thresholds[i].0;
        if completed < low {
            continue;
        }
        let high = if i != thresholds.len() - 1 {
            thresholds[i + 1].0
        } else {
            let groups: Vec<Option<String>> = thresholds
                .iter()
                .map(|(_, r)| r.bounty_group.clone())
                .collect();
            bounty_ids(world)
                .iter()
                .filter(|id| {
                    cargo_bounty(world, id).is_some_and(|b| groups.contains(&Some(b.group)))
                })
                .count() as i32
        };
        return (completed - low) as f32 / (high - low) as f32;
    }
    1.0
}

/// Ранг станции (`GetRank`): работ не осталось — высший.
pub fn current_rank(world: &World, data: &SalvageJobsData) -> SalvageRank {
    if available_jobs(world, data).is_empty() {
        return data.max();
    }
    let completed = data.completed_jobs.len() as i32;
    let thresholds = data.thresholds();
    for (threshold, rank) in thresholds.iter().rev() {
        if completed >= *threshold {
            return rank.clone();
        }
    }
    // Как `RankThresholds[0]` в SS14.
    thresholds.get(&0).cloned().unwrap_or_default()
}

fn consoles(world: &mut World) -> Vec<Entity> {
    world
        .query_filtered::<Entity, bevy_ecs::query::With<SalvageJobBoardConsole>>()
        .iter(world)
        .collect()
}

fn update_ui(world: &mut World, console: Entity, station: Entity) {
    let Some(data) = world.get::<SalvageJobsData>(station).cloned() else {
        return;
    };
    let state = SalvageJobBoardConsoleState {
        title: current_rank(world, &data).title,
        progression: rank_progression(world, &data),
        available_jobs: available_jobs(world, &data),
    };
    world.set_ui_state(console, UI_KEY, &state);
}

/// Выполнить работу (`TryCompleteSalvageJob`): награда, ранг, рынок, окна.
pub fn try_complete_salvage_job(world: &mut World, station: Entity, job: &str) -> bool {
    let Some(data) = world.get::<SalvageJobsData>(station).cloned() else {
        return false;
    };
    if !available_jobs(world, &data).iter().any(|j| j == job) {
        return false;
    }
    let Some(proto) = cargo_bounty(world, job) else {
        return false;
    };
    let old_rank = current_rank(world, &data);
    let mut updated = data;
    updated.completed_jobs.push(job.to_owned());
    let new_rank = current_rank(world, &updated);
    world.entity_mut(station).insert(updated);
    if let Some(bank) = world.get::<StationBankAccount>(station).cloned() {
        let distribution = crate::cargo::create_account_distribution(&bank);
        crate::cargo::update_bank_account(world, station, proto.reward, &distribution);
    }
    if old_rank != new_rank {
        // Объявление — с любой консоли доски.
        if let Some(console) = consoles(world).first().copied() {
            let title = remove_markup(&loc(world, &new_rank.title, &[]));
            let message = loc(
                world,
                "job-board-radio-announce",
                &[("rank", LocArg::from(title))],
            );
            crate::radio::send_radio_message(
                world,
                console,
                &message,
                UNLOCK_CHANNEL,
                console,
                false,
            );
        }
        if let Some(market) = new_rank.unlocked_market
            && let Some(mut db) = world.get_mut::<StationCargoOrderDatabase>(station)
        {
            db.markets.push(market);
        }
    }
    for console in consoles(world) {
        update_ui(world, console, station);
    }
    true
}

/// Работа этикетки ящика, если ящик её выполняет (`FulfillsSalvageJob`).
pub fn fulfills_salvage_job(
    world: &World,
    entity: Entity,
    station: Option<Entity>,
) -> Option<String> {
    let label = crate::item_slots::slot_item(world, entity, crate::labels::PAPER_LABEL_SLOT)?;
    let job = world.get::<JobBoardLabel>(label)?.job_id.clone()?;
    let station = station.or_else(|| crate::stations::owning_station(world, entity))?;
    let data = world.get::<SalvageJobsData>(station)?;
    if !available_jobs(world, data).contains(&job) {
        return None;
    }
    crate::cargo_bounty::is_proto_complete(world, entity, &job)
        .0
        .then_some(job)
}

fn on_sold(world: &mut World, event: &mut EntitySold) {
    let station = event.station;
    if world.get::<SalvageJobsData>(station).is_none() {
        return;
    }
    for sold in event.sold.clone() {
        if let Some(job) = fulfills_salvage_job(world, sold, Some(station)) {
            try_complete_salvage_job(world, station, &job);
        }
    }
}

fn on_print_label(world: &mut World, console: Entity, job_id: &str) {
    let now = world.resource::<GameTime>().cur_time().as_secs_f64();
    let Some(component) = world.get::<SalvageJobBoardConsole>(console).cloned() else {
        return;
    };
    if now < component.next_print_time {
        return;
    }
    let Some(station) = crate::stations::owning_station(world, console) else {
        return;
    };
    let Some(data) = world.get::<SalvageJobsData>(station).cloned() else {
        return;
    };
    let Some(job) = cargo_bounty(world, job_id) else {
        return;
    };
    if !available_jobs(world, &data).iter().any(|j| j == job_id) {
        return;
    }
    world.play_entity(&component.print_sound, console, None);
    let Some(at) = world.coordinates(console) else {
        return;
    };
    let Ok(label) = world.spawn_attached(&component.label_entity, at) else {
        return;
    };
    world.entity_mut(label).insert(JobBoardLabel {
        job_id: Some(job.id.clone()),
    });
    let target: Vec<String> = job
        .entries
        .iter()
        .map(|entry| {
            let item = loc(world, &entry.name, &[]);
            loc(
                world,
                "bounty-console-manifest-entry",
                &[
                    ("amount", LocArg::from(i64::from(entry.amount))),
                    ("item", LocArg::from(item)),
                ],
            )
        })
        .collect();
    let content = loc(
        world,
        "job-board-label-text",
        &[
            ("target", LocArg::from(target.join(","))),
            ("reward", LocArg::from(i64::from(job.reward))),
        ],
    );
    crate::paper::set_content(world, label, &content);
    if let Some(mut stored) = world.get_mut::<SalvageJobBoardConsole>(console) {
        stored.next_print_time = now + stored.print_delay;
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<SalvageJobsData>();
    world.register_data_component::<SalvageJobBoardConsole>();
    world.register_data_component::<JobBoardLabel>();
    world.register_ui_message::<JobBoardPrintLabel>();
    if !side.is_server() {
        return;
    }
    world.subscribe_broadcast::<EntitySold>(on_sold);
    world.subscribe::<SalvageJobBoardConsole, BoundUiOpened>(|world, console, _| {
        if let Some(station) = crate::stations::owning_station(world, console) {
            update_ui(world, console, station);
        }
    });
    world.subscribe::<SalvageJobBoardConsole, BoundUiMessage<JobBoardPrintLabel>>(
        |world, console, event| {
            let job = event.message.job_id.clone();
            on_print_label(world, console, &job);
        },
    );
}

#[cfg(test)]
mod tests;
