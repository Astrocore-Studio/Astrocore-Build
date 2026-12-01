use astrocore_ecs::{EventWorldExt, GameTime};
use astrocore_map::TransformWorldExt;
use astrocore_movement::InputMover;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: entity
  id: Person
  components:
  - type: InputMover
  - type: Buckle
  - type: Hands
    startingHands:
      hand_right:
        location: Right
- type: entity
  id: Chair
  components:
  - type: Transform
    anchored: true
  - type: Strap
    position: Stand
"#;

fn advance(world: &mut World, seconds: f32) {
    let rate = f32::from(world.resource::<GameTime>().tick_rate);
    world.resource_mut::<GameTime>().tick.0 += (rate * seconds).ceil() as u32;
}

fn scene() -> (World, Entity, Entity, Entity) {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let chair = spawn_at(&mut world, "Chair", grid, 2, 2);
    let person = spawn_at(&mut world, "Person", grid, 2, 3);
    (world, grid, chair, person)
}

#[test]
fn buckled_person_sits_on_strap_cannot_move_and_unbuckles_after_delay() {
    let (mut world, grid, chair, person) = scene();
    assert!(try_buckle(&mut world, person, Some(person), chair, true));
    assert!(is_buckled(&world, person));
    assert_eq!(world.parent(person), Some(chair));
    assert!(
        world
            .get::<Strap>(chair)
            .unwrap()
            .buckled_entities
            .contains(&person)
    );
    assert!(!world.get::<InputMover>(person).unwrap().can_move);
    // Сразу отстегнуться нельзя.
    assert!(!try_unbuckle(&mut world, person, Some(person), true));
    advance(&mut world, 0.5);
    assert!(try_unbuckle(&mut world, person, Some(person), true));
    assert_eq!(world.parent(person), Some(grid));
    assert!(world.get::<InputMover>(person).unwrap().can_move);
    assert!(
        world
            .get::<Strap>(chair)
            .unwrap()
            .buckled_entities
            .is_empty()
    );
}

#[test]
fn strap_holds_one_and_moving_unbuckles() {
    let (mut world, grid, chair, person) = scene();
    let other = spawn_at(&mut world, "Person", grid, 3, 2);
    // Клик рукой по ремню пристёгивает.
    let mut hand = crate::interaction::InteractHand {
        user: person,
        target: chair,
        handled: false,
    };
    world.raise(chair, &mut hand);
    assert!(hand.handled && is_buckled(&world, person));
    // Второй не помещается.
    assert!(!try_buckle(&mut world, other, Some(other), chair, false));
    // Сдвинули с ремня — отстегнулся.
    let _ = world.set_coordinates(
        person,
        astrocore_map::EntityCoordinates::new(grid, astrocore_math::Vec2::new(5.5, 5.5)),
        None,
    );
    assert!(!is_buckled(&world, person));
}
