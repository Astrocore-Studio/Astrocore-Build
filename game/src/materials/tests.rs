use astrocore_ecs::{GameWorldExt, LifecycleWorldExt};
use astrocore_net::{AppearanceValue, AppearanceWorldExt};

use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r##"
- type: material
  id: Steel
  stackEntity: SheetSteel1
  name: materials-steel
  color: "#A9A9A9"
  price: 0.05
- type: material
  id: Glass
  stackEntity: SheetGlass1
  price: 0.05
- type: stack
  id: Steel
  spawn: SheetSteel1
  maxCount: 30
- type: entity
  id: SheetSteel
  components:
  - type: Item
  - type: Material
  - type: PhysicalComposition
    materialComposition:
      Steel: 100
  - type: Stack
    stackType: Steel
    count: 10
- type: entity
  id: SheetSteel1
  parent: SheetSteel
  components:
  - type: Stack
    stackType: Steel
    count: 1
- type: entity
  id: Lathe
  components:
  - type: Appearance
  - type: MaterialStorage
- type: entity
  id: GlassOnly
  components:
  - type: MaterialStorage
    materialWhiteList: [ Glass ]
- type: entity
  id: Small
  components:
  - type: MaterialStorage
    storageLimit: 500
- type: entity
  id: Unpowered
  components:
  - type: ApcPowerReceiver
  - type: MaterialStorage
- type: entity
  id: Engineer
  components:
  - type: Item
"##;

fn steel(world: &mut World, machine: Entity) -> i32 {
    material_amount(world, machine, "Steel", false)
}

#[test]
fn sheets_turn_into_volume_and_back() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "Engineer", grid, 1, 1);
    let lathe = spawn_at(&mut world, "Lathe", grid, 2, 2);
    let sheets = spawn_at(&mut world, "SheetSteel", grid, 2, 2);
    assert!(try_insert_material_entity(&mut world, user, sheets, lathe));
    world.flush_deletions();
    assert!(world.get_entity(sheets).is_err());
    assert_eq!(steel(&mut world, lathe), 1000);
    assert_eq!(
        world.appearance(lathe, INSERTING_VISUALS),
        Some(&AppearanceValue::Bool(true))
    );
    for _ in 0..60 {
        world.run_tick();
    }
    assert_eq!(
        world.appearance(lathe, INSERTING_VISUALS),
        Some(&AppearanceValue::Bool(false))
    );

    // 350 — три листа, 50 остаются.
    let spawned = eject_material(&mut world, lathe, "Steel", Some(350), None);
    assert_eq!(spawned.len(), 1);
    assert_eq!(world.stack_count(spawned[0]), 3);
    assert_eq!(steel(&mut world, lathe), 700);
    assert!(try_change_material_amount(
        &mut world, lathe, "Steel", -650, false
    ));
    assert_eq!(steel(&mut world, lathe), 50);
    assert!(eject_all_material(&mut world, lathe).is_empty());
    assert_eq!(steel(&mut world, lathe), 50);
    // Меньше нуля — нельзя.
    assert!(!try_change_material_amount(
        &mut world, lathe, "Steel", -51, false
    ));
    let mut both = BTreeMap::from([("Steel".to_owned(), -10), ("Glass".to_owned(), -1)]);
    assert!(!try_change_material_amounts(
        &mut world, lathe, &both, false
    ));
    assert_eq!(steel(&mut world, lathe), 50);
    both.insert("Glass".into(), 5);
    assert!(try_change_material_amounts(&mut world, lathe, &both, false));
    assert_eq!(steel(&mut world, lathe), 40);
    assert!(try_set_material_amount(&mut world, lathe, "Steel", 0));
    assert!(
        !world
            .get::<MaterialStorage>(lathe)
            .unwrap()
            .storage
            .contains_key("Steel")
    );
}

#[test]
fn whitelists_limits_and_power_refuse_sheets() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "Engineer", grid, 1, 1);
    for machine in ["GlassOnly", "Small", "Unpowered"] {
        let machine = spawn_at(&mut world, machine, grid, 2, 2);
        let sheets = spawn_at(&mut world, "SheetSteel", grid, 2, 2);
        assert!(!try_insert_material_entity(
            &mut world, user, sheets, machine
        ));
        assert!(world.get_entity(sheets).is_ok());
    }
    let small = spawn_at(&mut world, "Small", grid, 3, 3);
    let sheet = spawn_at(&mut world, "SheetSteel1", grid, 3, 3);
    assert!(try_insert_material_entity(&mut world, user, sheet, small));
    assert_eq!(steel(&mut world, small), 100);
    let steel_proto = material(&world, "Steel").unwrap();
    assert_eq!(sheet_volume(&world, &steel_proto), 100);
}
