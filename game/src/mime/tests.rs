use astrocore_ecs::GameWorldExt;

use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: alert
  id: VowOfSilence
  icons: [ /Textures/Interface/Alerts/vow.png ]
  clickEvent: !type:BreakVowAlertEvent
- type: alert
  id: VowBroken
  icons: [ /Textures/Interface/Actions/scream.png ]
  clickEvent: !type:RetakeVowAlertEvent
- type: entity
  id: StatusEffectMimeMuted
  components:
  - type: StatusEffect
  - type: StatusEffectAlert
    alert: VowOfSilence
  - type: MutedStatusEffect
    speakPopup: mime-cant-speak
- type: entity
  id: ActionMimeInvisibleWall
  components:
  - type: Action
    useDelay: 30
  - type: InstantAction
    event: !type:InvisibleWallActionEvent
- type: entity
  id: WallInvisible
  components:
  - type: TimedDespawn
    lifetime: 15
- type: entity
  id: Mime
  components:
  - type: MobState
  - type: Speech
  - type: Alerts
  - type: Actions
  - type: StatusEffectContainer
  - type: MimePowers
    preventWriting: true
"#;

fn count(world: &mut World, prototype: &str) -> usize {
    world
        .query::<&astrocore_ecs::MetaData>()
        .iter(world)
        .filter(|m| m.prototype.as_deref() == Some(prototype))
        .count()
}

fn wall(world: &mut World, mime: Entity) -> bool {
    let action = world
        .get::<MimePowers>(mime)
        .and_then(|p| p.invisible_wall_action_entity);
    let Some(action) = action else {
        return false;
    };
    let mut event = ActionEvent {
        kind: "InvisibleWallActionEvent".into(),
        data: astrocore_data::DataNode::null(),
        performer: mime,
        action,
        target: None,
        coordinates: None,
        handled: false,
        toggle: false,
    };
    world.raise(mime, &mut event);
    event.handled
}

fn click(world: &mut World, mime: Entity, event: &str) {
    let mut clicked = AlertClicked {
        user: mime,
        alert_type: String::new(),
        event: event.into(),
        handled: false,
    };
    world.raise(mime, &mut clicked);
    assert!(clicked.handled);
}

#[test]
fn mime_is_mute_and_can_build_an_invisible_wall() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let mime = spawn_at(&mut world, "Mime", grid, 2, 2);
    assert!(crate::status_effect::has_status_effect(
        &world,
        mime,
        MUTED_EFFECT
    ));
    assert!(!crate::chat::can_speak(&mut world, mime));
    assert!(world.get::<crate::paper::BlockWriting>(mime).is_some());
    assert!(wall(&mut world, mime));
    assert_eq!(count(&mut world, "WallInvisible"), 1);
}

#[test]
fn broken_vow_returns_speech_and_can_be_retaken_later() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let mime = spawn_at(&mut world, "Mime", grid, 2, 2);
    click(&mut world, mime, "BreakVowAlertEvent");
    // Эффект удаляется отложенно, как в SS14.
    world.run_tick();
    assert!(crate::chat::can_speak(&mut world, mime));
    assert!(world.get::<crate::paper::BlockWriting>(mime).is_none());
    assert!(!wall(&mut world, mime));
    // Рано — обет не вернуть.
    click(&mut world, mime, "RetakeVowAlertEvent");
    assert!(world.get::<MimePowers>(mime).unwrap().vow_broken);
    world.get_mut::<MimePowers>(mime).unwrap().vow_repent_time = 0.0;
    world.run_tick();
    assert!(world.get::<MimePowers>(mime).unwrap().ready_to_repent);
    click(&mut world, mime, "RetakeVowAlertEvent");
    assert!(!world.get::<MimePowers>(mime).unwrap().vow_broken);
    assert!(!crate::chat::can_speak(&mut world, mime));
    assert!(wall(&mut world, mime));
}
