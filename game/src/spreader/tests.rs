use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: edgeSpreader
  id: Goo
  updatesPerSecond: 4
- type: entity
  id: Goo
  components:
  - type: Transform
    anchored: true
  - type: EdgeSpreader
    id: Goo
- type: entity
  id: Wall
  components:
  - type: Transform
    anchored: true
  - type: Airtight
"#;

#[test]
fn neighbours_are_free_tiles_and_same_kind_spreaders_except_behind_walls() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let goo = spawn_at(&mut world, "Goo", grid, 5, 5);
    spawn_at(&mut world, "Goo", grid, 6, 5);
    spawn_at(&mut world, "Wall", grid, 5, 6);
    let (free, neighbors) = get_neighbors(&mut world, goo, "Goo");
    assert_eq!(neighbors.len(), 1);
    let mut coords: Vec<(i32, i32)> = free.iter().map(|t| (t.coord.x, t.coord.y)).collect();
    coords.sort();
    assert_eq!(coords, [(4, 5), (5, 4)]);
    // Край станции: за ним пусто.
    let edge = spawn_at(&mut world, "Goo", grid, 0, 0);
    let (free, _) = get_neighbors(&mut world, edge, "Goo");
    assert_eq!(free.len(), 2);
    // Исчезновение будит соседей.
    world.remove_comp::<ActiveEdgeSpreader>(goo);
    activate_spreadable_neighbors(&mut world, edge, Some((grid, TileCoord::new(5, 5, 0))));
    assert!(world.get::<ActiveEdgeSpreader>(goo).is_some());
}

#[test]
fn spreads_through_a_docked_airlock_onto_the_other_grid() {
    use crate::docking::tests::{PROTOTYPES as DOCKS, dock_at, shuttle};
    use std::f32::consts::FRAC_PI_2;
    let mut world = world_with(&format!("{PROTOTYPES}{DOCKS}"));
    let grid = station(&mut world);
    // Шлюз станции на западном краю смотрит на запад, шлюз шаттла — на восток.
    let station_dock = dock_at(&mut world, "TestDock", grid, 0, 8, -FRAC_PI_2);
    let other = shuttle(&mut world);
    let shuttle_dock = dock_at(&mut world, "TestDock", other, 3, 1, FRAC_PI_2);
    let goo = spawn_at(&mut world, "Goo", grid, 0, 8);
    let (free, _) = get_neighbors(&mut world, goo, "Goo");
    assert!(free.iter().all(|t| t.grid == grid), "{free:?}");
    crate::docking::dock(&mut world, station_dock, shuttle_dock);
    let (free, _) = get_neighbors(&mut world, goo, "Goo");
    let across: Vec<(i32, i32)> = free
        .iter()
        .filter(|t| t.grid == other)
        .map(|t| (t.coord.x, t.coord.y))
        .collect();
    assert_eq!(across, [(3, 1)]);
    assert_eq!(free.len(), 4);
}
