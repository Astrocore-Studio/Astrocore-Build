use astrocore_ecs::{GameWorldExt, LifecycleWorldExt};

use super::*;
use crate::damage::Damageable;
use crate::hands::HandsWorldExt;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: damageType
  id: Piercing
- type: damageType
  id: Slash
- type: damageType
  id: Blunt
- type: damageGroup
  id: Brute
  damageTypes: [ Blunt, Slash, Piercing ]
- type: damageContainer
  id: Biological
  supportedGroups: [ Brute ]
- type: tool
  id: Slicing
  name: tool-quality-slicing-name
- type: entity
  id: Human
  components:
  - type: ComplexInteraction
  - type: DoAfter
  - type: Hands
    startingHands:
      hand_right:
        location: Right
- type: entity
  id: Knife
  components:
  - type: Item
  - type: Tool
    qualities: [ Slicing ]
    speedModifier: 2
- type: entity
  id: Spike
  components:
  - type: KitchenSpike
  - type: Appearance
- type: entity
  id: Meat
  components:
  - type: Item
- type: entity
  id: Monkey
  components:
  - type: MobState
    currentState: Dead
  - type: Damageable
  - type: Injurable
    damageContainer: Biological
  - type: Butcherable
    butcherDelay: 2
    spawned:
    - id: Meat
      amount: 2
"#;

fn run(world: &mut World, seconds: f32) {
    let rate = f32::from(world.resource::<GameTime>().tick_rate);
    for _ in 0..(seconds * rate).ceil() as u32 {
        world.run_tick();
    }
}

fn total_damage(world: &World, entity: Entity, kind: &str) -> FixedPoint2 {
    world
        .get::<Damageable>(entity)
        .and_then(|d| d.damage.types.get(kind).copied())
        .unwrap_or(FixedPoint2::ZERO)
}

fn meat(world: &mut World) -> Vec<Entity> {
    world
        .query::<(Entity, &MetaData)>()
        .iter(world)
        .filter(|(_, m)| m.prototype.as_deref() == Some("Meat"))
        .map(|(e, _)| e)
        .collect()
}

#[test]
fn only_butcherable_things_hang_and_get_hurt_on_the_hook() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "Human", grid, 2, 2);
    let spike = spawn_at(&mut world, "Spike", grid, 3, 2);
    let monkey = spawn_at(&mut world, "Monkey", grid, 2, 3);
    // Человека не подвесить.
    assert!(world.insert_into_container(user, spike, "body").is_err());
    let mut drop = DragDropTarget {
        user,
        dragged: monkey,
        handled: false,
    };
    world.raise(spike, &mut drop);
    assert!(drop.handled);
    run(&mut world, 7.2);
    assert_eq!(victim(&world, spike), Some(monkey));
    assert!(world.get::<KitchenSpikeHooked>(monkey).is_some());
    assert_eq!(
        total_damage(&world, monkey, "Piercing"),
        FixedPoint2::new(10)
    );
    assert_eq!(
        world.appearance(spike, STATUS),
        Some(&astrocore_net::AppearanceValue::Text(BLOODY.into()))
    );
    // Раз в 10 с — ударный урон.
    run(&mut world, 10.1);
    assert_eq!(total_damage(&world, monkey, "Blunt"), FixedPoint2::new(1));
    // Висящий ничего не поднимет.
    let mut pickup = PickupAttempt {
        user: monkey,
        item: user,
        cancelled: false,
    };
    world.raise(monkey, &mut pickup);
    assert!(pickup.cancelled);
}

#[test]
fn butchering_drops_named_pieces_and_gibs_when_nothing_is_left() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "Human", grid, 2, 2);
    let knife = spawn_at(&mut world, "Knife", grid, 2, 2);
    assert!(world.try_pickup_any_hand(user, knife, false));
    let spike = spawn_at(&mut world, "Spike", grid, 3, 2);
    let monkey = spawn_at(&mut world, "Monkey", grid, 3, 2);
    world.insert_into_container(monkey, spike, "body").unwrap();
    let butcher = |world: &mut World| {
        let mut event = InteractUsing {
            user,
            used: knife,
            target: spike,
            click: world.map_coordinates(spike).unwrap(),
            handled: false,
        };
        world.raise(spike, &mut event);
        assert!(event.handled);
        // 2 с ножом вдвое быстрее, мёртвого — ещё вдвое: 0,5 с.
        run(world, 0.6);
    };
    butcher(&mut world);
    assert_eq!(meat(&mut world).len(), 1);
    assert!(world.get::<KitchenSpikeVictim>(monkey).is_some());
    assert_eq!(total_damage(&world, monkey, "Slash"), FixedPoint2::new(20));
    assert_eq!(
        world.get::<Butcherable>(monkey).unwrap().spawned_entities[0].amount,
        1
    );
    butcher(&mut world);
    world.flush_deletions();
    assert_eq!(meat(&mut world).len(), 2);
    assert!(world.get_entity(monkey).is_err(), "разорвана");
    assert_eq!(
        world.appearance(spike, STATUS),
        Some(&astrocore_net::AppearanceValue::Text(EMPTY.into()))
    );
}
