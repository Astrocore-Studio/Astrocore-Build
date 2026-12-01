use astrocore_data::DataNode;
use astrocore_ecs::{EventWorldExt, MetaData};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{DEVOUR_EVENT, DevourConsumeDoAfter, DevourWindupDoAfter};
use super::devour::{can_devour, is_unique_devour, will_devour_grant_dna};
use super::identity::{
    ChangelingPausedMap, drop_stored_identity, has_free_disguise_slot, has_identity,
};
use super::*;
use crate::actions::ActionEvent;
use crate::do_after::DoAfterDone;
use crate::mobs::{MobState, MobStateWorldExt};
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: damageType
  id: Slash
  name: damage-type-slash
- type: damageType
  id: Piercing
  name: damage-type-piercing
- type: damageType
  id: Caustic
  name: damage-type-caustic
- type: species
  id: Human
  name: species-name-human
  prototype: MobHuman
- type: cloningSettings
  id: ChangelingCloningSettings
  components:
  - Dna
  - ChangelingHorror
- type: currency
  id: ChangelingDNA
- type: entity
  id: MobHorror
  parent: MobHuman
  components:
  - type: ChangelingHorror
    minimumDna: 10
- type: entity
  id: ActionChangelingDevour
  components:
  - type: Action
  - type: EntityTargetAction
    event: !type:ChangelingDevourActionEvent
- type: entity
  id: MobHuman
  name: urist
  components:
  - type: HumanoidProfile
  - type: Dna
  - type: MobState
  - type: Damageable
  - type: Injurable
- type: entity
  id: MobChangeling
  parent: MobHuman
  components:
  - type: ChangelingIdentity
    maxStoredDisguises: 2
  - type: ChangelingDevour
  - type: ChangelingTransform
  - type: Store
    currencyWhitelist: [ ChangelingDNA ]
- type: entity
  id: ActionChangelingTransform
  components:
  - type: Action
  - type: InstantAction
    event: !type:ChangelingTransformActionEvent
"#;

fn setup() -> (World, Entity, Entity) {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let ling = spawn_at(&mut world, "MobChangeling", grid, 2, 2);
    let victim = spawn_at(&mut world, "MobHuman", grid, 3, 2);
    world.get_mut::<MetaData>(victim).unwrap().name = Some("Joe Doe".into());
    (world, ling, victim)
}

fn devour(world: &mut World, ling: Entity, victim: Entity) {
    let mut windup = DoAfterDone {
        event: DevourWindupDoAfter,
        user: ling,
        target: Some(victim),
        used: Some(ling),
        cancelled: false,
        handled: false,
        repeat: false,
        delay: 2.0,
    };
    world.raise(ling, &mut windup);
    let mut consume = DoAfterDone {
        event: DevourConsumeDoAfter,
        user: ling,
        target: Some(victim),
        used: Some(ling),
        cancelled: false,
        handled: false,
        repeat: false,
        delay: 10.0,
    };
    world.raise(ling, &mut consume);
}

#[test]
fn changeling_starts_with_own_identity_on_paused_map() {
    let (world, ling, _) = setup();
    let comp = world.get::<ChangelingIdentity>(ling).unwrap();
    assert_eq!(comp.consumed_identities.len(), 1);
    let own = &comp.consumed_identities[0];
    assert!(own.starting && own.granted_dna);
    assert_eq!(own.original, Some(ling));
    assert_eq!(comp.current_identity, own.identity);
    let clone = own.identity.unwrap();
    assert!(world.get::<ChangelingStoredIdentity>(clone).is_some());
    let map = world.resource::<ChangelingPausedMap>().0.unwrap();
    assert_eq!(
        world
            .get::<astrocore_map::Transform>(clone)
            .and_then(astrocore_map::Transform::map),
        Some(map)
    );
    assert!(
        world
            .get::<ChangelingDevoured>(ling)
            .unwrap()
            .devoured_by
            .contains(&ling)
    );
}

#[test]
fn devour_needs_dead_unprotected_victim_and_grants_identity() {
    let (mut world, ling, victim) = setup();
    // Живого — нельзя; действие всё равно обработано.
    assert!(!can_devour(&mut world, ling, victim, false));
    let mut action = ActionEvent {
        kind: DEVOUR_EVENT.into(),
        data: DataNode::null(),
        performer: ling,
        action: ling,
        target: Some(victim),
        coordinates: None,
        handled: false,
        toggle: false,
    };
    world.raise(ling, &mut action);
    assert!(action.handled);
    world.change_mob_state(victim, MobState::Dead, None);
    assert!(can_devour(&mut world, ling, victim, false));
    assert!(is_unique_devour(&world, ling, victim));
    assert!(will_devour_grant_dna(&world, ling, victim));
    devour(&mut world, ling, victim);
    assert!(has_identity(&world, ling, victim));
    let data = super::identity::data_from_original(&world, ling, victim).unwrap();
    assert_eq!(data.original_name, "Joe Doe");
    assert!(data.granted_dna && !data.starting);
    assert!(world.get::<RecentlyDevoured>(victim).is_some());
    assert!(
        !can_devour(&mut world, ling, victim, false),
        "недавно поглощён"
    );
    // Ожил — снова можно, но ДНК уже не даст.
    world.change_mob_state(victim, MobState::Alive, None);
    assert!(world.get::<RecentlyDevoured>(victim).is_none());
    assert!(!will_devour_grant_dna(&world, ling, victim));
    // Мест два: своя и жертва — третьего не поместить.
    assert!(!has_free_disguise_slot(&world, ling));
}

#[test]
fn dropped_identity_frees_slot_but_keeps_last_safe_one() {
    let (mut world, ling, victim) = setup();
    world.change_mob_state(victim, MobState::Dead, None);
    devour(&mut world, ling, victim);
    let clone = super::identity::data_from_original(&world, ling, victim)
        .unwrap()
        .identity
        .unwrap();
    drop_stored_identity(&mut world, ling, clone);
    assert!(!has_identity(&world, ling, victim));
    assert!(has_free_disguise_slot(&world, ling));
    assert!(
        !world
            .get::<ChangelingDevoured>(victim)
            .unwrap()
            .devoured_by
            .contains(&ling)
    );
    // Последнюю безопасную личность не выбросить.
    let own = super::identity::data_from_original(&world, ling, ling)
        .unwrap()
        .identity
        .unwrap();
    drop_stored_identity(&mut world, ling, own);
    assert!(has_identity(&world, ling, ling));
}

#[test]
fn transform_takes_name_and_drop_frees_slot() {
    use super::components::{ChangelingTransformIdentityDrop, TransformDoAfter};
    use super::transform::{transform_into_now, ui_state};
    let (mut world, ling, victim) = setup();
    world.change_mob_state(victim, MobState::Dead, None);
    devour(&mut world, ling, victim);
    let clone = super::identity::data_from_original(&world, ling, victim)
        .unwrap()
        .identity
        .unwrap();
    let state = ui_state(&mut world, ling);
    assert_eq!(state.identities.len(), 2);
    assert!(state.can_drop);
    assert!(state.identities.iter().any(|e| e.current && !e.droppable));
    // Превращение после задержки: имя жертвы.
    let mut done = DoAfterDone {
        event: TransformDoAfter,
        user: ling,
        target: Some(clone),
        used: None,
        cancelled: false,
        handled: false,
        repeat: false,
        delay: 4.0,
    };
    world.raise(ling, &mut done);
    assert_eq!(
        astrocore_loc::EntityNameWorldExt::entity_name(&world, ling),
        "Joe Doe"
    );
    assert_eq!(
        world
            .get::<ChangelingIdentity>(ling)
            .unwrap()
            .current_identity,
        Some(clone)
    );
    // Своя личность теперь не текущая — её можно выбросить из окна.
    let own = super::identity::data_from_original(&world, ling, ling)
        .unwrap()
        .identity
        .unwrap();
    transform_into_now(&mut world, ling, own);
    let mut drop = astrocore_ui::BoundUiMessage {
        entity: ling,
        key: super::components::TRANSFORM_UI_KEY.to_owned(),
        actor: ling,
        message: ChangelingTransformIdentityDrop {
            identity: clone.to_bits(),
        },
    };
    world.raise(ling, &mut drop);
    assert!(!has_identity(&world, ling, victim));
}

#[test]
fn horror_form_costs_dna_and_ends_by_itself() {
    use super::components::{ChangelingHorror, ChangelingTransformIdentitySelect};
    use super::horror::{dna_to_time, time_to_dna, unlock_horror, update};
    use crate::fixed_point::FixedPoint2;
    use astrocore_ecs::GameTime;
    assert_eq!(dna_to_time(FixedPoint2::new(20), 3.0, 5.0), 65.0);
    assert_eq!(time_to_dna(35.0, 3.0, 5.0), FixedPoint2::new(10));
    assert_eq!(time_to_dna(2.0, 3.0, 5.0), FixedPoint2::ZERO);
    let (mut world, ling, _) = setup();
    unlock_horror(&mut world, ling);
    let horror = world
        .get::<ChangelingIdentity>(ling)
        .unwrap()
        .consumed_identities
        .iter()
        .filter_map(|d| d.identity)
        .find(|i| world.get::<ChangelingHorror>(*i).is_some())
        .expect("личность ужаса");
    assert!(
        world
            .get::<super::components::ChangelingUnremovableIdentity>(horror)
            .is_some()
    );
    assert!(!super::identity::is_safe(&mut world, horror));
    let select = |world: &mut World| {
        let mut message = astrocore_ui::BoundUiMessage {
            entity: ling,
            key: super::components::TRANSFORM_UI_KEY.to_owned(),
            actor: ling,
            message: ChangelingTransformIdentitySelect {
                identity: horror.to_bits(),
            },
        };
        world.raise(ling, &mut message);
    };
    // Без ДНК — нельзя.
    select(&mut world);
    assert!(world.get::<ChangelingHorror>(ling).is_none());
    world
        .get_mut::<crate::store::Store>(ling)
        .unwrap()
        .balance
        .insert("ChangelingDNA".into(), FixedPoint2::new(20));
    select(&mut world);
    let comp = world.get::<ChangelingHorror>(ling).expect("в форме ужаса");
    let start = world.resource::<GameTime>().cur_time().as_secs_f64();
    assert!((comp.end_time - (start + 65.0)).abs() < 1e-6);
    assert_eq!(
        world.get::<crate::store::Store>(ling).unwrap().balance["ChangelingDNA"],
        FixedPoint2::ZERO
    );
    // Время вышло — обратно в свой облик.
    let rate = f64::from(world.resource::<GameTime>().tick_rate);
    world.resource_mut::<GameTime>().tick.0 += (rate * 66.0) as u32;
    update(&mut world);
    assert!(world.get::<ChangelingHorror>(ling).is_none());
    let own = super::identity::data_from_original(&world, ling, ling)
        .unwrap()
        .identity;
    assert_eq!(
        world
            .get::<ChangelingIdentity>(ling)
            .unwrap()
            .current_identity,
        own
    );
}

#[test]
fn dna_sting_takes_identity_from_the_living() {
    use super::components::{DestructionResistance, STING_DNA_EVENT};
    let (mut world, ling, victim) = setup();
    let mut sting = ActionEvent {
        kind: STING_DNA_EVENT.into(),
        data: DataNode::null(),
        performer: ling,
        action: ling,
        target: Some(victim),
        coordinates: None,
        handled: false,
        toggle: false,
    };
    world.raise(ling, &mut sting);
    assert!(sting.handled);
    assert!(has_identity(&world, ling, victim));
    // Стойкость к разрушению.
    world
        .entity_mut(victim)
        .insert(DestructionResistance { enabled: true });
    let mut attempt = crate::destructible::DestructionAttempt::default();
    world.raise(victim, &mut attempt);
    assert!(attempt.cancelled);
}
