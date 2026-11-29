use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: damageType
  id: Blunt
  name: damage-type-blunt
- type: entity
  id: StatusEffectClumsyTest
  components:
  - type: StatusEffect
  - type: ClumsyGunStatusEffect
    clumsyChance: 1
    failDamage:
      types:
        Blunt: 5
  - type: ClumsyInjectorStatusEffect
    clumsyChance: 1
  - type: ClumsyDefibStatusEffect
    clumsyChance: 1
  - type: ClumsyGrabStatusEffect
    clumsyChance: 1
- type: entity
  id: StatusEffectClumsyNever
  components:
  - type: StatusEffect
  - type: ClumsyGunStatusEffect
    clumsyChance: 0
- type: entity
  id: Clown
  components:
  - type: StatusEffectContainer
  - type: MobState
  - type: Damageable
  - type: Injurable
  - type: StatusEffects
    allowed: [ Stun, KnockedDown ]
  - type: PermanentStatusEffects
    statusEffects: [ StatusEffectClumsyTest ]
- type: entity
  id: Careful
  components:
  - type: StatusEffectContainer
  - type: PermanentStatusEffects
    statusEffects: [ StatusEffectClumsyNever ]
- type: entity
  id: Pistol
  components:
  - type: Item
"#;

#[test]
fn clumsy_clown_fumbles_guns_injectors_defibs_and_grabs() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let clown = spawn_at(&mut world, "Clown", grid, 1, 1);
    let other = spawn_at(&mut world, "Pistol", grid, 2, 2);
    let mut shot = SelfBeforeGunShot {
        shooter: clown,
        gun: other,
        ammo: Vec::new(),
        cancelled: false,
    };
    world.raise(clown, &mut shot);
    assert!(shot.cancelled);
    assert!(world.total_damage(clown) > crate::fixed_point::FixedPoint2::ZERO);

    let mut inject = SelfBeforeInject {
        user: clown,
        injector: other,
        target: other,
        cancelled: false,
        override_message: None,
    };
    world.raise(clown, &mut inject);
    assert_eq!(inject.target, clown);
    assert_eq!(
        inject.override_message.as_deref(),
        Some("clumsy-hypospray-fail-message")
    );

    let mut zap = SelfBeforeDefibrillatorZaps {
        user: clown,
        defib: other,
        defib_target: other,
        cancelled: false,
    };
    world.raise(clown, &mut zap);
    assert_eq!(zap.defib_target, clown);

    let mut grab = BeforeEquippingHand {
        item: other,
        cancelled: false,
    };
    world.raise(clown, &mut grab);
    assert!(grab.cancelled);
}

#[test]
fn zero_chance_never_fumbles() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let careful = spawn_at(&mut world, "Careful", grid, 1, 1);
    let gun = spawn_at(&mut world, "Pistol", grid, 2, 2);
    let mut shot = SelfBeforeGunShot {
        shooter: careful,
        gun,
        ammo: Vec::new(),
        cancelled: false,
    };
    world.raise(careful, &mut shot);
    assert!(!shot.cancelled);
}
