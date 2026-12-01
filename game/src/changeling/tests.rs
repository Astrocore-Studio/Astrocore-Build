use astrocore_data::DataNode;
use astrocore_ecs::{EventWorldExt, MetaData};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::ChangelingSlug;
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
  - type: Inventory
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
  - type: ChangelingFleshClothingAbility
    clothingPrototypes:
      mask: ChangelingFleshClothingMask
- type: inventoryTemplate
  id: human
  slots:
  - name: mask
    slotFlags: MASK
    uiWindowPos: 1,1
    strippingWindowPos: 1,1
    displayName: Mask
- type: entity
  id: ClothingMaskGas
  name: gas mask
  components:
  - type: Item
  - type: Clothing
    slots: [ mask ]
- type: entity
  id: ChangelingFleshClothingMask
  components:
  - type: Item
  - type: Clothing
    slots: [ mask ]
  - type: ChangelingFleshClothing
  - type: ChameleonClothing
    slot: [ MASK ]
- type: entity
  id: ActionChangelingStasis
  name: stasis
  components:
  - type: Action
    raiseOnAction: true
  - type: InstantAction
    event: !type:ChangelingStasisActionEvent
  - type: RegenerativeStasisAction
    bonusCooldownPerDamage: 0.675
    minStasisCooldown: 45
    maxStasisCooldown: 180
- type: entity
  id: ActionChangelingTakeOverCorpse
  components:
  - type: Action
  - type: EntityTargetAction
    event: !type:ChangelingTakeOverCorpseActionEvent
- type: entity
  id: MobHeadSlug
  components:
  - type: ChangelingSlug
    autoStasisDurationMultiplier: 0.5
- type: entity
  id: ChangelingCloner
  components:
  - type: Appearance
  - type: ChangelingCloner
    reusable: false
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

#[test]
fn stasis_kills_heals_on_exit_and_blocks_ghosting() {
    use crate::actions::ActionsWorldExt;
    use crate::damage::{DamageSpecifier, DamageableWorldExt};
    use crate::fixed_point::FixedPoint2;
    use astrocore_loc::EntityNameWorldExt;
    let (mut world, ling, _) = setup();
    let action = world
        .add_action(ling, "ActionChangelingStasis", None)
        .unwrap();
    assert_eq!(world.entity_name(action), "stasis");
    let damage = DamageSpecifier::new([("Slash", FixedPoint2::new(80))]);
    world.change_damage(ling, &damage, true, false, None);
    world.perform_action(ling, action, None, None);
    assert!(world.is_mob_dead(ling));
    let comp = world
        .get::<components::RegenerativeStasisAction>(action)
        .unwrap();
    assert!(comp.is_in_stasis);
    assert_eq!(comp.initial_name.as_deref(), Some("stasis"));
    let cooldown = world
        .get::<crate::actions::Action>(action)
        .unwrap()
        .cooldown
        .unwrap();
    // 45 + 0.675 × 80 = 99 с.
    assert!((cooldown.end - cooldown.start - 99.0).abs() < 1e-6);
    assert!(world.get::<crate::actions::Action>(action).unwrap().toggled);
    assert_ne!(world.entity_name(action), "stasis");
    // В стазисе призраком не стать.
    let mind = crate::mind::create_mind(&mut world, None, Some("Ling"));
    let mut ghost = crate::ghost::GhostAttempt {
        mind,
        cancelled: false,
    };
    world.raise(ling, &mut ghost);
    assert!(ghost.cancelled);
    // Выход: исцеление и оживление.
    world.perform_action(ling, action, None, None);
    assert!(world.is_mob_alive(ling));
    assert_eq!(world.total_damage(ling), FixedPoint2::ZERO);
    assert_eq!(world.entity_name(action), "stasis");
    assert!(!world.get::<crate::actions::Action>(action).unwrap().toggled);
    // Ожил сам — стазис отменяется без исцеления.
    world.perform_action(ling, action, None, None);
    world.change_damage(ling, &damage, true, false, None);
    world.change_mob_state(ling, MobState::Alive, None);
    assert!(
        !world
            .get::<components::RegenerativeStasisAction>(action)
            .unwrap()
            .is_in_stasis
    );
    assert_eq!(world.total_damage(ling), FixedPoint2::new(80));
}

#[test]
fn slug_takes_over_dead_humanoid_but_not_changeling() {
    use super::components::TakeOverCorpseDoAfter;
    use super::stasis::can_take_over;
    let (mut world, ling, victim) = setup();
    let grid = station(&mut world);
    let slug = spawn_at(&mut world, "MobHeadSlug", grid, 4, 4);
    assert!(
        world
            .get::<ChangelingSlug>(slug)
            .unwrap()
            .action_entity
            .is_some()
    );
    world.change_mob_state(ling, MobState::Dead, None);
    assert!(!can_take_over(&mut world, slug, ling, false));
    assert!(!can_take_over(&mut world, slug, victim, false));
    world.change_mob_state(victim, MobState::Dead, None);
    assert!(can_take_over(&mut world, slug, victim, false));
    let mind = crate::mind::create_mind(&mut world, None, Some("Slug"));
    crate::mind::transfer_to(&mut world, mind, Some(slug), false, false);
    let mut done = DoAfterDone {
        event: TakeOverCorpseDoAfter,
        user: slug,
        target: Some(victim),
        used: None,
        cancelled: false,
        handled: false,
        repeat: false,
        delay: 5.0,
    };
    world.raise(slug, &mut done);
    assert_eq!(crate::mind::mind_of(&world, victim), Some(mind));
    astrocore_ecs::LifecycleWorldExt::flush_deletions(&mut world);
    assert!(world.get_entity(slug).is_err());
}

#[test]
fn cloner_draws_and_injects_identity_once() {
    use super::cloner::{draw, inject};
    use super::components::{ChangelingCloner, ChangelingClonerState};
    use astrocore_loc::EntityNameWorldExt;
    let (mut world, ling, victim) = setup();
    let grid = station(&mut world);
    let cloner = spawn_at(&mut world, "ChangelingCloner", grid, 2, 3);
    let other = spawn_at(&mut world, "MobHuman", grid, 3, 3);
    draw(&mut world, cloner, victim, ling);
    let comp = world.get::<ChangelingCloner>(cloner).unwrap().clone();
    assert_eq!(comp.state, ChangelingClonerState::Filled);
    let backup = comp.cloned_backup.unwrap();
    assert_eq!(world.entity_name(backup), "Joe Doe");
    inject(&mut world, cloner, other, ling);
    assert_eq!(world.entity_name(other), "Joe Doe");
    assert_eq!(
        world.get::<ChangelingCloner>(cloner).unwrap().state,
        ChangelingClonerState::Spent
    );
    super::cloner::reset(&mut world, cloner, None);
    assert_eq!(
        world.get::<ChangelingCloner>(cloner).unwrap().state,
        ChangelingClonerState::Empty
    );
    astrocore_ecs::LifecycleWorldExt::flush_deletions(&mut world);
    assert!(world.get_entity(backup).is_err());
}

#[test]
fn flesh_clothing_grows_in_empty_slots_and_withers_without_original() {
    use super::components::{ChangelingFleshClothing, ChangelingFleshClothingAbility};
    use super::flesh_clothing::{remove_redundant, spawn_clothing};
    use crate::inventory::{EquipOptions, InventoryWorldExt};
    let (mut world, ling, victim) = setup();
    let grid = station(&mut world);
    let mask = spawn_at(&mut world, "ClothingMaskGas", grid, 3, 2);
    let options = EquipOptions {
        silent: true,
        force: true,
        delay: false,
    };
    world.try_equip(victim, victim, mask, "mask", options);
    assert_eq!(world.slot_entity(victim, "mask"), Some(mask));
    let protos = world
        .get::<ChangelingFleshClothingAbility>(ling)
        .unwrap()
        .clothing_prototypes
        .clone();
    spawn_clothing(&mut world, ling, victim, &protos);
    let flesh = world.slot_entity(ling, "mask").unwrap();
    assert!(world.get::<ChangelingFleshClothing>(flesh).is_some());
    // Подражает маске личности.
    assert_eq!(
        astrocore_loc::EntityNameWorldExt::entity_name(&world, flesh),
        "gas mask"
    );
    let bare = spawn_at(&mut world, "MobHuman", grid, 5, 5);
    remove_redundant(&mut world, ling, bare);
    assert_eq!(world.slot_entity(ling, "mask"), None);
    // Значок выключает рост.
    let mut click = crate::alerts::AlertClicked {
        user: ling,
        alert_type: "ChangelingFleshClothing".into(),
        event: super::components::TOGGLE_FLESH_EVENT.into(),
        handled: false,
    };
    world.raise(ling, &mut click);
    assert!(click.handled);
    assert!(
        !world
            .get::<ChangelingFleshClothingAbility>(ling)
            .unwrap()
            .enabled
    );
}

#[test]
fn devour_counts_for_objectives_and_store_condition() {
    use super::components::ChangelingMindIdentityTracker;
    use super::objectives::{most_identities_progress, unique_identities_progress};
    let (mut world, ling, victim) = setup();
    let mind = crate::mind::create_mind(&mut world, None, Some("Ling"));
    crate::mind::transfer_to(&mut world, mind, Some(ling), false, false);
    let node = astrocore_data::parse_yaml(
        "!type:BuyerChangelingIdentityCountCondition\ncount: 1\nrequireDevour: true\n",
    )
    .unwrap();
    let condition = crate::store::conditions::ListingCondition::parse(&node).unwrap();
    let listing = crate::store::data::Listing::default();
    let check = |world: &World| {
        let args = crate::store::conditions::ConditionArgs {
            buyer: mind,
            store: Some(ling),
            listing: &listing,
        };
        condition.check(world, &args)
    };
    assert!(!check(&world));
    world.change_mob_state(victim, MobState::Dead, None);
    devour(&mut world, ling, victim);
    let tracker = *world.get::<ChangelingMindIdentityTracker>(mind).unwrap();
    assert_eq!((tracker.devoured, tracker.gained), (1, 1));
    assert!(check(&world));
    assert_eq!(unique_identities_progress(&world, mind, 2, true), 0.5);
    assert_eq!(unique_identities_progress(&world, mind, 0, true), 1.0);
    assert_eq!(most_identities_progress(&mut world, mind, true), 1.0);
    // Другой генокрад набрал больше: доля от «на одну больше лучшего».
    let rival = crate::mind::create_mind(&mut world, None, Some("Rival"));
    world
        .entity_mut(rival)
        .insert(ChangelingMindIdentityTracker {
            devoured: 2,
            gained: 2,
        });
    let progress = most_identities_progress(&mut world, mind, true);
    assert!((progress - 1.0 / 3.0).abs() < 1e-6);
}

#[test]
fn escape_identity_needs_target_disguise() {
    use super::components::ChangelingEscapeIdentityCondition;
    use super::objectives::escape_identity_progress;
    use super::transform::transform_into_now;
    let (mut world, ling, victim) = setup();
    let mind = crate::mind::create_mind(&mut world, None, Some("Ling"));
    crate::mind::transfer_to(&mut world, mind, Some(ling), false, false);
    let objective = world
        .spawn(ChangelingEscapeIdentityCondition {
            target_name: Some("Joe Doe".into()),
        })
        .id();
    assert_eq!(escape_identity_progress(&mut world, objective, mind), 0.0);
    world.change_mob_state(victim, MobState::Dead, None);
    devour(&mut world, ling, victim);
    let clone = super::identity::data_from_original(&world, ling, victim)
        .unwrap()
        .identity
        .unwrap();
    transform_into_now(&mut world, ling, clone);
    // В облике, но не на шаттле эвакуации.
    assert_eq!(escape_identity_progress(&mut world, objective, mind), 0.5);
}
