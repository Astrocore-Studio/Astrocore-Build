//! Строка предмета на клиенте: над ячейками рук — имя предмета в руке и строки его
//! состояния от зарегистрированных видов (по компонентам предмета). Виды: координаты GPS,
//! число в стопке, заряды и время до следующего, топливо сварки, объём и режим инъектора,
//! задержка таймера. Образец — `ItemStatusCollectMessage`, `ItemStatusRegisterExt`
//! (`Subs.ItemStatus`), `ItemStatusPanel`, `HandheldGpsStatusControl`, `StackStatusControl`,
//! `ChargeStatusControl`, `WelderStatusControl`, `InjectorStatusControl`,
//! `TimerTriggerStatusControl` клиента SS14 @ 2f4a2aad.
//!
//! Отличия: строки без цветов разметки; пересчитываются каждый кадр.
//! Нет пока: панели пустой руки с подписью (`EmptyLabel`), прочих видов строк (заряд
//! батареи, давление баллона, магазины и патроны, фонарик, швабра и др.).

use astrocore_client::{Game, UiStyle};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_net::ClientNet;
use bevy::prelude::*;
use bevy_ecs::world::World as GameWorld;

use crate::examine::loc;
use crate::hands::{Hands, HandsWorldExt};
use astrocore_loc::remove_markup;

/// Вид строки: текст для предмета или ничего (`Subs.ItemStatus`).
pub type ItemStatusFn = fn(&mut GameWorld, Entity) -> Option<String>;

/// Виды строк предмета. Ресурс клиента.
#[derive(Resource, Default)]
pub struct ItemStatusKinds(Vec<ItemStatusFn>);

impl ItemStatusKinds {
    pub fn register(&mut self, kind: ItemStatusFn) {
        self.0.push(kind);
    }
}

/// Строки состояния предмета (`ItemStatusCollectMessage`): без разметки, по строке на
/// перевод строки.
pub fn status_lines(world: &mut GameWorld, kinds: &[ItemStatusFn], item: Entity) -> Vec<String> {
    kinds
        .iter()
        .filter_map(|kind| kind(world, item))
        .flat_map(|text| {
            remove_markup(&text)
                .lines()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .collect()
}

fn gps(world: &mut GameWorld, item: Entity) -> Option<String> {
    world.get::<crate::gps::HandheldGps>(item)?;
    Some(crate::gps::coordinates_text(world, item))
}

fn stack(world: &mut GameWorld, item: Entity) -> Option<String> {
    let count = world.get::<crate::stack::Stack>(item)?.count;
    Some(loc(
        world,
        "comp-stack-status",
        &[("count", LocArg::from(i64::from(count)))],
    ))
}

fn charges(world: &mut GameWorld, item: Entity) -> Option<String> {
    let max = world
        .get::<crate::limited_charges::LimitedCharges>(item)?
        .max_charges;
    let current = crate::limited_charges::current_charges(world, item);
    let mut text = loc(
        world,
        "charge-status-count",
        &[
            ("current", LocArg::from(i64::from(current))),
            ("max", LocArg::from(i64::from(max))),
        ],
    );
    let next = crate::limited_charges::next_recharge_time(world, item);
    if world
        .get::<crate::limited_charges::AutoRecharge>(item)
        .is_some()
        && next > 0.0
    {
        text.push('\n');
        text.push_str(&loc(
            world,
            "charge-status-recharge",
            &[("seconds", LocArg::from(next as i64))],
        ));
    }
    Some(text)
}

fn welder(world: &mut GameWorld, item: Entity) -> Option<String> {
    let lit = world.get::<crate::welder::Welder>(item)?.enabled;
    let (fuel, capacity) = crate::welder::fuel_and_capacity(world, item);
    let status = loc(
        world,
        if lit {
            "welder-component-on-examine-welder-lit-message"
        } else {
            "welder-component-on-examine-welder-not-lit-message"
        },
        &[],
    );
    let quarter = capacity.float() / 4.0;
    Some(loc(
        world,
        "welder-component-on-examine-detailed-message",
        &[
            (
                "colorName",
                LocArg::from(if fuel.float() < quarter {
                    "darkorange"
                } else {
                    "orange"
                }),
            ),
            ("fuelLeft", LocArg::from(fuel.to_string())),
            ("fuelCapacity", LocArg::from(capacity.to_string())),
            ("status", LocArg::from(status)),
        ],
    ))
}

fn injector(world: &mut GameWorld, item: Entity) -> Option<String> {
    let comp = world.get::<crate::injector::Injector>(item)?.clone();
    let soln = crate::solution_container::try_get_solution(world, item, &comp.solution_name)?;
    let mode = crate::injector::active_mode(world, item)?;
    let solution = crate::solution_container::solution(world, soln)?;
    let (volume, max) = (solution.volume.to_string(), solution.max_volume.to_string());
    let mode_name = loc(world, &mode.name, &[]);
    match comp.current_transfer_amount {
        Some(amount) if mode.transfer_amounts.len() > 1 => Some(loc(
            world,
            "injector-volume-transfer-label",
            &[
                ("currentVolume", LocArg::from(volume)),
                ("totalVolume", LocArg::from(max)),
                ("modeString", LocArg::from(mode_name)),
                ("transferVolume", LocArg::from(amount.to_string())),
            ],
        )),
        _ => Some(loc(
            world,
            "injector-volume-label",
            &[
                ("currentVolume", LocArg::from(volume)),
                ("totalVolume", LocArg::from(max)),
                ("modeString", LocArg::from(mode_name)),
            ],
        )),
    }
}

fn timer(world: &mut GameWorld, item: Entity) -> Option<String> {
    let comp = world.get::<crate::trigger::TimerTrigger>(item)?;
    if !comp.examinable {
        return Some(loc(world, "timer-trigger-status-delay-unknown", &[]));
    }
    let delay = format!("{:.2}", comp.delay.as_secs_f64());
    Some(loc(
        world,
        "timer-trigger-status-delay",
        &[("delay", LocArg::from(delay))],
    ))
}

/// Панель строк над руками.
#[derive(Component)]
struct ItemStatusPanel;

/// Показанное: на каждую руку с предметом — имя и строки.
#[derive(Default, PartialEq)]
struct Shown(Vec<Vec<String>>);

fn sync_panel(
    mut commands: Commands,
    mut game: ResMut<Game>,
    kinds: Res<ItemStatusKinds>,
    style: Res<UiStyle>,
    mut shown: Local<Shown>,
    panels: Query<Entity, With<ItemStatusPanel>>,
) {
    let world = &mut game.0;
    let user = world.get_resource::<ClientNet>().and_then(|n| n.attached);
    let mut now = Shown::default();
    if let Some(user) = user
        && let Some(hands) = world.get::<Hands>(user).map(|h| h.sorted_hands.clone())
    {
        for name in hands {
            let Some(item) = world.held_item(user, &name) else {
                now.0.push(Vec::new());
                continue;
            };
            let mut lines = vec![world.entity_name(item)];
            lines.extend(status_lines(world, &kinds.0, item));
            now.0.push(lines);
        }
    }
    if now == *shown {
        return;
    }
    for panel in &panels {
        commands.entity(panel).despawn();
    }
    let panel = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                bottom: Val::Px(84.0),
                width: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::End,
                column_gap: Val::Px(12.0),
                ..default()
            },
            ItemStatusPanel,
        ))
        .id();
    for lines in &now.0 {
        let column = commands
            .spawn((
                ChildOf(panel),
                Node {
                    min_width: Val::Px(64.0),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ))
            .id();
        for line in lines {
            commands.spawn((ChildOf(column), style.text(line.clone(), 11.0)));
        }
    }
    *shown = now;
}

/// Строка предмета над руками.
pub struct ItemStatusPlugin;

impl Plugin for ItemStatusPlugin {
    fn build(&self, app: &mut App) {
        let mut kinds = app
            .world_mut()
            .get_resource_or_insert_with(ItemStatusKinds::default);
        for kind in [gps, stack, charges, welder, injector, timer] as [ItemStatusFn; 6] {
            kinds.register(kind);
        }
        app.add_systems(Update, sync_panel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuses_come_from_the_item_components() {
        let mut world = crate::testing::world_with("");
        let item = world
            .spawn((
                timer_from("{examinable: true, delay: 2.5}"),
                crate::gps::HandheldGps::default(),
            ))
            .id();
        let kinds: Vec<ItemStatusFn> = vec![gps, timer, stack];
        let lines = status_lines(&mut world, &kinds, item);
        assert_eq!(
            lines,
            vec![
                "handheld-gps-coordinates-title".to_owned(),
                "timer-trigger-status-delay".to_owned()
            ]
        );
    }

    fn timer_from(yaml: &str) -> crate::trigger::TimerTrigger {
        astrocore_data::from_node(&astrocore_data::parse_yaml(yaml).unwrap()).unwrap()
    }
}
