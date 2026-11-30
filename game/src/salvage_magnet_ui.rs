//! Окно магнита утиля на клиенте: «удержание» с отсчётом и полосой, пока обломки держатся;
//! «следующее» с отсчётом и полосой до новых предложений (при взятом — 00:00); карточки
//! предложений по зерну — астероид (вид, руды по алфавиту с «бедно/средне/богато»), мусор,
//! крушение (размер); кнопка «взять» (взятое — «взято»; пока что-то держится — серая).
//! Доска работ утилизаторов: ранг и прогресс до следующего, работы — название, описание, что
//! собрать, награда, «печать этикетки». Образец — `SalvageMagnetBoundUserInterface`,
//! `OfferingWindow`, `OfferingWindowOption`, `SalvageJobBoardBoundUserInterface`,
//! `SalvageJobBoardMenu`, `JobEntry` клиента SS14 @ 2f4a2aad.
//!
//! Полосы — текстом процента рядом с отсчётом; у работ нет значков.

use astrocore_client::{UiAction, UiStyle, WindowKinds, spawn_label};
use astrocore_ecs::GameTime;
use astrocore_loc::LocArg;
use astrocore_ui::{OpenUi, OpenUis, UiWorldExt};
use bevy::prelude::*;
use bevy_ecs::world::World as GameWorld;

use crate::cargo_ui::{button, column, row, text};
use crate::examine::loc;
use crate::salvage_magnet::{
    MagnetClaimOffer, SalvageMagnetOffering, SalvageMagnetUiState, UI_KEY, get_salvage_offering,
};

const KIND: &str = "SalvageMagnetBoundUserInterface";
const JOB_BOARD_KIND: &str = "SalvageJobBoardBoundUserInterface";
const CARD: Color = Color::srgba(30.0 / 255.0, 30.0 / 255.0, 34.0 / 255.0, 1.0);
const NEGATIVE: Color = Color::srgba(0.55, 0.15, 0.15, 1.0);

fn client_seconds(world: &GameWorld) -> f64 {
    world
        .get_resource::<GameTime>()
        .map_or(0.0, |t| t.cur_time().as_secs_f64())
}

/// Отсчёт «мм:сс» и доля пройденного (`FrameUpdate`): прошло — «00:00» и 1.
pub fn countdown(until: f64, now: f64, period: f64) -> (String, f32) {
    let remaining = until - now;
    if remaining < 0.0 {
        return ("00:00".into(), 1.0);
    }
    let seconds = remaining as u64;
    let fraction = if period > 0.0 {
        (1.0 - remaining / period) as f32
    } else {
        1.0
    };
    (
        format!("{:02}:{:02}", seconds / 60 % 60, seconds % 60),
        fraction,
    )
}

/// Заголовок и строки карточки (`UpdateState`).
pub fn card(
    world: &GameWorld,
    offering: &SalvageMagnetOffering,
) -> (String, Vec<(String, String)>) {
    match offering {
        SalvageMagnetOffering::Asteroid {
            id, marker_layers, ..
        } => {
            // Ключи — уже по алфавиту.
            let lines = marker_layers
                .iter()
                .map(|(resource, count)| {
                    (
                        loc(
                            world,
                            "salvage-magnet-resources",
                            &[("resource", LocArg::from(resource.clone()))],
                        ),
                        loc(
                            world,
                            "salvage-magnet-resources-count",
                            &[("count", LocArg::from(i64::from(*count)))],
                        ),
                    )
                })
                .collect();
            (
                loc(world, &format!("dungeon-config-proto-{id}"), &[]),
                lines,
            )
        }
        SalvageMagnetOffering::Debris { id } => (
            loc(world, &format!("salvage-magnet-debris-{id}"), &[]),
            Vec::new(),
        ),
        SalvageMagnetOffering::Salvage { size_string, .. } => (
            loc(world, "salvage-map-wreck", &[]),
            vec![(
                loc(world, "salvage-map-wreck-desc-size", &[]),
                text(world, size_string, &[]),
            )],
        ),
    }
}

fn timer(
    commands: &mut Commands,
    parent: Entity,
    style: &UiStyle,
    label: &str,
    (time, fraction): (String, f32),
) {
    let line = row(commands, parent);
    spawn_label(commands, line, style, label);
    spawn_label(
        commands,
        line,
        style,
        &format!("{time} ({:.0}%)", fraction.clamp(0.0, 1.0) * 100.0),
    );
}

fn window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let magnet = ui.entity;
    let Some(state) = ui.state::<SalvageMagnetUiState>() else {
        return;
    };
    let now = client_seconds(world);
    let claimed = state.end_time.is_some();
    if let Some(end) = state.end_time {
        timer(
            commands,
            content,
            style,
            &loc(world, "salvage-expedition-window-progression", &[]),
            countdown(end, now, state.duration),
        );
    }
    let next = if claimed {
        ("00:00".to_owned(), 1.0)
    } else {
        countdown(state.next_offer, now, state.cooldown)
    };
    timer(
        commands,
        content,
        style,
        &loc(world, "salvage-expedition-window-next", &[]),
        next,
    );
    let cards = row(commands, content);
    for (index, seed) in state.offers.iter().enumerate() {
        let Some(offering) = get_salvage_offering(world, *seed) else {
            continue;
        };
        let (title, lines) = card(world, &offering);
        let option = column(commands, cards);
        commands.entity(option).insert((
            BackgroundColor(CARD),
            Node {
                flex_direction: FlexDirection::Column,
                min_width: Val::Px(210.0),
                padding: UiRect::all(Val::Px(6.0)),
                row_gap: Val::Px(2.0),
                ..default()
            },
        ));
        spawn_label(commands, option, style, &title);
        for (left, right) in lines {
            let line = row(commands, option);
            spawn_label(commands, line, style, &left);
            spawn_label(commands, line, style, &right);
        }
        let taken = state.active_seed == *seed;
        let label = if taken {
            loc(world, "offering-window-claimed", &[])
        } else {
            loc(world, "offering-window-claim", &[])
        };
        let message = MagnetClaimOffer {
            index: index as i32,
        };
        let claim = button(
            commands,
            option,
            style,
            &label,
            !claimed,
            UiAction::new(move |world| world.send_ui_message(magnet, UI_KEY, &message)),
        );
        if taken {
            commands.entity(claim).insert(BackgroundColor(NEGATIVE));
        }
    }
}

/// Строки работы (`JobEntry`): название, описание, что собрать, награда.
pub fn job_lines(world: &GameWorld, job: &crate::cargo_bounty::CargoBounty) -> [String; 4] {
    let items: Vec<String> = job
        .entries
        .iter()
        .map(|entry| {
            loc(
                world,
                "bounty-console-manifest-entry",
                &[
                    ("amount", LocArg::from(i64::from(entry.amount))),
                    ("item", LocArg::from(loc(world, &entry.name, &[]))),
                ],
            )
        })
        .collect();
    [
        text(world, &format!("salv-job-board-name-{}", job.id), &[]),
        text(world, &job.description, &[]),
        text(
            world,
            "job-board-ui-label-items",
            &[("item", LocArg::from(items.join(", ")))],
        ),
        text(
            world,
            "bounty-console-reward-label",
            &[("reward", LocArg::from(i64::from(job.reward)))],
        ),
    ]
}

fn job_board_window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let console = ui.entity;
    let Some(state) = ui.state::<crate::salvage_jobs::SalvageJobBoardConsoleState>() else {
        return;
    };
    let line = row(commands, content);
    spawn_label(
        commands,
        line,
        style,
        &text(world, "job-board-ui-label-rank", &[]),
    );
    spawn_label(commands, line, style, &text(world, &state.title, &[]));
    spawn_label(
        commands,
        content,
        style,
        &format!("{:.0}%", state.progression.clamp(0.0, 1.0) * 100.0),
    );
    let list = commands
        .spawn((
            ChildOf(content),
            Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(8.0),
                max_height: Val::Px(420.0),
                min_width: Val::Px(380.0),
                overflow: Overflow::scroll_y(),
                ..default()
            },
        ))
        .id();
    for id in &state.available_jobs {
        let Some(job) = crate::cargo_bounty::cargo_bounty(world, id) else {
            continue;
        };
        let entry = column(commands, list);
        commands.entity(entry).insert(BackgroundColor(CARD));
        for line in job_lines(world, &job) {
            spawn_label(commands, entry, style, &line);
        }
        let message = crate::salvage_jobs::JobBoardPrintLabel { job_id: id.clone() };
        button(
            commands,
            entry,
            style,
            &loc(world, "bounty-console-label-button-text", &[]),
            true,
            UiAction::new(move |world| {
                world.send_ui_message(console, crate::salvage_jobs::UI_KEY, &message);
            }),
        );
    }
}

/// Отсчёты окна: перерисовка раз в секунду.
fn tick_clock(mut game: ResMut<astrocore_client::Game>, mut shown: Local<u64>) {
    let world = &mut game.0;
    let open = world
        .get_resource::<OpenUis>()
        .is_some_and(|o| o.list.iter().any(|u| u.kind == KIND));
    if !open {
        return;
    }
    let second = client_seconds(world) as u64;
    if *shown != second {
        *shown = second;
        crate::cargo_ui::redraw(world);
    }
}

/// Окно магнита утиля.
pub struct SalvageMagnetUiPlugin;

impl Plugin for SalvageMagnetUiPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .resource_mut::<WindowKinds>()
            .register(KIND, window);
        app.world_mut()
            .resource_mut::<WindowKinds>()
            .register(JOB_BOARD_KIND, job_board_window);
        app.add_systems(Update, tick_clock);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn countdown_shows_minutes_and_progress() {
        let (text, fraction) = countdown(100.0, 10.0, 180.0);
        assert_eq!(text, "01:30");
        assert!((fraction - 0.5).abs() < 1e-6);
        assert_eq!(countdown(5.0, 10.0, 180.0), ("00:00".to_owned(), 1.0));
    }

    #[test]
    fn job_entries_name_the_job() {
        let world = crate::testing::world_with(
            "- type: cargoBounty\n  id: JobCarp\n  reward: 1000\n  description: d\n  entries:\n  - name: carp\n    whitelist:\n      tags: [ Carp ]\n",
        );
        let job = crate::cargo_bounty::cargo_bounty(&world, "JobCarp").unwrap();
        let lines = job_lines(&world, &job);
        assert_eq!(lines[0], "salv-job-board-name-JobCarp");
        assert_eq!(lines[1], "d");
    }

    #[test]
    fn cards_name_the_offering() {
        let world = crate::testing::world_with("");
        let (title, lines) = card(
            &world,
            &SalvageMagnetOffering::Asteroid {
                id: "BlobAsteroid".into(),
                ores: vec!["OreIron".into(), "OreGold".into(), "OreIron".into()],
                marker_layers: [("OreGold".to_owned(), 1), ("OreIron".to_owned(), 2)]
                    .into_iter()
                    .collect(),
            },
        );
        assert_eq!(title, "dungeon-config-proto-BlobAsteroid");
        assert_eq!(lines.len(), 2);
        let (title, lines) = card(
            &world,
            &SalvageMagnetOffering::Debris {
                id: "ChunkDebris".into(),
            },
        );
        assert_eq!(title, "salvage-magnet-debris-ChunkDebris");
        assert!(lines.is_empty());
    }
}
