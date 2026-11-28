use astrocore_ecs::GameWorldExt;

use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: entity
  id: Cell
  components:
  - type: Physics
  - type: Fixtures
    fixtures:
      fix1:
        shape: !type:PhysShapeCircle
          radius: 0.2
        layer: [ ItemMask ]
  - type: Battery
    maxCharge: 1000
    startingCharge: 1000
- type: entity
  id: ShieldedCell
  parent: Cell
  components:
  - type: EmpResistance
    strengthMultiplier: 0
- type: entity
  id: TestEmpGrenade
  components:
  - type: EmpOnTrigger
    range: 5
    energyConsumption: 400
    disableDuration: 10
"#;

#[test]
fn emp_drains_batteries_unless_shielded() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let cell = spawn_at(&mut world, "Cell", grid, 3, 3);
    let shielded = spawn_at(&mut world, "ShieldedCell", grid, 3, 4);
    let far = spawn_at(&mut world, "Cell", grid, 12, 3);
    let grenade = spawn_at(&mut world, "TestEmpGrenade", grid, 2, 3);
    world.run_tick();
    assert!(crate::trigger::trigger(&mut world, grenade, None, None));
    assert!((crate::battery::charge(&world, cell) - 600.0).abs() < 1e-3);
    assert_eq!(crate::battery::charge(&world, shielded), 1000.0);
    assert_eq!(crate::battery::charge(&world, far), 1000.0);
}

#[test]
fn disabled_wears_off() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let cell = spawn_at(&mut world, "Cell", grid, 3, 3);
    world.entity_mut(cell).insert(EmpDisabled {
        disabled_until: 0.5,
        effect_cooldown: 3.0,
        target_time: 0.0,
    });
    for _ in 0..30 {
        world.run_tick();
    }
    assert!(world.get::<EmpDisabled>(cell).is_none());
}
