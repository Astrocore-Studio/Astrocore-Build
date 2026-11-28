use astrocore_ecs::GameWorldExt;

use super::*;
use crate::testing::{spawn_at, station, world_with};

const ENTITIES: &str = r#"
- type: inventoryTemplate
  id: human
  slots:
  - name: outerClothing
    slotFlags: OUTERCLOTHING
    uiWindowPos: 1,1
    strippingWindowPos: 1,1
    displayName: Suit
- type: entity
  id: Vest
  components:
  - type: Item
  - type: Clothing
    slots: [outerClothing]
  - type: Armor
    modifiers:
      coefficients:
        Blunt: 0.5
- type: entity
  id: Human
  components:
  - type: ComplexInteraction
  - type: MobState
  - type: Hands
    startingHands:
      hand_right:
        location: Right
  - type: Inventory
    templateId: human
  - type: Physics
    bodyType: KinematicController
  - type: Fixtures
    fixtures:
      fix1:
        shape: !type:PhysShapeCircle
          radius: 0.35
        density: 185
        layer: [ MobLayer ]
        mask: [ MobMask ]
  - type: Damageable
  - type: Injurable
    damageContainer: Biological
  - type: Stamina
  - type: CombatMode
    canDisarm: true
  - type: MeleeWeapon
    damage:
      types:
        Blunt: 5
- type: entity
  id: Sword
  components:
  - type: Item
  - type: MeleeWeapon
    range: 1.5
    damage:
      types:
        Slash: 10
  - type: BonusMeleeDamage
    bonusDamage:
      types:
        Slash: 2
- type: entity
  id: Crowbar
  components:
  - type: Item
"#;

fn scene() -> (World, Entity, Entity) {
    let prototypes = format!("{}{ENTITIES}", crate::damage::tests::DAMAGE_PROTOTYPES);
    let mut world = world_with(&prototypes);
    let grid = station(&mut world);
    let fighter = spawn_at(&mut world, "Human", grid, 2, 2);
    let target = spawn_at(&mut world, "Human", grid, 3, 2);
    world.run_tick();
    world.set_in_combat_mode(fighter, true);
    (world, fighter, target)
}

/// Следующий удар можно сразу.
fn reset(world: &mut World, weapon: Entity) {
    world.get_mut::<MeleeWeapon>(weapon).unwrap().next_attack = 0.0;
}

fn at(world: &World, entity: Entity) -> MapCoordinates {
    world.map_coordinates(entity).unwrap()
}

fn total(world: &World, entity: Entity) -> f32 {
    world
        .get::<Damageable>(entity)
        .unwrap()
        .damage
        .total()
        .float()
}

#[test]
fn heavy_swing_hits_everyone_in_the_arc_with_bonus_damage() {
    let (mut world, fighter, target) = scene();
    let grid = world
        .get::<astrocore_map::Transform>(fighter)
        .unwrap()
        .grid()
        .unwrap();
    let second = spawn_at(&mut world, "Human", grid, 3, 1);
    let sword = spawn_at(&mut world, "Sword", grid, 2, 2);
    world.run_tick();
    assert!(world.try_pickup(fighter, sword, None, true));
    // Взмах вправо задевает обоих справа.
    let aim = MapCoordinates {
        position: at(&world, fighter).position + Vec2::new(1.0, -0.4),
        ..at(&world, fighter)
    };
    assert!(world.attempt_attack(
        fighter,
        sword,
        AttackKind::Heavy {
            entities: Vec::new()
        },
        aim
    ));
    // 10 + 2 бонуса, без множителя прицельного удара.
    assert_eq!(total(&world, target), 12.0);
    assert_eq!(total(&world, second), 12.0);
    assert_eq!(total(&world, fighter), 0.0);
}

#[test]
fn disarm_throws_the_held_item_or_shoves_stamina() {
    let (mut world, fighter, target) = scene();
    let grid = world
        .get::<astrocore_map::Transform>(fighter)
        .unwrap()
        .grid()
        .unwrap();
    // Неудачи не бывает: обезоруживающему — всегда.
    world.entity_mut(fighter).insert(DisarmProne {});
    let crowbar = spawn_at(&mut world, "Crowbar", grid, 3, 2);
    world.run_tick();
    assert!(world.try_pickup(target, crowbar, None, true));
    let target_at = at(&world, target);
    // Как в SS14: шанс считается от обезоруживающего — `DisarmProne` у него значит «всегда
    // неудача».
    assert!(!world.attempt_attack(
        fighter,
        fighter,
        AttackKind::Disarm {
            target: Some(target)
        },
        target_at
    ));
    world.entity_mut(fighter).remove::<DisarmProne>();
    world.entity_mut(target).insert(DisarmProne {});
    reset(&mut world, fighter);
    assert!(world.attempt_attack(
        fighter,
        fighter,
        AttackKind::Disarm {
            target: Some(target)
        },
        target_at
    ));
    assert_eq!(world.active_item(target), None);
    // Пустые руки — толчок по выносливости.
    reset(&mut world, fighter);
    assert!(world.attempt_attack(
        fighter,
        fighter,
        AttackKind::Disarm {
            target: Some(target)
        },
        target_at
    ));
    let stamina = world.get::<crate::stamina::Stamina>(target).unwrap();
    assert_eq!(stamina.stamina_damage, 100.0);
    assert!(stamina.critical);
}

#[test]
fn armor_reduces_damage_and_toggled_weapons_change_damage() {
    let (mut world, fighter, target) = scene();
    let grid = world
        .get::<astrocore_map::Transform>(fighter)
        .unwrap()
        .grid()
        .unwrap();
    // Броня на теле: тупой урон вдвое меньше.
    let vest = spawn_at(&mut world, "Vest", grid, 3, 2);
    let options = crate::inventory::EquipOptions {
        silent: true,
        force: true,
        delay: false,
    };
    crate::inventory::InventoryWorldExt::try_equip(
        &mut world,
        target,
        target,
        vest,
        "outerClothing",
        options,
    );
    let mut event = DamageModify {
        original_damage: DamageSpecifier::new([("Blunt".to_owned(), FixedPoint2::new(10))]),
        damage: DamageSpecifier::new([("Blunt".to_owned(), FixedPoint2::new(10))]),
        origin: None,
    };
    world.raise(target, &mut event);
    assert_eq!(event.damage.total(), FixedPoint2::new(5));
    // Переключаемое оружие: включено — другой урон, выключено — прежний.
    let sword = spawn_at(&mut world, "Sword", grid, 2, 2);
    world.entity_mut(sword).insert(ItemToggleMeleeWeapon {
        activated_damage: Some(DamageSpecifier::new([(
            "Heat".to_owned(),
            FixedPoint2::new(20),
        )])),
        ..Default::default()
    });
    world.raise(
        sword,
        &mut ItemToggled {
            activated: true,
            user: None,
        },
    );
    assert_eq!(
        world.get::<MeleeWeapon>(sword).unwrap().damage.total(),
        FixedPoint2::new(20)
    );
    world.raise(
        sword,
        &mut ItemToggled {
            activated: false,
            user: None,
        },
    );
    assert_eq!(
        world
            .get::<MeleeWeapon>(sword)
            .unwrap()
            .damage
            .types
            .get("Slash"),
        Some(&FixedPoint2::new(10))
    );
}

#[test]
fn combat_mode_turns_mouse_rotation_on() {
    let (mut world, fighter, _) = scene();
    assert!(
        world
            .get::<crate::mouse_rotator::MouseRotator>(fighter)
            .is_some()
    );
    assert!(
        world
            .get::<astrocore_movement::NoRotateOnMove>(fighter)
            .is_some()
    );
    world.set_in_combat_mode(fighter, false);
    assert!(
        world
            .get::<crate::mouse_rotator::MouseRotator>(fighter)
            .is_none()
    );
}
