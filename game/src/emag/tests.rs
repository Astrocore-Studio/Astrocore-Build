use astrocore_ecs::EventWorldExt;
use astrocore_map::TransformWorldExt;

use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: entity
  id: TestEmag
  components:
  - type: Emag
  - type: LimitedCharges
    maxCharges: 2
- type: entity
  id: TestAccessBreaker
  components:
  - type: Emag
    emagImmuneTag: AccessBreakerImmune
    emagType: Access
- type: entity
  id: TestUser
  components:
  - type: Hands
- type: entity
  id: TestLocker
  components:
  - type: EntityStorage
  - type: Appearance
  - type: AccessReader
    access: [ [ Engineering ] ]
  - type: Lock
- type: entity
  id: TestGenerator
  components:
  - type: SingularityGenerator
- type: entity
  id: TestImmuneGenerator
  components:
  - type: SingularityGenerator
  - type: Tag
    tags: [ EmagImmune ]
"#;

#[test]
fn emag_type_parses_and_prints_like_flags() {
    assert_eq!(EmagType::parse("Access"), Some(EmagType::ACCESS));
    assert_eq!(EmagType::parse("All"), Some(EmagType::ALL));
    assert_eq!(
        EmagType::parse("Interaction, Access"),
        Some(EmagType::INTERACTION | EmagType::ACCESS)
    );
    assert_eq!(EmagType::parse("Nonsense"), None);
    assert_eq!(
        (EmagType::INTERACTION | EmagType::ACCESS).to_string(),
        "Interaction, Access"
    );
    assert_eq!(EmagType::ALL.to_string(), "All");
    assert_eq!(EmagType::NONE.to_string(), "None");
    assert!(EmagType::ALL.contains(EmagType::ACCESS));
    assert!(!EmagType::INTERACTION.contains(EmagType::ACCESS));
}

#[test]
fn emag_marks_target_and_spends_charges() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "TestUser", grid, 1, 1);
    let emag = spawn_at(&mut world, "TestEmag", grid, 1, 1);
    let generator = spawn_at(&mut world, "TestGenerator", grid, 2, 1);
    let click = world.map_coordinates(generator).unwrap();
    let mut event = AfterInteract {
        user,
        used: emag,
        target: Some(generator),
        click,
        can_reach: true,
        handled: false,
    };
    world.raise(emag, &mut event);
    assert!(event.handled);
    assert!(
        world
            .get::<crate::singularity::SingularityGenerator>(generator)
            .unwrap()
            .failsafe_disabled
    );
    assert!(check_flag(&world, generator, EmagType::INTERACTION));
    assert!(!check_flag(&world, generator, EmagType::ACCESS));
    assert_eq!(limited_charges::current_charges(&world, emag), 1);
    // Уже взломанный повторно не взламывается, заряд не тратится.
    assert!(!try_emag_effect(&mut world, emag, user, generator, None));
    assert_eq!(limited_charges::current_charges(&world, emag), 1);
    // Неуязвимый — тоже.
    let immune = spawn_at(&mut world, "TestImmuneGenerator", grid, 3, 1);
    assert!(!try_emag_effect(&mut world, emag, user, immune, None));
    // Последний заряд; дальше — «нет зарядов».
    let other = spawn_at(&mut world, "TestGenerator", grid, 4, 1);
    assert!(try_emag_effect(&mut world, emag, user, other, None));
    let last = spawn_at(&mut world, "TestGenerator", grid, 5, 1);
    assert!(!try_emag_effect(&mut world, emag, user, last, None));
    assert!(world.get::<Emagged>(last).is_none());
    // Издали — не взламывает.
    let far = spawn_at(&mut world, "TestGenerator", grid, 9, 9);
    let mut event = AfterInteract {
        target: Some(far),
        can_reach: false,
        handled: false,
        ..event
    };
    world.raise(emag, &mut event);
    assert!(!event.handled);
}

#[test]
fn access_breaker_unlocks_and_wipes_readers_repeatably() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "TestUser", grid, 1, 1);
    let emag = spawn_at(&mut world, "TestEmag", grid, 1, 1);
    let breaker = spawn_at(&mut world, "TestAccessBreaker", grid, 1, 1);
    let locker = spawn_at(&mut world, "TestLocker", grid, 2, 1);
    // Обычный электромагнит (`Interaction`) замки не трогает.
    assert!(!try_emag_effect(&mut world, emag, user, locker, None));
    assert!(crate::lock::is_locked(&world, locker));
    assert!(try_emag_effect(&mut world, breaker, user, locker, None));
    assert!(!crate::lock::is_locked(&world, locker));
    assert!(
        world
            .get::<crate::access::AccessReader>(locker)
            .unwrap()
            .access_lists
            .is_empty()
    );
    // Повторяемый взлом не оставляет отметки.
    assert!(world.get::<Emagged>(locker).is_none());
    // Стёртый и отпертый — взламывать больше нечего.
    assert!(!try_emag_effect(&mut world, breaker, user, locker, None));
    // Вид взлома можно заменить.
    let generator = spawn_at(&mut world, "TestGenerator", grid, 3, 1);
    assert!(try_emag_effect(
        &mut world,
        breaker,
        user,
        generator,
        Some(EmagType::INTERACTION)
    ));
}
