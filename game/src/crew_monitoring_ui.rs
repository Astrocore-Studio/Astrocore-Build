//! Окно консоли мониторинга экипажа на клиенте: имя грида консоли, «сервер не найден»
//! без датчиков, поиск по имени и должности, люди по отделам (отделы по алфавиту, люди по
//! имени и должности; без отдела — «неизвестно»), у каждого — есть ли координаты,
//! состояние (жив, урон по четвертям до крита, крит, мёртв), имя и должность; нажатие на
//! человека с координатами выбирает его и наводит карту; на карте — отметки людей
//! (выбранный мигает, остальные при выборе тускнеют) и мигающая консоль. Образец —
//! `CrewMonitoringBoundUserInterface`, `CrewMonitoringWindow` (`ShowSensors`,
//! `PopulateDepartmentList`, `UpdateSensorsTable`) клиента SS14 @ 2f4a2aad.
//!
//! Как в SS14: из нескольких датчиков одного человека берётся тот, где есть координаты и
//! урон.
//! Отличия: состояние — цветной квадрат вместо значка `human_crew_monitoring.rsi`, нет
//! значков должностей; прокрутки списка к выбранному нет. Щелчок по отметке выбирает человека.

use astrocore_client::{UiAction, UiStyle, WindowKinds, spawn_button, spawn_label};
use astrocore_loc::EntityNameWorldExt;
use astrocore_map::{Transform, TransformWorldExt};
use astrocore_net::{NetEntities, NetEntity};
use astrocore_ui::{OpenUi, OpenUis};
use bevy::prelude::*;
use bevy_ecs::entity::Entity as GameEntity;
use bevy_ecs::world::World as GameWorld;

use crate::crew_monitoring::{CREW_MONITORING_UI_KIND, CrewMonitoringState};
use crate::examine::loc;
use crate::nav_map::render::NavMapBlip;
use crate::station_map_ui::{
    NavMapCanvasContents, NavMapPick, change_view, row, spawn_map_canvas_with, spawn_view_controls,
};
use crate::suit_sensors::SuitSensorStatus;

/// Поле поиска.
const FILTER_FIELD: &str = "CrewMonitoringFilter";
const SELECTED: Color = Color::srgb(0.25, 0.55, 0.3);
const LIME_GREEN: [u8; 4] = [50, 205, 50, 255];
/// `LimeGreen * DimGray`.
const DIMMED: [u8; 4] = [21, 86, 21, 255];

/// Выбранный человек (сущность датчика). Ресурс мира клиента.
#[derive(bevy_ecs::resource::Resource, Debug, Clone, Copy, Default)]
pub struct CrewMonitoringFocus(pub Option<NetEntity>);

/// По одному датчику на человека (`uniqueSensorsMap`).
pub fn unique_sensors(sensors: &[SuitSensorStatus]) -> Vec<SuitSensorStatus> {
    let mut map: std::collections::BTreeMap<NetEntity, SuitSensorStatus> = Default::default();
    for sensor in sensors {
        if let Some(existing) = map.get(&sensor.owner_uid) {
            if existing.coordinates.is_some() && sensor.coordinates.is_none() {
                continue;
            }
            if existing.damage_percentage().is_some() && sensor.damage_percentage().is_none() {
                continue;
            }
        }
        map.insert(sensor.owner_uid, sensor.clone());
    }
    map.into_values().collect()
}

/// Отделы и люди в них (`ShowSensors`); последний раздел — без отдела (`None`).
pub fn department_groups(
    sensors: &[SuitSensorStatus],
    filter: &str,
) -> Vec<(Option<String>, Vec<SuitSensorStatus>)> {
    let mut ordered = unique_sensors(sensors);
    ordered.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.job.cmp(&b.job)));
    let mut departments: Vec<String> = ordered
        .iter()
        .flat_map(|s| s.job_departments.iter().cloned())
        .collect();
    departments.sort();
    departments.dedup();
    let filter = filter.to_lowercase();
    let shown = |s: &SuitSensorStatus| {
        filter.is_empty()
            || s.name.to_lowercase().contains(&filter)
            || s.job.to_lowercase().contains(&filter)
    };
    let mut groups = Vec::new();
    for department in departments {
        let list: Vec<SuitSensorStatus> = ordered
            .iter()
            .filter(|s| s.job_departments.contains(&department))
            .filter(|s| shown(s))
            .cloned()
            .collect();
        groups.push((Some(department), list));
    }
    let remaining: Vec<SuitSensorStatus> = ordered
        .iter()
        .filter(|s| s.job_departments.is_empty())
        .filter(|s| shown(s))
        .cloned()
        .collect();
    if !remaining.is_empty() {
        groups.push((None, remaining));
    }
    groups
}

/// Состояние значком (`specifier`): `alive`, `health0`–`health4`, `critical`, `dead`.
pub fn status_state(sensor: &SuitSensorStatus) -> String {
    if !sensor.is_alive {
        return "dead".into();
    }
    match sensor.damage_percentage() {
        None => "alive".into(),
        Some(p) => {
            let index = (4.0 * p).round();
            if index >= 5.0 {
                "critical".into()
            } else {
                format!("health{}", index.max(0.0) as i32)
            }
        }
    }
}

fn status_color(state: &str) -> Color {
    match state {
        "dead" => Color::srgb(0.4, 0.4, 0.4),
        "critical" => Color::srgb(0.9, 0.1, 0.1),
        "health0" | "alive" => Color::srgb(0.2, 0.8, 0.2),
        "health1" => Color::srgb(0.6, 0.8, 0.2),
        "health2" => Color::srgb(0.9, 0.8, 0.2),
        "health3" => Color::srgb(0.95, 0.55, 0.1),
        _ => Color::srgb(0.95, 0.3, 0.1),
    }
}

/// Место человека на гриде карты (`CoordinatesToLocal`).
fn local_on(
    world: &GameWorld,
    grid: GameEntity,
    sensor: &SuitSensorStatus,
) -> Option<astrocore_math::Vec2> {
    let (net, (x, y)) = sensor.coordinates?;
    let parent = world.get_resource::<NetEntities>()?.entity(net)?;
    let point = astrocore_math::Vec2::new(x, y);
    if parent == grid {
        return Some(point);
    }
    let world_point = world.world_transform(parent)?.to_world(point);
    Some(world.world_transform(grid)?.to_local(world_point))
}

fn window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let console = ui.entity;
    let grid = world.get::<Transform>(console).and_then(Transform::grid);
    let station_name = grid.map(|g| world.entity_name(g)).unwrap_or_default();
    spawn_label(commands, content, style, &station_name);
    let state = ui.state::<CrewMonitoringState>().unwrap_or_default();
    if state.sensors.is_empty() {
        spawn_label(
            commands,
            content,
            style,
            &loc(world, "crew-monitoring-ui-no-server-label", &[]),
        );
    }
    crate::text_field_ui::spawn_text_field_in(
        commands,
        content,
        world,
        style,
        FILTER_FIELD,
        CREW_MONITORING_UI_KIND,
        &loc(world, "crew-monitoring-ui-filter-line-placeholder", &[]),
    );
    let focus = world
        .get_resource::<CrewMonitoringFocus>()
        .and_then(|f| f.0);
    let filter = crate::text_field_ui::field(world, FILTER_FIELD).text;
    let center = grid
        .and_then(|g| world.get::<crate::nav_map::NavMap>(g))
        .map(|nav| crate::nav_map::render::map_center(&crate::nav_map::geometry::build(nav)))
        .unwrap_or_default();
    let mut blips = Vec::new();
    let mut picks = Vec::new();
    for (department, sensors) in department_groups(&state.sensors, &filter) {
        let title =
            department.unwrap_or_else(|| loc(world, "crew-monitoring-ui-no-department-label", &[]));
        spawn_label(commands, content, style, &title);
        for sensor in sensors {
            let line = row(commands, content);
            let local = grid.and_then(|g| local_on(world, g, &sensor));
            let coords_mark = commands.spawn((ChildOf(line), style.text("●", 14.0))).id();
            commands
                .entity(coords_mark)
                .insert(TextColor(if local.is_some() {
                    Color::srgb(0.2, 0.8, 0.2)
                } else {
                    Color::srgb(0.55, 0.0, 0.0)
                }));
            let state = status_state(&sensor);
            commands.spawn((
                ChildOf(line),
                Node {
                    width: Val::Px(12.0),
                    height: Val::Px(12.0),
                    margin: UiRect::top(Val::Px(4.0)),
                    ..default()
                },
                BackgroundColor(status_color(&state)),
            ));
            let text = format!("{} — {}", sensor.name, sensor.job);
            let sensor_uid = sensor.suit_sensor_uid;
            match local {
                Some(local) => {
                    let target = local - center;
                    let pick = change_view(console, move |v| v.offset = target);
                    let button = spawn_button(
                        commands,
                        line,
                        style,
                        &text,
                        UiAction::new(move |world| {
                            let current = world
                                .get_resource::<CrewMonitoringFocus>()
                                .and_then(|f| f.0);
                            let next = (current != Some(sensor_uid)).then_some(sensor_uid);
                            world.insert_resource(CrewMonitoringFocus(next));
                            if next.is_some() {
                                (pick.0)(world);
                            } else if let Some(mut open) = world.get_resource_mut::<OpenUis>() {
                                open.revision += 1;
                            }
                        }),
                    );
                    if focus == Some(sensor_uid) {
                        commands.entity(button).insert(BackgroundColor(SELECTED));
                    }
                    let color = if focus.is_none() || focus == Some(sensor_uid) {
                        LIME_GREEN
                    } else {
                        DIMMED
                    };
                    blips.push(NavMapBlip::new(
                        local,
                        crate::nav_map::render::BEVELED_CIRCLE,
                        color,
                        focus == Some(sensor_uid),
                    ));
                    // Щелчок по отметке выбирает человека (`SetTrackedEntityFromNavMap`).
                    picks.push(NavMapPick {
                        local,
                        action: UiAction::new(move |world| {
                            world.insert_resource(CrewMonitoringFocus(Some(sensor_uid)));
                            if let Some(mut open) = world.get_resource_mut::<OpenUis>() {
                                open.revision += 1;
                            }
                        }),
                    });
                }
                None => {
                    spawn_label(commands, line, style, &text);
                }
            }
        }
    }
    if let Some(grid) = grid {
        spawn_view_controls(commands, content, world, style, console);
        spawn_map_canvas_with(
            commands,
            content,
            console,
            grid,
            NavMapCanvasContents {
                tracked: Some(console),
                blips,
                picks,
                ..Default::default()
            },
        );
    }
    spawn_label(
        commands,
        content,
        style,
        &loc(world, "crew-monitoring-ui-flavor-left-label", &[]),
    );
}

/// Окно мониторинга экипажа.
pub struct CrewMonitoringUiPlugin;

impl Plugin for CrewMonitoringUiPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .resource_mut::<WindowKinds>()
            .register(CREW_MONITORING_UI_KIND, window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sensor(
        owner: u32,
        name: &str,
        departments: &[&str],
        damage: Option<i32>,
    ) -> SuitSensorStatus {
        SuitSensorStatus {
            timestamp: Default::default(),
            suit_sensor_uid: NetEntity(owner + 100),
            owner_uid: NetEntity(owner),
            name: name.into(),
            job: "job".into(),
            job_icon: String::new(),
            job_departments: departments.iter().map(|d| (*d).to_owned()).collect(),
            is_alive: true,
            total_damage: damage,
            total_damage_threshold: damage.map(|_| 100),
            coordinates: None,
        }
    }

    #[test]
    fn crew_is_grouped_by_department_and_deduplicated() {
        let sensors = vec![
            sensor(1, "Zed", &["Security"], Some(50)),
            sensor(1, "Zed", &["Security"], None),
            sensor(2, "Al", &["Medical", "Security"], None),
            sensor(3, "Bo", &[], None),
        ];
        let groups = department_groups(&sensors, "");
        let names: Vec<(Option<String>, Vec<String>)> = groups
            .into_iter()
            .map(|(d, l)| (d, l.into_iter().map(|s| s.name).collect()))
            .collect();
        assert_eq!(
            names,
            vec![
                (Some("Medical".into()), vec!["Al".into()]),
                (Some("Security".into()), vec!["Al".into(), "Zed".into()]),
                (None, vec!["Bo".into()]),
            ]
        );
        assert_eq!(department_groups(&sensors, "zed")[1].1.len(), 1);
        // Оставлен датчик с уроном.
        assert_eq!(unique_sensors(&sensors)[0].total_damage, Some(50));
        assert_eq!(status_state(&unique_sensors(&sensors)[0]), "health2");
        let mut dead = sensor(4, "X", &[], None);
        dead.is_alive = false;
        assert_eq!(status_state(&dead), "dead");
        assert_eq!(status_state(&sensor(5, "Y", &[], Some(130))), "critical");
    }
}
