use astrocore_net::AppearanceValue;

use super::*;
use crate::access::tests::{PROTOTYPES as ACCESS, human};
use crate::hands::HandsWorldExt;
use crate::interaction::InteractionWorldExt;
use crate::testing::{spawn_at, station, world_with};
use crate::verbs::VerbWorldExt;

fn prototypes() -> String {
    format!(
        "{ACCESS}{}",
        r#"
- type: entity
  id: DrinkCan
  components:
  - type: Item
  - type: Appearance
  - type: Openable
- type: entity
  id: Jar
  components:
  - type: Item
  - type: Appearance
  - type: Openable
    closeable: true
  - type: Lock
    locked: false
    useAccess: false
"#
    )
}

#[test]
fn cans_open_in_hand_and_block_transfers_while_closed() {
    let mut world = world_with(&prototypes());
    let grid = station(&mut world);
    let user = human(&mut world, grid);
    let can = spawn_at(&mut world, "DrinkCan", grid, 1, 1);
    assert!(world.try_pickup(user, can, None, false));
    assert!(closed(&world, can));
    assert_eq!(
        world.appearance(can, OPENABLE_VISUALS),
        Some(&AppearanceValue::Bool(false))
    );
    let mut attempt = SolutionTransferAttempt {
        from: can,
        to: user,
        cancel_reason: None,
    };
    world.raise(can, &mut attempt);
    assert!(attempt.cancel_reason.is_some());

    assert!(world.use_in_hand_interaction(user, can));
    assert!(!closed(&world, can));
    assert_eq!(
        world.appearance(can, OPENABLE_VISUALS),
        Some(&AppearanceValue::Bool(true))
    );
    let mut attempt = SolutionTransferAttempt {
        from: can,
        to: user,
        cancel_reason: None,
    };
    world.raise(can, &mut attempt);
    assert!(attempt.cancel_reason.is_none());
    // Банку не закрыть.
    assert!(!try_close(&mut world, can, Some(user)));
}

#[test]
fn closeable_jars_toggle_by_verb_and_cannot_be_locked_open() {
    let mut world = world_with(&prototypes());
    let grid = station(&mut world);
    let user = human(&mut world, grid);
    let jar = spawn_at(&mut world, "Jar", grid, 1, 2);
    let verbs = world.local_verbs(jar, user, &[VerbKind::Alternative]);
    let open = verbs
        .iter()
        .find(|v| v.priority == 3)
        .expect("глагол открыть")
        .clone();
    world.execute_verb(&open, user, jar);
    assert!(!closed(&world, jar));
    // Открытое не запереть.
    assert!(!crate::lock::try_lock(&mut world, jar, user));
    assert!(try_toggle(&mut world, jar, Some(user)));
    assert!(closed(&world, jar));
    assert!(crate::lock::try_lock(&mut world, jar, user));
    // Запертое не открыть.
    assert!(!try_open(&mut world, jar, Some(user)));
    assert!(
        world
            .local_verbs(jar, user, &[VerbKind::Alternative])
            .iter()
            .all(|v| v.priority != 3)
    );
}
