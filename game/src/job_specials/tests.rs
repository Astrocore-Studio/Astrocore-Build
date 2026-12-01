use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: entity
  id: StatusEffectSilly
  components:
  - type: StatusEffect
    whitelist:
      components:
      - MobState
- type: entity
  id: StatusEffectSleepy
  components:
  - type: StatusEffect
- type: entity
  id: Mob
  components:
  - type: MobState
  - type: Speech
  - type: SpeakOnUIClosed
    pack: Nothing
- type: job
  id: Jester
  special:
  - !type:AddComponentSpecial
    components:
    - type: PermanentStatusEffects
      statusEffects:
      - StatusEffectSilly
    - type: Speech
      speechVerb: Clown
  - !type:RemoveComponentSpecial
    components:
    - type: SpeakOnUIClosed
  - !type:ApplyStatusEffectSpecial
    statusEffects: [ StatusEffectSleepy ]
  - !type:AddImplantSpecial
    implants: [ SadTromboneImplant ]
"#;

#[test]
fn job_specials_add_replace_and_remove_components() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let mob = spawn_at(&mut world, "Mob", grid, 1, 1);
    let specials = job_specials(&world, "Jester");
    assert_eq!(specials.len(), 4);
    assert_eq!(
        specials[3],
        JobSpecial::AddImplants {
            implants: vec!["SadTromboneImplant".into()]
        }
    );
    do_job_specials(&mut world, "Jester", mob);
    // Постоянный эффект наложен при появлении компонента.
    assert!(crate::status_effect::has_status_effect(
        &world,
        mob,
        "StatusEffectSilly"
    ));
    assert!(crate::status_effect::has_status_effect(
        &world,
        mob,
        "StatusEffectSleepy"
    ));
    // Речь заменена новой.
    assert_eq!(
        world.get::<crate::chat::Speech>(mob).unwrap().speech_verb,
        "Clown"
    );
    assert!(
        world
            .get::<crate::vocalization::SpeakOnUiClosed>(mob)
            .is_none()
    );
}
