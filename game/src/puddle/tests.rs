use astrocore_ecs::GameWorldExt;
use astrocore_map::{MapGrid, TileCoord};
use astrocore_net::AppearanceValue;

use super::*;
use crate::testing::{station, world_with};

pub(crate) const PROTOTYPES: &str = r##"
- type: edgeSpreader
  id: Puddle
  updatesPerSecond: 16
- type: reagent
  id: Water
  color: "#0000FF"
  evaporationSpeed: 1
- type: reagent
  id: Blood
  color: "#FF0000"
  standsout: true
- type: reagent
  id: Lube
  color: "#888888"
  friction: 0.1
  slipData:
    requiredSlipSpeed: 2
    superSlippery: true
- type: reagent
  id: Glue
  color: "#FFFFFF"
  viscosity: 0.5
- type: entity
  id: Puddle
  components:
  - type: Transform
    anchored: true
  - type: Physics
    bodyType: Static
  - type: Fixtures
    fixtures:
      slipFixture:
        shape: !type:PhysShapeAabb
          bounds: "-0.4,-0.4,0.4,0.4"
        hard: false
        layer: [ SlipLayer ]
  - type: Slippery
    staminaDamage: 0
    frictionStatusTime: 0
  - type: Puddle
  - type: Solution
    id: puddle
  - type: Appearance
  - type: ActiveEdgeSpreader
  - type: EdgeSpreader
    id: Puddle
  - type: StepTrigger
- type: entity
  id: PuddleSparkle
  components:
  - type: Transform
    anchored: true
  - type: EvaporationSparkle
"##;

pub(crate) fn n(value: i32) -> FixedPoint2 {
    FixedPoint2::new(value)
}

fn scene() -> (World, Entity) {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    (world, grid)
}

fn tile(world: &World, grid: Entity, x: i32, y: i32) -> TileRef {
    let coord = TileCoord::new(x, y, 0);
    TileRef {
        grid,
        coord,
        tile: world.get::<MapGrid>(grid).unwrap().tile(coord),
    }
}

fn spill(world: &mut World, grid: Entity, x: i32, y: i32, reagent: &str, amount: i32) -> Entity {
    let at = tile(world, grid, x, y);
    try_spill_at_tile(world, at, &Solution::of(reagent, n(amount)), false, true).unwrap()
}

fn run(world: &mut World, seconds: f32) {
    let rate = f32::from(world.resource::<GameTime>().tick_rate);
    for _ in 0..(seconds * rate).ceil() as u32 {
        world.run_tick();
    }
}

#[test]
fn spilling_twice_on_a_tile_fills_one_puddle() {
    let (mut world, grid) = scene();
    let first = spill(&mut world, grid, 5, 5, "Blood", 10);
    let second = spill(&mut world, grid, 5, 5, "Blood", 5);
    assert_eq!(first, second);
    assert_eq!(current_volume(&mut world, first), n(15));
    assert_eq!(
        puddle_at(&world, grid, TileCoord::new(5, 5, 0)),
        Some(first)
    );
    // Вид: доля переполнения и цвет крови.
    assert_eq!(
        world.appearance(first, PUDDLE_CURRENT_VOLUME),
        Some(&AppearanceValue::Float(0.3))
    );
}

#[test]
fn overflow_spreads_to_free_neighbours() {
    let (mut world, grid) = scene();
    let source = spill(&mut world, grid, 5, 5, "Blood", 90);
    run(&mut world, 2.5);
    assert_eq!(current_volume(&mut world, source), n(50));
    let around: Vec<Entity> = [(5, 6), (5, 4), (6, 5), (4, 5)]
        .into_iter()
        .filter_map(|(x, y)| puddle_at(&world, grid, TileCoord::new(x, y, 0)))
        .collect();
    assert_eq!(around.len(), 4);
    let total = around.iter().fold(FixedPoint2::ZERO, |sum, p| {
        sum + current_volume(&mut world, *p)
    });
    assert_eq!(total, n(40));
}

#[test]
fn slipperiness_follows_the_reagents() {
    let (mut world, grid) = scene();
    // Малая лужа не скользит.
    let puddle = spill(&mut world, grid, 3, 3, "Lube", 10);
    assert!(
        !world
            .get::<crate::step_trigger::StepTrigger>(puddle)
            .unwrap()
            .active
    );
    spill(&mut world, grid, 3, 3, "Lube", 20);
    let trigger = world
        .get::<crate::step_trigger::StepTrigger>(puddle)
        .unwrap()
        .clone();
    assert!(trigger.active);
    assert!((trigger.required_triggered_speed - 2.0).abs() < 1e-6);
    let slip = world
        .get::<crate::slippery::Slippery>(puddle)
        .unwrap()
        .clone();
    assert!(slip.slip_data.super_slippery && slip.affects_sliding);
    assert!((slip.slip_data.slip_friction - 0.1).abs() < 1e-6);
    // Кровь без скользкости разбавляет: нужная скорость растёт к 5,5.
    spill(&mut world, grid, 3, 3, "Blood", 10);
    let required = world
        .get::<crate::step_trigger::StepTrigger>(puddle)
        .unwrap()
        .required_triggered_speed;
    assert!((required - (30.0 * 2.0 + 10.0 * 5.5) / 40.0).abs() < 1e-4);
}

#[test]
fn viscous_puddles_slow_and_water_evaporates_to_sparkles() {
    let (mut world, grid) = scene();
    let glue = spill(&mut world, grid, 2, 2, "Glue", 10);
    let slow = world
        .get::<crate::speed_modifier_contacts::SpeedModifierContacts>(glue)
        .unwrap()
        .clone();
    assert!((slow.walk_speed_modifier - 0.5).abs() < 1e-6);
    let water = spill(&mut world, grid, 8, 8, "Water", 2);
    assert!(world.get::<Evaporation>(water).is_some());
    run(&mut world, 3.5);
    assert!(world.get_entity(water).is_err());
    let sparkles = world
        .get::<MapGrid>(grid)
        .unwrap()
        .anchored_at(TileCoord::new(8, 8, 0))
        .iter()
        .any(|e| world.get::<EvaporationSparkle>(*e).is_some());
    assert!(sparkles);
}

#[test]
fn standout_reagents_show_through_the_color() {
    let (world, _) = scene();
    let catalog = crate::solution::reagents_of(&world);
    let mut mixed = Solution::of("Water", n(10));
    mixed.add_solution(&Solution::of("Blood", n(10)), &catalog);
    let color = puddle_color(&catalog, &mixed);
    // Половина крови: от синего с 0,7 прозрачности к красному наполовину.
    assert!((color.r - 0.5).abs() < 1e-3);
    assert!((color.b - 0.5).abs() < 1e-3);
    assert!(can_fully_evaporate(&catalog, &Solution::of("Water", n(3))));
    assert!(!can_fully_evaporate(&catalog, &mixed));
}
