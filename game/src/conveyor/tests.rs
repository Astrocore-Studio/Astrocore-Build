use astrocore_ecs::GameWorldExt;
use astrocore_map::TransformWorldExt;
use astrocore_net::AppearanceWorldExt;

use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: entity
  id: Belt
  components:
  - type: Appearance
  - type: Physics
    bodyType: Static
  - type: Fixtures
    fixtures:
      conveyor:
        shape: !type:PolygonShape
          vertices:
          - -0.50,-0.50
          - 0.50,-0.50
          - 0.50,0.50
          - -0.50,0.50
        layer:
        - ConveyorMask
        hard: False
  - type: Conveyor
- type: entity
  id: Box
  components:
  - type: Item
  - type: Physics
    bodyType: Dynamic
  - type: Fixtures
    fixtures:
      fix1:
        shape: !type:PhysShapeCircle
          radius: 0.2
        density: 10
        mask: [ ItemMask ]
"#;

#[test]
fn belt_math_pulls_to_centerline_then_along() {
    let south = Angle::ZERO.to_world_vec();
    // На средней линии — вдоль ленты.
    assert_eq!(convey(south, 2.0, Vec2::ZERO), south * 2.0);
    // Сбоку — к середине с небольшим ходом вперёд.
    let v = convey(south, 2.0, Vec2::new(0.3, 0.0));
    assert!(v.x > 0.0 && (v.length() - 2.0).abs() < 1e-4);
    // Разгон не превышает цель.
    let fast = accelerate(Vec2::new(0.0, -3.0), south * 2.0, 20.0, 1.0 / 30.0);
    assert_eq!(fast, Vec2::new(0.0, -3.0));
    let slow = accelerate(Vec2::ZERO, south * 2.0, 20.0, 1.0 / 30.0);
    assert!(slow.y < 0.0 && slow.y > -2.0);
    assert_eq!(
        friction(0.2, 1.0 / 30.0, 5.0, Vec2::new(0.1, 0.0)),
        Vec2::new(0.1, 0.0)
    );
}

fn power(world: &mut World, belt: Entity, powered: bool) {
    world.raise(
        belt,
        &mut PowerChanged {
            powered,
            receiving: 0.0,
        },
    );
}

#[test]
fn running_belt_carries_items_and_stops_on_signal() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let belts: Vec<Entity> = (2..9)
        .map(|y| spawn_at(&mut world, "Belt", grid, 4, y))
        .collect();
    let item = spawn_at(&mut world, "Box", grid, 4, 7);
    for belt in &belts {
        power(&mut world, *belt, true);
        world.raise(
            *belt,
            &mut SignalReceived {
                port: "Forward".into(),
                trigger: None,
            },
        );
    }
    assert_eq!(
        world.appearance(belts[0], CONVEYOR_VISUALS),
        Some(&astrocore_net::AppearanceValue::Text("Forward".into()))
    );
    let start = world.map_coordinates(item).unwrap().position;
    for _ in 0..3 {
        world.run_tick();
    }
    for _ in 0..30 {
        world.run_tick();
    }
    let moved = world.map_coordinates(item).unwrap().position;
    // Угол 0 смотрит на юг: предмет едет вниз по Y.
    assert!(moved.y < start.y - 1.0, "{start} → {moved}");
    assert!(world.get::<Conveyed>(item).is_some_and(|c| c.conveying));
    // Без питания лента стоит, предмет перестаёт ехать.
    for belt in &belts {
        power(&mut world, *belt, false);
    }
    for _ in 0..30 {
        world.run_tick();
    }
    assert!(world.get::<Conveyed>(item).is_none());
    assert_eq!(
        world.appearance(belts[0], CONVEYOR_VISUALS),
        Some(&astrocore_net::AppearanceValue::Text("Off".into()))
    );
}
