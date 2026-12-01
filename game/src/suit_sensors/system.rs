//! Датчики костюмов: случайный режим при появлении (чаще жизненные показатели), станция по
//! гриду или по месту появления игрока; носитель — надевший одежду в её слот или
//! существо-контейнер; ЭМИ выключает датчик и запирает управление до конца выключения;
//! глаголы смены режима (на другом — с задержкой); состояние для мониторинга по режиму:
//! жив ли, урон и порог крита, место на гриде. Образец — `SharedSuitSensorSystem`
//! SS14 @ 2f4a2aad.
//!
//! Как в SS14: на другом режим меняют, только если он не может действовать сам.

use astrocore_ecs::{EventWorldExt, GameTime, MapInit};
use astrocore_loc::LocArg;
use astrocore_map::{EntGotInsertedIntoContainer, EntGotRemovedFromContainer, TransformWorldExt};
use astrocore_net::NetEntity;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{SuitSensor, SuitSensorChangeDoAfter, SuitSensorMode, SuitSensorStatus};
use crate::action_blocker::ActionBlockerWorldExt;
use crate::damage::DamageableWorldExt;
use crate::do_after::{DoAfterArgs, DoAfterDone, DoAfterWorldExt};
use crate::examine::{Examined, loc};
use crate::inventory::{Clothing, Equipped, SlotFlags, Unequipped};
use crate::mobs::{MobState, MobStateWorldExt};
use crate::popups::{PopupType, PopupWorldExt};
use crate::verbs::{GetVerbs, Verb, VerbKind};

/// Категория глаголов (`VerbCategory.SetSensor`).
const SET_SENSOR_CATEGORY: &str = "verb-categories-set-sensor";

/// Станция датчика (`CheckSensorAssignedStation`): без станции и вне грида — нет.
pub fn check_sensor_assigned_station(world: &mut World, sensor: Entity) -> bool {
    let has_station = world
        .get::<SuitSensor>(sensor)
        .is_some_and(|s| s.station_id.is_some());
    let on_grid = world
        .get::<astrocore_map::Transform>(sensor)
        .and_then(astrocore_map::Transform::grid)
        .is_some();
    if !has_station && !on_grid {
        return false;
    }
    let station = crate::stations::owning_station(world, sensor);
    if let Some(mut comp) = world.get_mut::<SuitSensor>(sensor) {
        comp.station_id = station;
    }
    station.is_some()
}

fn on_map_init(world: &mut World, sensor: Entity) {
    let station = crate::stations::owning_station(world, sensor);
    let now = world
        .get_resource::<GameTime>()
        .map(GameTime::cur_time)
        .unwrap_or_default();
    let random = world
        .get::<SuitSensor>(sensor)
        .is_some_and(|s| s.random_mode);
    // Чаще высокие режимы, кроме координат.
    let mode = random.then(|| {
        use SuitSensorMode::*;
        let modes = [
            SensorOff,
            SensorBinary,
            SensorBinary,
            SensorVitals,
            SensorVitals,
            SensorVitals,
            SensorCords,
            SensorCords,
        ];
        crate::random::random(world).pick(&modes).copied()
    });
    let Some(mut comp) = world.get_mut::<SuitSensor>(sensor) else {
        return;
    };
    if comp.station_id.is_none() {
        comp.station_id = station;
    }
    if let Some(Some(mode)) = mode {
        comp.mode = mode;
    }
    comp.next_update = now;
}

/// Датчики во всём, что несёт появившийся игрок (`RecursiveSensor`).
fn recursive_sensor(world: &mut World, entity: Entity, station: Entity) {
    let children: Vec<Entity> = world
        .get::<bevy_ecs::hierarchy::Children>(entity)
        .map(|c| c.iter().copied().collect())
        .unwrap_or_default();
    for child in children {
        if let Some(mut sensor) = world.get_mut::<SuitSensor>(child) {
            sensor.station_id = Some(station);
        }
        recursive_sensor(world, child, station);
    }
}

/// Задать режим (`SetSensor`); `user` видит сообщение.
pub fn set_sensor(world: &mut World, sensor: Entity, mode: SuitSensorMode, user: Option<Entity>) {
    let Some(mut comp) = world.get_mut::<SuitSensor>(sensor) else {
        return;
    };
    comp.mode = mode;
    if let Some(user) = user {
        let name = loc(world, mode.name_key(), &[]);
        let text = loc(
            world,
            "suit-sensor-mode-state",
            &[("mode", LocArg::from(name))],
        );
        world.popup_entity_for(&text, sensor, user, PopupType::Small);
    }
}

/// Сменить режим (`TrySetSensor`): свой — сразу, на другом — с задержкой.
pub fn try_set_sensor(
    world: &mut World,
    sensor: Entity,
    mode: SuitSensorMode,
    user: Entity,
) -> bool {
    let Some(comp) = world.get::<SuitSensor>(sensor).cloned() else {
        return false;
    };
    if comp.user.is_none() || comp.user == Some(user) {
        set_sensor(world, sensor, mode, Some(user));
    } else {
        let mut args = DoAfterArgs::new(
            user,
            f64::from(comp.sensors_time),
            Some(sensor),
            None,
            Some(sensor),
        );
        args.break_on_move = true;
        args.break_on_damage = true;
        world.try_start_do_after(args, SuitSensorChangeDoAfter { mode });
    }
    true
}

/// Режим всех датчиков в одежде существа (`SetAllSensors`).
pub fn set_all_sensors(world: &mut World, target: Entity, mode: SuitSensorMode, slots: SlotFlags) {
    for item in crate::inventory::worn_items(world, target, slots) {
        if world.get::<SuitSensor>(item).is_some() {
            set_sensor(world, item, mode, None);
        }
    }
}

/// Название отдела по прототипу.
fn department_name(world: &World, department: &str) -> String {
    let key = world
        .get_resource::<astrocore_prototypes::Prototypes>()
        .and_then(|p| p.resolved_node("department", department))
        .and_then(|n| n.get("name"))
        .and_then(astrocore_data::DataNode::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| department.to_owned());
    loc(world, &key, &[])
}

/// Состояние датчика (`GetSensorState`): нет, если выключен, никто не носит, носитель не
/// существо или датчик вне грида.
pub fn sensor_state(world: &World, sensor: Entity) -> Option<SuitSensorStatus> {
    let comp = world.get::<SuitSensor>(sensor)?;
    let transform = world.get::<astrocore_map::Transform>(sensor)?;
    let user = comp.user?;
    if comp.mode == SuitSensorMode::SensorOff
        || world.get::<crate::mobs::MobStateComponent>(user).is_none()
        || transform.grid().is_none()
    {
        return None;
    }
    let mut name = loc(world, "suit-sensor-component-unknown-name", &[]);
    let mut job = loc(world, "suit-sensor-component-unknown-job", &[]);
    let mut job_icon = "JobIconNoId".to_owned();
    let mut job_departments = Vec::new();
    if let Some(card) =
        crate::access::find_id_card(world, user).and_then(|c| world.get::<crate::access::IdCard>(c))
    {
        if let Some(full) = &card.full_name {
            name.clone_from(full);
        }
        if let Some(title) = &card.job_title {
            job = loc(world, title, &[]);
        }
        if let Some(icon) = &card.job_icon {
            job_icon.clone_from(icon);
        }
        job_departments = card
            .job_departments
            .iter()
            .map(|d| department_name(world, d))
            .collect();
    }
    let is_alive =
        world.get::<crate::mobs::MobStateComponent>(user).is_some() && !world.is_mob_dead(user);
    let total_damage = world.total_damage(user).int();
    let threshold = world
        .threshold_for_state(user, MobState::Critical)
        .map(crate::fixed_point::FixedPoint2::int);
    let mut status = SuitSensorStatus {
        timestamp: std::time::Duration::ZERO,
        suit_sensor_uid: world.get::<NetEntity>(sensor).copied()?,
        owner_uid: world.get::<NetEntity>(user).copied()?,
        name,
        job,
        job_icon,
        job_departments,
        is_alive: false,
        total_damage: None,
        total_damage_threshold: None,
        coordinates: None,
    };
    match comp.mode {
        SuitSensorMode::SensorOff => {}
        SuitSensorMode::SensorBinary => status.is_alive = is_alive,
        SuitSensorMode::SensorVitals => {
            status.is_alive = is_alive;
            status.total_damage = Some(total_damage);
            status.total_damage_threshold = threshold;
        }
        SuitSensorMode::SensorCords => {
            status.is_alive = is_alive;
            status.total_damage = Some(total_damage);
            status.total_damage_threshold = threshold;
            let grid = transform.grid();
            let at = world.world_transform(sensor);
            status.coordinates = match (grid, at) {
                (Some(grid), Some(at)) => world.world_transform(grid).and_then(|grid_at| {
                    let local = grid_at.to_local(at.position);
                    Some((world.get::<NetEntity>(grid).copied()?, (local.x, local.y)))
                }),
                _ => None,
            };
        }
    }
    Some(status)
}

fn verbs(world: &mut World, sensor: Entity, event: &mut GetVerbs) {
    if event.kind != VerbKind::Other {
        return;
    }
    let Some(comp) = world.get::<SuitSensor>(sensor).cloned() else {
        return;
    };
    if comp.controls_locked || !event.can_interact || !event.can_access {
        return;
    }
    let user = event.user;
    if let Some(wearer) = comp.user
        && user != wearer
        && world.can_interact(wearer, None)
    {
        return;
    }
    for mode in SuitSensorMode::ALL {
        let text = loc(world, mode.name_key(), &[]);
        let mut verb = Verb::new(VerbKind::Other, text, move |world| {
            try_set_sensor(world, sensor, mode, user);
        });
        verb.message = Some(loc(world, mode.description_key(), &[]));
        verb.disabled = comp.mode == mode;
        verb.priority = -(mode as i32);
        verb.category = Some(SET_SENSOR_CATEGORY.into());
        event.verbs.push(verb);
    }
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<SuitSensor, MapInit>(|world, sensor, _| on_map_init(world, sensor));
    world.subscribe_broadcast::<crate::game_ticker::PlayerSpawnComplete>(|world, event| {
        if let Some(station) = event.station {
            let mob = event.mob;
            recursive_sensor(world, mob, station);
        }
    });
    world.subscribe::<SuitSensor, Equipped>(|world, sensor, event| {
        let fits = world
            .get::<Clothing>(sensor)
            .is_some_and(|c| c.slots.intersects(event.slot_flags));
        if !fits {
            return;
        }
        let wearer = event.wearer;
        if let Some(mut comp) = world.get_mut::<SuitSensor>(sensor) {
            comp.user = Some(wearer);
        }
    });
    world.subscribe::<SuitSensor, Unequipped>(|world, sensor, event| {
        let fits = world
            .get::<Clothing>(sensor)
            .is_some_and(|c| c.slots.intersects(event.slot_flags));
        if !fits {
            return;
        }
        if let Some(mut comp) = world.get_mut::<SuitSensor>(sensor) {
            comp.user = None;
        }
    });
    world.subscribe::<SuitSensor, crate::emp::EmpPulse>(|world, sensor, event| {
        event.affected = true;
        event.disabled = true;
        let Some(comp) = world.get::<SuitSensor>(sensor).cloned() else {
            return;
        };
        if let Some(mut stored) = world.get_mut::<SuitSensor>(sensor) {
            stored.previous_mode = comp.mode;
        }
        set_sensor(world, sensor, SuitSensorMode::SensorOff, None);
        if let Some(mut stored) = world.get_mut::<SuitSensor>(sensor) {
            stored.previous_controls_locked = stored.controls_locked;
            stored.controls_locked = true;
        }
    });
    world.subscribe::<SuitSensor, crate::emp::EmpDisabledRemoved>(|world, sensor, _| {
        let Some(comp) = world.get::<SuitSensor>(sensor).cloned() else {
            return;
        };
        set_sensor(world, sensor, comp.previous_mode, None);
        if let Some(mut stored) = world.get_mut::<SuitSensor>(sensor) {
            stored.controls_locked = comp.previous_controls_locked;
        }
    });
    world.subscribe::<SuitSensor, Examined>(|world, sensor, event| {
        if !event.is_in_details_range {
            return;
        }
        let Some(mode) = world.get::<SuitSensor>(sensor).map(|s| s.mode) else {
            return;
        };
        let text = loc(world, mode.examine_key(), &[]);
        event.push_markup(text, 0);
    });
    world.subscribe::<SuitSensor, GetVerbs>(verbs);
    world.subscribe::<SuitSensor, EntGotInsertedIntoContainer>(|world, sensor, event| {
        let matches = world
            .get::<SuitSensor>(sensor)
            .is_some_and(|s| s.activation_container.as_deref() == Some(&*event.container));
        if !matches {
            return;
        }
        let owner = event.owner;
        if let Some(mut comp) = world.get_mut::<SuitSensor>(sensor) {
            comp.user = Some(owner);
        }
    });
    world.subscribe::<SuitSensor, EntGotRemovedFromContainer>(|world, sensor, event| {
        let matches = world
            .get::<SuitSensor>(sensor)
            .is_some_and(|s| s.activation_container.as_deref() == Some(&*event.container));
        if !matches {
            return;
        }
        if let Some(mut comp) = world.get_mut::<SuitSensor>(sensor) {
            comp.user = None;
        }
    });
    world.subscribe::<SuitSensor, DoAfterDone<SuitSensorChangeDoAfter>>(|world, sensor, event| {
        if event.handled || event.cancelled {
            return;
        }
        let (mode, user) = (event.event.mode, event.user);
        set_sensor(world, sensor, mode, Some(user));
    });
}
