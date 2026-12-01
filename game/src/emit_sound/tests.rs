use astrocore_ecs::GameWorldExt;
use astrocore_math::Vec2;

use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: entity
  id: Horn
  components:
  - type: Item
  - type: EmitSoundOnUse
    sound: /Audio/Items/bikehorn.ogg
  - type: EmitSoundOnLand
    sound: /Audio/Items/bikehorn.ogg
- type: entity
  id: Bell
  components:
  - type: EmitSoundOnActivate
    sound: /Audio/Items/desk_bell_ring.ogg
    handle: false
- type: entity
  id: Ticker
  components:
  - type: ApcPowerReceiver
    needsPower: false
  - type: SpamEmitSound
    sound: /Audio/Items/beep.ogg
    minInterval: 5
    maxInterval: 1m
  - type: SpamEmitSoundRequirePower
- type: entity
  id: Ball
  components:
  - type: Physics
    bodyType: Dynamic
  - type: EmitSoundOnCollide
    sound: /Audio/Items/bounce.ogg
    minVelocity: 2
"#;

#[test]
fn use_and_activate_mark_the_interaction_as_handled_by_choice() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let horn = spawn_at(&mut world, "Horn", grid, 1, 1);
    let mut used = UseInHand {
        user: horn,
        used: horn,
        handled: false,
        apply_delay: true,
    };
    world.raise(horn, &mut used);
    assert!(used.handled);
    let bell = spawn_at(&mut world, "Bell", grid, 2, 2);
    let mut activate = ActivateInWorld {
        user: horn,
        target: bell,
        complex: true,
        handled: false,
    };
    world.raise(bell, &mut activate);
    assert!(!activate.handled);
}

#[test]
fn landing_sounds_only_on_a_floor() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let on_floor = spawn_at(&mut world, "Horn", grid, 1, 1);
    assert!(lands_with_sound(&mut world, on_floor));
    // За краем грида — тайла нет.
    let off_grid = spawn_at(&mut world, "Horn", grid, 40, 40);
    assert!(!lands_with_sound(&mut world, off_grid));
}

#[test]
fn spam_sound_reschedules_and_follows_power() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let ticker = spawn_at(&mut world, "Ticker", grid, 1, 1);
    let spam = world.get::<SpamEmitSound>(ticker).unwrap().clone();
    assert_eq!(spam.max_interval, 60.0);
    world.get_mut::<SpamEmitSound>(ticker).unwrap().next_sound = 0.0;
    world.run_tick();
    let now = world.resource::<GameTime>().cur_time().as_secs_f64();
    let next = world.get::<SpamEmitSound>(ticker).unwrap().next_sound;
    assert!(next >= now + 5.0 && next <= now + 60.0);
    let mut event = PowerChanged {
        powered: false,
        receiving: 0.0,
    };
    world.raise(ticker, &mut event);
    assert!(!world.get::<SpamEmitSound>(ticker).unwrap().enabled);
}

#[test]
fn collisions_need_speed_and_respect_the_cooldown() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let ball = spawn_at(&mut world, "Ball", grid, 1, 1);
    let wall = spawn_at(&mut world, "Ball", grid, 2, 1);
    for entity in [ball, wall] {
        world.entity_mut(entity).insert(Fixtures {
            fixtures: [(
                "fix1".to_owned(),
                astrocore_physics::Fixture {
                    hard: true,
                    ..astrocore_physics::Fixture::default()
                },
            )]
            .into_iter()
            .collect(),
        });
    }
    let hit = |world: &mut World| {
        let mut event = StartCollide {
            our_entity: ball,
            other_entity: wall,
            our_fixture: "fix1".into(),
            other_fixture: "fix1".into(),
            world_points: Vec::new(),
            world_normal: astrocore_math::Vec2::ZERO,
        };
        world.raise(ball, &mut event);
        world.get::<EmitSoundOnCollide>(ball).unwrap().next_sound
    };
    // Медленно — без звука.
    assert_eq!(hit(&mut world), 0.0);
    world.get_mut::<Physics>(ball).unwrap().linear_velocity = Vec2::new(5.0, 0.0);
    let first = hit(&mut world);
    assert!(first > 0.0);
    assert_eq!(hit(&mut world), first);
}
