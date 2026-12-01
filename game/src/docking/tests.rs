use std::f32::consts::FRAC_PI_2;

use astrocore_ecs::LifecycleWorldExt;
use astrocore_map::{MapWorldExt, Tile, TileCoord, TransformWorldExt};
use astrocore_math::{Angle, Vec2};

use super::*;
use crate::testing::{spawn_at, station, world_with};

pub(crate) const PROTOTYPES: &str = r#"
- type: entity
  id: TestDock
  components:
  - type: Docking
- type: entity
  id: TestPriorityDock
  components:
  - type: Docking
  - type: PriorityDock
    tag: DockEmergency
"#;

/// Шлюз в клетке грида, повёрнутый на `rotation` и закреплённый.
pub(crate) fn dock_at(
    world: &mut World,
    prototype: &str,
    grid: Entity,
    x: i32,
    y: i32,
    rotation: f32,
) -> Entity {
    let dock = spawn_at(world, prototype, grid, x, y);
    world.set_local_rotation(dock, Angle(rotation)).unwrap();
    assert!(world.anchor(dock));
    dock
}

/// Шаттл 4×3 тайла на отдельной карте.
pub(crate) fn shuttle(world: &mut World) -> Entity {
    let (map, _) = world.create_map(true);
    let grid = world.create_grid(map);
    world.set_tiles(
        grid,
        (0..4).flat_map(|x| (0..3).map(move |y| (TileCoord::new(x, y, 0), Tile::new(1)))),
    );
    grid
}

fn world() -> World {
    world_with(PROTOTYPES)
}

#[test]
fn shuttle_docks_flush_against_the_station_airlock() {
    let mut world = world();
    let station = station(&mut world);
    // Шлюз станции на западном краю смотрит на запад, шлюз шаттла — на восток.
    let station_dock = dock_at(&mut world, "TestDock", station, 0, 8, -FRAC_PI_2);
    let shuttle = shuttle(&mut world);
    let shuttle_dock = dock_at(&mut world, "TestDock", shuttle, 3, 1, FRAC_PI_2);
    let config = get_docking_config(&mut world, shuttle, station, None).unwrap();
    assert_eq!(config.docks, vec![(shuttle_dock, station_dock)]);
    assert_eq!(config.target_grid, station);
    assert!(config.angle.0.abs() < 1e-4);
    assert!(config.coordinates.position.distance(Vec2::new(-4.0, 7.0)) < 1e-4);
    assert_eq!(config.area, Box2::new(-4.0, 7.0, 0.0, 10.0));
}

#[test]
fn priority_dock_wins_and_more_pairs_beat_fewer() {
    let mut world = world();
    let station = station(&mut world);
    dock_at(&mut world, "TestDock", station, 0, 12, -FRAC_PI_2);
    dock_at(&mut world, "TestDock", station, 0, 13, -FRAC_PI_2);
    let priority = dock_at(&mut world, "TestPriorityDock", station, 0, 3, -FRAC_PI_2);
    let shuttle = shuttle(&mut world);
    dock_at(&mut world, "TestDock", shuttle, 3, 1, FRAC_PI_2);
    dock_at(&mut world, "TestDock", shuttle, 3, 2, FRAC_PI_2);
    // Без тега — где совпало больше шлюзов.
    let config = get_docking_config(&mut world, shuttle, station, None).unwrap();
    assert_eq!(config.docks.len(), 2);
    assert!(!is_config_priority(&world, &config, Some("DockEmergency")));
    // С тегом — приоритетный шлюз, даже с одной парой.
    let config = get_docking_config(&mut world, shuttle, station, Some("DockEmergency")).unwrap();
    assert!(
        config
            .docks
            .iter()
            .any(|(_, grid_dock)| *grid_dock == priority)
    );
    assert!(is_config_priority(&world, &config, Some("DockEmergency")));
}

#[test]
fn shuttle_never_lands_on_station_tiles_or_other_grids() {
    let mut world = world();
    let station = station(&mut world);
    // Шлюз посреди станции: шаттл лёг бы на её тайлы.
    dock_at(&mut world, "TestDock", station, 8, 8, -FRAC_PI_2);
    let shuttle = shuttle(&mut world);
    dock_at(&mut world, "TestDock", shuttle, 3, 1, FRAC_PI_2);
    assert!(get_docking_config(&mut world, shuttle, station, None).is_none());

    // Шлюз на краю, но место занято другим гридом.
    let mut world = self::world();
    let station = crate::testing::station(&mut world);
    dock_at(&mut world, "TestDock", station, 0, 8, -FRAC_PI_2);
    let map = world
        .get::<Transform>(station)
        .and_then(Transform::map)
        .unwrap();
    let blocker = world.create_grid(map);
    world.set_tile(blocker, TileCoord::new(-3, 8, 0), Tile::new(1));
    let shuttle = self::shuttle(&mut world);
    dock_at(&mut world, "TestDock", shuttle, 3, 1, FRAC_PI_2);
    assert!(get_docking_config(&mut world, shuttle, station, None).is_none());
}

#[test]
fn docking_links_airlocks_until_undocked() {
    let mut world = world();
    let station = station(&mut world);
    let station_dock = dock_at(&mut world, "TestDock", station, 0, 8, -FRAC_PI_2);
    let shuttle = shuttle(&mut world);
    let shuttle_dock = dock_at(&mut world, "TestDock", shuttle, 3, 1, FRAC_PI_2);
    dock(&mut world, shuttle_dock, station_dock);
    assert_eq!(
        world.get::<Docking>(station_dock).unwrap().docked_with,
        Some(shuttle_dock)
    );
    // Занятые шлюзы для новой стыковки не годятся.
    assert!(get_docking_config(&mut world, shuttle, station, None).is_none());
    undock_docks(&mut world, shuttle);
    assert_eq!(
        world.get::<Docking>(station_dock).unwrap().docked_with,
        None
    );
    assert_eq!(
        world.get::<Docking>(shuttle_dock).unwrap().docked_with,
        None
    );
    // Удалённый шлюз расстыковывает пару.
    dock(&mut world, shuttle_dock, station_dock);
    world.delete_entity(shuttle_dock);
    assert_eq!(
        world.get::<Docking>(station_dock).unwrap().docked_with,
        None
    );
}

#[test]
fn angle_points_from_station_to_shuttle() {
    let mut world = world();
    let station = station(&mut world);
    let map = world
        .get::<Transform>(station)
        .and_then(Transform::map)
        .unwrap();
    let shuttle = shuttle(&mut world);
    world
        .set_coordinates(
            shuttle,
            EntityCoordinates::new(map, Vec2::new(-20.0, 7.0)),
            None,
        )
        .unwrap();
    let angle = get_angle(&mut world, shuttle, station).unwrap();
    assert_eq!(angle.direction(), astrocore_math::Direction::West);
}

#[test]
fn docking_welds_the_grids_and_undocking_releases_them() {
    use astrocore_ecs::EventWorldExt;
    use astrocore_physics::JointWorldExt;
    #[derive(bevy_ecs::resource::Resource, Default)]
    struct Log(Vec<&'static str>);
    let mut world = world();
    world.init_resource::<Log>();
    world.subscribe_broadcast::<DockEvent>(|world, _| world.resource_mut::<Log>().0.push("dock"));
    world.subscribe_broadcast::<UndockEvent>(|world, _| {
        world.resource_mut::<Log>().0.push("undock")
    });
    let station = station(&mut world);
    let station_dock = dock_at(&mut world, "TestDock", station, 0, 8, -FRAC_PI_2);
    let shuttle = shuttle(&mut world);
    let shuttle_dock = dock_at(&mut world, "TestDock", shuttle, 3, 1, FRAC_PI_2);
    let config = get_docking_config(&mut world, shuttle, station, None).unwrap();
    crate::shuttles::ftl_dock(&mut world, shuttle, &config);
    // Первым считается шлюз с меньшим номером.
    let first = station_dock.min(shuttle_dock);
    let id = world
        .get::<Docking>(shuttle_dock)
        .unwrap()
        .dock_joint_id
        .clone()
        .unwrap();
    assert_eq!(id, format!("{DOCKING_JOINT}{}", first.to_bits()));
    let joint = world.joint(shuttle, &id).unwrap().clone();
    let (station_anchor, shuttle_anchor) = if first == station_dock {
        assert_eq!((joint.body_a, joint.body_b), (station, shuttle));
        (joint.anchor_a, joint.anchor_b)
    } else {
        assert_eq!((joint.body_a, joint.body_b), (shuttle, station));
        (joint.anchor_b, joint.anchor_a)
    };
    assert!(joint.collide_connected);
    // Крепление — на полтайла перед шлюзами: обе точки на стыке.
    assert!(
        station_anchor.distance(Vec2::new(0.0, 8.5)) < 1e-4,
        "{station_anchor:?}"
    );
    assert!(
        shuttle_anchor.distance(Vec2::new(4.0, 1.5)) < 1e-4,
        "{shuttle_anchor:?}"
    );
    assert!(joint.weld().unwrap().stiffness > 0.0);
    assert_eq!(world.resource::<Log>().0, ["dock"]);
    // Состыкованная дверь не закрывается сама.
    let mut auto_close = crate::doors::BeforeDoorAutoClose::default();
    world.raise(shuttle_dock, &mut auto_close);
    assert!(auto_close.cancelled);
    // Открепили шлюз — расстыковка, сочленение снято.
    assert!(can_undock(&world, shuttle_dock));
    world.unanchor(shuttle_dock);
    assert_eq!(
        world.get::<Docking>(station_dock).unwrap().docked_with,
        None
    );
    assert!(world.joint(station, &id).is_none());
    assert!(world.joint(shuttle, &id).is_none());
    assert_eq!(world.resource::<Log>().0, ["dock", "undock"]);
    assert!(!can_undock(&world, shuttle_dock));
}

#[test]
fn ports_dock_only_flush_and_face_to_face() {
    let mut world = world();
    let station = station(&mut world);
    let station_dock = dock_at(&mut world, "TestDock", station, 0, 8, -FRAC_PI_2);
    let shuttle = shuttle(&mut world);
    let shuttle_dock = dock_at(&mut world, "TestDock", shuttle, 3, 1, FRAC_PI_2);
    // Шаттл на другой карте — нельзя.
    assert!(!can_dock_ports(&world, shuttle_dock, station_dock));
    let config = get_docking_config(&mut world, shuttle, station, None).unwrap();
    crate::shuttles::ftl_dock(&mut world, shuttle, &config);
    // Состыкованные — заняты.
    assert!(!can_dock_ports(&world, shuttle_dock, station_dock));
    undock(&mut world, shuttle_dock);
    assert!(can_dock_ports(&world, shuttle_dock, station_dock));
    // Шлюз, повёрнутый в сторону, — нельзя.
    world.set_local_rotation(shuttle_dock, Angle(0.0)).unwrap();
    assert!(!can_dock_ports(&world, shuttle_dock, station_dock));
    // По местам и углам: 1,2 м и 15°; восток — угол π/2.
    let map = station;
    let east = Angle(FRAC_PI_2);
    let west = Angle(-FRAC_PI_2);
    assert!(can_dock_at(
        map,
        Vec2::ZERO,
        east,
        map,
        Vec2::new(1.0, 0.0),
        west
    ));
    assert!(can_dock_at(
        map,
        Vec2::ZERO,
        Angle(FRAC_PI_2 + 0.2),
        map,
        Vec2::new(1.0, 0.0),
        west
    ));
    assert!(!can_dock_at(
        map,
        Vec2::ZERO,
        Angle(FRAC_PI_2 + 0.3),
        map,
        Vec2::new(1.0, 0.0),
        west
    ));
    assert!(!can_dock_at(
        map,
        Vec2::ZERO,
        east,
        map,
        Vec2::new(1.3, 0.0),
        west
    ));
}

#[test]
fn docks_from_the_map_file_redock_and_save_their_pair() {
    use astrocore_map::{MapLoaded, MapPreserved, MapSaveOptions, MapSaveWorldExt};
    use astrocore_physics::JointWorldExt;
    use std::collections::HashMap;
    let mut world = world();
    let station = station(&mut world);
    let station_dock = dock_at(&mut world, "TestDock", station, 0, 8, -FRAC_PI_2);
    // Шаттл на карте станции.
    let map = world.get::<Transform>(station).unwrap().map().unwrap();
    let shuttle = world.create_grid(map);
    world.set_tiles(
        shuttle,
        (0..4).flat_map(|x| (0..3).map(move |y| (TileCoord::new(x, y, 0), Tile::new(1)))),
    );
    world
        .set_coordinates(
            shuttle,
            EntityCoordinates::new(map, Vec2::new(-4.0, 7.0)),
            None,
        )
        .unwrap();
    let shuttle_dock = dock_at(&mut world, "TestDock", shuttle, 3, 1, FRAC_PI_2);
    // Как прочитано из файла: номера пар и имя сочленения.
    let preserved = |other: u32| MapPreserved {
        components: Vec::new(),
        missing: Vec::new(),
        fields: vec![(
            "Docking".into(),
            astrocore_data::parse_yaml(&format!("dockedWith: {other}\n"))
                .unwrap()
                .as_map()
                .unwrap()
                .clone(),
        )],
    };
    for (dock, other) in [(station_dock, 21), (shuttle_dock, 12)] {
        world.entity_mut(dock).insert(preserved(other));
        world.get_mut::<Docking>(dock).unwrap().dock_joint_id = Some("docking46345".into());
    }
    let loaded = MapLoaded {
        maps: Vec::new(),
        grids: vec![station, shuttle],
        uids: HashMap::from([(12, station_dock), (21, shuttle_dock)]),
    };
    map_file::adopt(&mut world, &loaded);
    assert_eq!(
        world.get::<Docking>(station_dock).unwrap().docked_with,
        Some(shuttle_dock)
    );
    assert_eq!(
        world.get::<Docking>(shuttle_dock).unwrap().docked_with,
        Some(station_dock)
    );
    assert!(world.joint(station.min(shuttle), "docking46345").is_some());
    // Сохранение пишет пару номерами сохранённого файла; расстыкованный — без пары.
    let save = |world: &mut World| {
        let mut save = world
            .save_map(
                map,
                MapSaveOptions {
                    allow_initialized: true,
                },
            )
            .unwrap();
        map_file::write_references(world, &mut save);
        save
    };
    let field = |save: &astrocore_map::MapSave, dock| {
        crate::device_network::tests::saved_field(save, dock, "Docking", "dockedWith")
            .and_then(|node| node.as_str().map(str::to_owned))
    };
    let saved = save(&mut world);
    assert_eq!(
        field(&saved, station_dock),
        Some(saved.uids[&shuttle_dock].to_string())
    );
    assert_eq!(
        field(&saved, shuttle_dock),
        Some(saved.uids[&station_dock].to_string())
    );
    undock_docks(&mut world, shuttle);
    let saved = save(&mut world);
    assert_eq!(field(&saved, station_dock), None);
    assert_eq!(field(&saved, shuttle_dock), None);
}
