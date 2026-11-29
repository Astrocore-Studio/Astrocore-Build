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
