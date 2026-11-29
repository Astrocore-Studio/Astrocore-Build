use astrocore_ecs::LifecycleWorldExt;

use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: entity
  id: StatusEffectDrunk
  components:
  - type: StatusEffect
    whitelist:
      components:
      - MobState
  - type: DrunkStatusEffect
- type: entity
  id: Mob
  components:
  - type: MobState
- type: entity
  parent: Mob
  id: Lightweight
  components:
  - type: LightweightDrunk
"#;

fn remaining(world: &World, entity: Entity) -> f64 {
    let now = world.resource::<astrocore_ecs::GameTime>().cur_time();
    let (_, end, _) = crate::status_effect::get_time(world, entity, DRUNK).expect("пьян");
    end.expect("со временем").saturating_sub(now).as_secs_f64()
}

#[test]
fn booze_adds_drunk_time_and_lightweights_get_four_times_more() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let mob = spawn_at(&mut world, "Mob", grid, 1, 1);
    let lightweight = spawn_at(&mut world, "Lightweight", grid, 2, 1);
    let effect = Drunk {
        booze_power: Duration::from_secs(3),
    };
    effect.apply(&mut world, mob, 2.0, None);
    effect.apply(&mut world, mob, 1.0, None);
    assert!((remaining(&world, mob) - 9.0).abs() < 1e-6);
    effect.apply(&mut world, lightweight, 1.0, None);
    assert!((remaining(&world, lightweight) - 12.0).abs() < 1e-6);
    assert!(crate::status_effect::has_effect_comp::<DrunkStatusEffect>(
        &world, mob
    ));
    try_remove_drunkenness_time(&mut world, mob, Duration::from_secs(4));
    assert!((remaining(&world, mob) - 5.0).abs() < 1e-6);
    try_remove_drunkenness(&mut world, mob);
    world.flush_deletions();
    assert!(!crate::status_effect::has_status_effect(&world, mob, DRUNK));
}
