use astrocore_ecs::{GameWorldExt, LifecycleWorldExt};
use astrocore_map::{TileDefinitions, TransformWorldExt};

use super::*;
use crate::puddle::tests::PROTOTYPES as PUDDLES;
use crate::testing::{spawn_at, station, world_with};
use crate::xeno_artifact::{activate_node, create_node};

const EXTRA: &str = r#"
- type: damageType
  id: Blunt
  name: damage-type-blunt
- type: entity
  id: NoTrigger
- type: entity
  id: Artifact
  components:
  - type: XenoArtifact
    isGenerationRequired: false
  - type: Physics
    bodyType: Dynamic
  - type: Fixtures
    fixtures:
      fix1:
        shape: !type:PhysShapeCircle
          radius: 0.3
        density: 10
        hard: true
        mask: [ ItemMask ]
- type: entity
  id: Stone
  components:
  - type: Item
- type: entity
  id: EffectJunk
  components:
  - type: XenoArtifactNode
  - type: XAEApplyComponents
    applyIfAlreadyHave: true
    refreshOnReactivate: true
    components:
    - type: EntityTableSpawner
      deleteSpawnerAfterSpawn: false
      table:
        id: Stone
    - type: NotPortedYet
- type: entity
  id: EffectHurt
  components:
  - type: XenoArtifactNode
  - type: XAEDamageInArea
    radius: 3
    damage:
      types:
        Blunt: 10
    whitelist:
      components:
      - MobState
- type: entity
  id: EffectPuddle
  components:
  - type: XenoArtifactNode
  - type: XAECreatePuddle
    replaceDescription: true
    chemAmount:
      min: 1
      max: 1
    chemicalSolution:
      maxVol: 50
    possibleChemicals:
    - Water
- type: entity
  id: EffectFoam
  components:
  - type: XenoArtifactNode
  - type: XAEFoam
    replaceDescription: true
    reagents:
    - Water
- type: entity
  id: EffectBlink
  components:
  - type: XenoArtifactNode
  - type: XAERandomTeleportInvoker
- type: entity
  id: EffectShuffle
  components:
  - type: XenoArtifactNode
  - type: XAEShuffle
- type: entity
  id: EffectPhasing
  components:
  - type: XenoArtifactNode
  - type: XAERemoveCollision
- type: entity
  id: EffectCharge
  components:
  - type: XenoArtifactNode
  - type: XAEChargeBattery
- type: entity
  id: EffectKnock
  components:
  - type: XenoArtifactNode
  - type: XAEKnock
- type: entity
  id: EffectGas
  components:
  - type: XenoArtifactNode
  - type: XAECreateGas
    gases:
      Plasma: 50
- type: entity
  id: EffectCold
  components:
  - type: XenoArtifactNode
  - type: XAETemperature
    targetTemp: 100
    spawnTemp: 50
- type: entity
  id: Mob
  components:
  - type: MobState
  - type: Damageable
  - type: Injurable
  - type: Physics
    bodyType: Dynamic
  - type: Fixtures
    fixtures:
      fix1:
        shape: !type:PhysShapeCircle
          radius: 0.3
        density: 10
        mask: [ ItemMask ]
- type: entity
  id: Cell
  components:
  - type: Battery
    maxCharge: 100
  - type: Physics
    bodyType: Dynamic
  - type: Fixtures
    fixtures:
      fix1:
        shape: !type:PhysShapeCircle
          radius: 0.3
        density: 10
        mask: [ ItemMask ]
- type: entity
  id: Locker
  components:
  - type: Lock
  - type: Physics
    bodyType: Dynamic
  - type: Fixtures
    fixtures:
      fix1:
        shape: !type:PhysShapeCircle
          radius: 0.3
        density: 10
        mask: [ ItemMask ]
"#;

fn setup(effect: &str) -> (World, Entity, Entity, Entity) {
    let mut world = world_with(&format!("{PUDDLES}{EXTRA}"));
    world
        .resource_mut::<TileDefinitions>()
        .register("Plating", None, 1);
    let grid = station(&mut world);
    let artifact = spawn_at(&mut world, "Artifact", grid, 8, 8);
    let node = create_node(&mut world, artifact, effect, "NoTrigger", 0).unwrap();
    (world, grid, artifact, node)
}

fn activate(world: &mut World, artifact: Entity, node: Entity) {
    let at = world.coordinates(artifact).unwrap();
    assert!(activate_node(world, artifact, node, None, None, at, false));
}

fn count(world: &mut World, prototype: &str) -> usize {
    world.flush_deletions();
    world
        .query::<&MetaData>()
        .iter(world)
        .filter(|m| m.prototype.as_deref() == Some(prototype))
        .count()
}

#[test]
fn applied_spawner_refreshes_on_each_activation() {
    let (mut world, _, artifact, node) = setup("EffectJunk");
    activate(&mut world, artifact, node);
    assert_eq!(count(&mut world, "Stone"), 1);
    activate(&mut world, artifact, node);
    assert_eq!(count(&mut world, "Stone"), 2);
    assert!(
        world
            .get::<crate::spawners::EntityTableSpawner>(artifact)
            .is_some()
    );
}

#[test]
fn damage_hits_whitelisted_only() {
    let (mut world, grid, artifact, node) = setup("EffectHurt");
    let mob = spawn_at(&mut world, "Mob", grid, 9, 8);
    let far = spawn_at(&mut world, "Mob", grid, 14, 8);
    let stone = spawn_at(&mut world, "Stone", grid, 9, 8);
    activate(&mut world, artifact, node);
    assert_eq!(world.total_damage(mob), FixedPoint2::new(10));
    assert_eq!(world.total_damage(far), FixedPoint2::ZERO);
    assert!(world.get_entity(stone).is_ok());
}

#[test]
fn puddle_chemicals_are_chosen_once_and_accumulate() {
    let (mut world, _, artifact, node) = setup("EffectPuddle");
    let c = world.get::<XaeCreatePuddle>(node).unwrap().clone();
    assert_eq!(c.selected_chemicals, Some(vec!["Water".to_owned()]));
    let description = world.get::<MetaData>(node).unwrap().description.clone();
    assert!(
        description
            .as_deref()
            .is_some_and(|d| d.contains("xenoarch-effect-puddle")),
        "{description:?}"
    );
    activate(&mut world, artifact, node);
    assert_eq!(count(&mut world, "Puddle"), 1);
    activate(&mut world, artifact, node);
    // Раствор узла копится, как в SS14.
    assert_eq!(
        world
            .get::<XaeCreatePuddle>(node)
            .unwrap()
            .chemical_solution
            .volume,
        FixedPoint2::new(100)
    );
}

#[test]
fn foam_reagent_is_picked_at_spawn() {
    let (world, _, _, node) = setup("EffectFoam");
    assert_eq!(
        world
            .get::<XaeFoam>(node)
            .unwrap()
            .selected_reagent
            .as_deref(),
        Some("Water")
    );
}

#[test]
fn blink_moves_artifact_within_range() {
    let (mut world, _, artifact, node) = setup("EffectBlink");
    let before = world.map_coordinates(artifact).unwrap().position;
    activate(&mut world, artifact, node);
    let distance = (world.map_coordinates(artifact).unwrap().position - before).length();
    assert!((6.0..=15.0).contains(&distance), "{distance}");
}

#[test]
fn shuffle_swaps_two_mobs() {
    let (mut world, grid, artifact, node) = setup("EffectShuffle");
    let a = spawn_at(&mut world, "Mob", grid, 6, 8);
    let b = spawn_at(&mut world, "Mob", grid, 10, 8);
    let (pa, pb) = (
        world.map_coordinates(a).unwrap().position,
        world.map_coordinates(b).unwrap().position,
    );
    activate(&mut world, artifact, node);
    assert_eq!(world.map_coordinates(a).unwrap().position, pb);
    assert_eq!(world.map_coordinates(b).unwrap().position, pa);
}

#[test]
fn phasing_makes_artifact_soft() {
    let (mut world, _, artifact, node) = setup("EffectPhasing");
    activate(&mut world, artifact, node);
    assert!(
        world
            .get::<Fixtures>(artifact)
            .unwrap()
            .fixtures
            .values()
            .all(|f| !f.hard)
    );
}

#[test]
fn batteries_charge_and_locks_open() {
    let (mut world, grid, artifact, node) = setup("EffectCharge");
    let cell = spawn_at(&mut world, "Cell", grid, 10, 8);
    activate(&mut world, artifact, node);
    assert_eq!(crate::battery::charge(&world, cell), 100.0);

    let (mut world, grid, artifact, node) = setup("EffectKnock");
    let locker = spawn_at(&mut world, "Locker", grid, 9, 8);
    assert!(world.get::<crate::lock::Lock>(locker).unwrap().locked);
    activate(&mut world, artifact, node);
    assert!(!world.get::<crate::lock::Lock>(locker).unwrap().locked);
}

/// Воздух на станции, затем узел.
fn aired(effect: &str) -> (World, Entity, Entity, Entity) {
    let mut world = world_with(&format!("{PUDDLES}{EXTRA}"));
    world
        .resource_mut::<TileDefinitions>()
        .register("Plating", None, 1);
    let grid = station(&mut world);
    crate::atmos::ensure_grid_atmosphere(&mut world, grid);
    for _ in 0..6 {
        world.run_tick();
    }
    for x in 0..16 {
        for y in 0..16 {
            crate::atmos::with_tile_mixture(&mut world, grid, TileCoord::new(x, y, 0), |air| {
                air.copy_from(&GasMixture::standard_air(crate::atmos::gas::CELL_VOLUME))
            });
        }
    }
    let artifact = spawn_at(&mut world, "Artifact", grid, 8, 8);
    let node = create_node(&mut world, artifact, effect, "NoTrigger", 0).unwrap();
    (world, grid, artifact, node)
}

#[test]
fn gas_is_shared_with_neighbours() {
    let (mut world, grid, artifact, node) = aired("EffectGas");
    activate(&mut world, artifact, node);
    let plasma = |x, y| {
        crate::atmos::tile_mixture(&world, grid, TileCoord::new(x, y, 0))
            .unwrap()
            .moles[crate::atmos::gas::PLASMA]
    };
    assert!((plasma(8, 8) - 10.0).abs() < 1e-3, "{}", plasma(8, 8));
    assert!((plasma(9, 8) - 10.0).abs() < 1e-3);
    assert_eq!(plasma(10, 8), 0.0);
}

#[test]
fn temperature_steps_toward_target() {
    let (mut world, grid, artifact, node) = aired("EffectCold");
    let temperature = |world: &World, x, y| {
        crate::atmos::tile_mixture(world, grid, TileCoord::new(x, y, 0))
            .unwrap()
            .temperature()
    };
    let before = temperature(&world, 8, 8);
    activate(&mut world, artifact, node);
    assert!((temperature(&world, 8, 8) - (before - 50.0)).abs() < 1e-3);
    assert!((temperature(&world, 8, 9) - (before - 50.0)).abs() < 1e-3);
}
