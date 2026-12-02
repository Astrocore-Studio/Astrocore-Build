use astrocore_ecs::{EventWorldExt, GameTime};
use astrocore_ui::BoundUiMessage;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::ringer::*;
use super::system::{pda_state, unlocked_store};
use super::*;
use crate::access::Pda;
use crate::store::components::CurrencyInsertAttempt;
use crate::store::{RemoteStore, Store};
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: entity
  id: TestIDCard
  components:
  - type: Item
  - type: IdCard
    fullName: Urist
    jobTitle: Engineer
- type: entity
  id: TestPDA
  components:
  - type: Item
  - type: Pda
    id: TestIDCard
  - type: Ringer
  - type: RingerUplink
  - type: RemoteStore
  - type: CartridgeLoader
    uiKey: enum.PdaUiKey.Key
  - type: UserInterface
    interfaces:
      enum.PdaUiKey.Key:
        type: PdaBoundUserInterface
      enum.RingerUiKey.Key:
        type: RingerBoundUserInterface
      enum.StoreUiKey.Key:
        type: StoreBoundUserInterface
- type: entity
  id: TestUplinkStore
  components:
  - type: Store
  - type: RingerAccessUplink
"#;

fn advance(world: &mut World, seconds: f64) {
    let rate = f64::from(world.resource::<GameTime>().tick_rate);
    world.resource_mut::<GameTime>().tick.0 += (rate * seconds) as u32;
}

fn set_ringtone_message(world: &mut World, pda: Entity, ringtone: Vec<Note>) {
    let mut event = BoundUiMessage {
        entity: pda,
        key: RINGER_UI_KEY.to_owned(),
        actor: pda,
        message: RingerSetRingtoneMessage { ringtone },
    };
    world.raise(pda, &mut event);
}

fn setup() -> (World, Entity) {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let pda = spawn_at(&mut world, "TestPDA", grid, 1, 1);
    (world, pda)
}

#[test]
fn ringtone_numbers_round_trip_in_c_major() {
    let ringtone = vec![Note::C, Note::D, Note::E, Note::F, Note::G, Note::B];
    let value = serialize_ringtone(&ALLOWED_NOTES, &ringtone).unwrap();
    assert_eq!(
        deserialize_ringtone(&ALLOWED_NOTES, value).unwrap(),
        ringtone
    );
    // Ноты вне до-мажора не кодируются.
    assert!(serialize_ringtone(&ALLOWED_NOTES, &[Note::Asharp; 6]).is_none());
    assert_eq!(Note::Csharp.label(), "C#");
}

#[test]
fn reserved_codes_do_not_repeat() {
    let mut world = world_with(PROTOTYPES);
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..50 {
        let code = generate_ringtone(&mut world, true, true).unwrap();
        assert!(code.iter().all(|n| ALLOWED_NOTES.contains(n)));
        assert!(seen.insert(code));
    }
    assert_eq!(world.resource::<ReservedRingtones>().0.len(), 50);
    world.raise_broadcast(&mut crate::game_ticker::RoundRestartCleanup);
    assert!(world.resource::<ReservedRingtones>().0.is_empty());
}

#[test]
fn pda_takes_owner_from_card_and_fills_state() {
    let (mut world, pda) = setup();
    let ringtone = world.get::<Ringer>(pda).unwrap().ringtone.clone();
    assert!(ringtone.iter().all(|n| ALLOWED_NOTES.contains(n)));
    let comp = world.get::<Pda>(pda).unwrap().clone();
    assert!(comp.contained_id.is_some());
    assert_eq!(comp.owner_name.as_deref(), Some("Urist"));
    let state = pda_state(&mut world, pda).unwrap();
    assert_eq!(state.pda_owner_info.id_owner.as_deref(), Some("Urist"));
    assert_eq!(state.pda_owner_info.job_title.as_deref(), Some("Engineer"));
    // Грид теста не принадлежит станции.
    assert!(state.station_name.is_none());
    assert!(!state.has_uplink);
    set_owner(&mut world, pda, pda, "Someone");
    assert_eq!(
        world.get::<Pda>(pda).unwrap().owner_name.as_deref(),
        Some("Someone")
    );
}

#[test]
fn ringtone_change_respects_cooldown_and_length() {
    let (mut world, pda) = setup();
    let first = vec![Note::Asharp; 6];
    set_ringtone_message(&mut world, pda, first.clone());
    assert_eq!(world.get::<Ringer>(pda).unwrap().ringtone, first);
    // Сразу ещё раз — пауза.
    set_ringtone_message(&mut world, pda, vec![Note::B; 6]);
    assert_eq!(world.get::<Ringer>(pda).unwrap().ringtone, first);
    advance(&mut world, 1.0);
    set_ringtone_message(&mut world, pda, vec![Note::B; 5]);
    assert_eq!(world.get::<Ringer>(pda).unwrap().ringtone, first);
}

#[test]
fn uplink_code_toggles_store_without_saving_ringtone() {
    let (mut world, pda) = setup();
    let grid = station(&mut world);
    let store = spawn_at(&mut world, "TestUplinkStore", grid, 5, 5);
    let mut event = GenerateUplinkCode::default();
    world.raise(store, &mut event);
    let code = event.code.unwrap();
    assert_eq!(
        world
            .get::<RingerAccessUplink>(store)
            .unwrap()
            .code
            .as_ref(),
        Some(&code)
    );
    let before = world.get::<Ringer>(pda).unwrap().ringtone.clone();
    set_ringtone_message(&mut world, pda, code.clone());
    assert!(world.get::<RingerUplink>(pda).unwrap().unlocked);
    assert_eq!(world.get::<RemoteStore>(pda).unwrap().store, Some(store));
    assert_eq!(world.get::<Ringer>(pda).unwrap().ringtone, before);
    assert_eq!(unlocked_store(&mut world, pda), Some(store));
    assert!(pda_state(&mut world, pda).unwrap().has_uplink);
    // Валюту можно вложить только в открытый аплинк.
    let mut attempt = CurrencyInsertAttempt {
        user: pda,
        target: pda,
        used: pda,
        store,
        target_override: None,
        cancelled: false,
    };
    world.raise(pda, &mut attempt);
    assert!(!attempt.cancelled);
    advance(&mut world, 1.0);
    set_ringtone_message(&mut world, pda, code.clone());
    assert!(!world.get::<RingerUplink>(pda).unwrap().unlocked);
    world.raise(pda, &mut attempt);
    assert!(attempt.cancelled);
    // Код привязан к другому КПК — не открывает.
    world
        .get_mut::<RingerAccessUplink>(store)
        .unwrap()
        .bound_entity = Some(store);
    assert!(!try_toggle_uplink(&mut world, pda, &code));
    assert!(world.get::<Store>(store).is_some());
}

#[test]
fn ringtone_plays_six_notes_then_stops() {
    let (mut world, pda) = setup();
    play_ringtone(&mut world, pda);
    assert!(world.get::<Ringer>(pda).unwrap().active);
    for _ in 0..RINGTONE_LENGTH {
        update_ringers(&mut world);
        advance(&mut world, NOTE_DELAY * 2.0);
    }
    let ringer = world.get::<Ringer>(pda).unwrap();
    assert!(!ringer.active);
    assert_eq!(ringer.note_count, 0);
    assert!(ringer.next_note_time.is_none());
}

#[test]
fn a_program_notification_rings_the_pda() {
    let (mut world, pda) = setup();
    crate::cartridge_loader::send_notification(&mut world, pda, "News", "[b]hi");
    assert!(world.get::<Ringer>(pda).unwrap().active);
    assert_eq!(crate::examine::escape_text("[b]\\"), "\\[b]\\\\");
}

#[test]
fn border_colors_come_from_the_prototype() {
    let mut world = crate::testing::world_with(
        r##"
- type: entity
  id: ColoredPda
  components:
  - type: PdaBorderColor
    borderColor: "#d7d7d0"
    accentVColor: "#447987"
"##,
    );
    let grid = crate::testing::station(&mut world);
    let pda = crate::testing::spawn_at(&mut world, "ColoredPda", grid, 1, 1);
    let colors = world.get::<PdaBorderColor>(pda).unwrap();
    assert_eq!(colors.border_color.as_deref(), Some("#d7d7d0"));
    assert_eq!(colors.accent_h_color, None);
    assert_eq!(colors.accent_v_color.as_deref(), Some("#447987"));
}
