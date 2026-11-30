use astrocore_ecs::{EventWorldExt, GameTime};

use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: entity
  id: Charged
  components:
  - type: LimitedCharges
    maxCharges: 3
- type: entity
  id: Recharging
  components:
  - type: LimitedCharges
    maxCharges: 3
  - type: AutoRecharge
    rechargeDuration: 10
- type: entity
  id: Empty
  components:
  - type: LimitedCharges
    lastCharges: -1
"#;

fn advance(world: &mut World, seconds: u32) {
    let rate = u32::from(world.resource::<GameTime>().tick_rate);
    world.resource_mut::<GameTime>().tick.0 += rate * seconds;
}

#[test]
fn map_init_fills_and_uses_charges() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let item = spawn_at(&mut world, "Charged", grid, 1, 1);
    assert_eq!(current_charges(&world, item), 3);
    assert!(try_use_charges(&mut world, item, 2));
    assert!(!try_use_charges(&mut world, item, 2));
    assert!(try_use_charge(&mut world, item));
    assert!(is_empty(&world, item));
    assert!(!try_use_charge(&mut world, item));
    // `-1` — ноль зарядов при запуске карты.
    let empty = spawn_at(&mut world, "Empty", grid, 2, 1);
    assert!(is_empty(&world, empty));
    // Без компонента — `-1`, не пусто и тратить нечего.
    let plain = world.spawn_empty().id();
    assert_eq!(current_charges(&world, plain), -1);
    assert!(!is_empty(&world, plain));
    assert!(!try_use_charge(&mut world, plain));
    // Полное исцеление возвращает заряды.
    world.raise(item, &mut Rejuvenate);
    assert_eq!(current_charges(&world, item), 3);
}

#[test]
fn auto_recharge_restores_over_time() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let item = spawn_at(&mut world, "Recharging", grid, 1, 1);
    assert!(try_use_charges(&mut world, item, 3));
    assert_eq!(current_charges(&world, item), 0);
    advance(&mut world, 4);
    assert_eq!(current_charges(&world, item), 0);
    assert!((next_recharge_time(&world, item) - 6.0).abs() < 1e-6);
    advance(&mut world, 6);
    assert_eq!(current_charges(&world, item), 1);
    advance(&mut world, 25);
    assert_eq!(current_charges(&world, item), 3);
    // С полного запаса отсчёт начинается заново.
    assert!(try_use_charge(&mut world, item));
    advance(&mut world, 9);
    assert_eq!(current_charges(&world, item), 2);
    advance(&mut world, 1);
    assert_eq!(current_charges(&world, item), 3);
}

#[test]
fn add_charges_creates_component_and_clamps() {
    let mut world = world_with(PROTOTYPES);
    let plain = world.spawn_empty().id();
    add_charges(&mut world, plain, 5);
    assert_eq!(current_charges(&world, plain), 3);
    set_charges(&mut world, plain, -4);
    assert_eq!(current_charges(&world, plain), 0);
    set_max_charges(&mut world, plain, 5);
    set_charges(&mut world, plain, 4);
    assert_eq!(current_charges(&world, plain), 4);
}
