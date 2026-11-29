//! Конверт: письмо кладут в открытый конверт, его заклеивают (Alt-глагол, 1 с), заклеенный
//! не открыть иначе как разорвав (тоже 1 с) — тогда письмо выпадает в руку; в разорванный
//! ничего не положить. Образец — `EnvelopeSystem`, `EnvelopeComponent`,
//! `EnvelopeDoAfterEvent` SS14 @ 2f4a2aad.

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{EventWorldExt, RegistryWorldExt};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::do_after::{DoAfterArgs, DoAfterDone, DoAfterStart, DoAfterWorldExt};
use crate::examine::{Examined, loc};
use crate::item_slots::{ItemSlotEjectAttempt, ItemSlotInsertAttempt};
use crate::verbs::{GetVerbs, Verb, VerbKind};

/// Состояние конверта (`EnvelopeState`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum EnvelopeState {
    #[default]
    Open,
    Sealed,
    Torn,
}

fn letter_slot() -> String {
    "letter_slot".into()
}

fn one() -> f32 {
    1.0
}

fn seal_sound() -> Option<SoundSpecifier> {
    Some(SoundSpecifier::path("/Audio/Effects/packetrip.ogg"))
}

fn tear_sound() -> Option<SoundSpecifier> {
    Some(SoundSpecifier::path("/Audio/Effects/poster_broken.ogg"))
}

/// Конверт (`EnvelopeComponent`). Времена — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Envelope {
    #[serde(default)]
    pub state: EnvelopeState,
    #[serde(default = "letter_slot")]
    pub slot_id: String,
    /// Идёт заклеивание или разрывание.
    #[serde(skip)]
    pub busy: bool,
    #[serde(default = "one")]
    pub seal_delay: f32,
    #[serde(default = "one")]
    pub tear_delay: f32,
    #[serde(default = "seal_sound")]
    pub seal_sound: Option<SoundSpecifier>,
    #[serde(default = "tear_sound")]
    pub tear_sound: Option<SoundSpecifier>,
}

/// Заклеить или разорвать (`EnvelopeDoAfterEvent`).
#[derive(Debug, Clone, Copy)]
pub struct EnvelopeDoAfter;

fn state(world: &World, envelope: Entity) -> Option<EnvelopeState> {
    world.get::<Envelope>(envelope).map(|e| e.state)
}

fn try_start(world: &mut World, envelope: Entity, user: Entity, delay: f32) {
    if world.get::<Envelope>(envelope).is_none_or(|e| e.busy) {
        return;
    }
    let mut args = DoAfterArgs::new(user, f64::from(delay), Some(envelope), None, Some(envelope));
    args.break_on_damage = true;
    args.need_hand = true;
    args.break_on_hand_change = true;
    args.movement_threshold = 0.01;
    args.distance_threshold = Some(1.0);
    if world.try_start_do_after(args, EnvelopeDoAfter) != DoAfterStart::Refused
        && let Some(mut component) = world.get_mut::<Envelope>(envelope)
    {
        component.busy = true;
    }
}

fn on_verbs(world: &mut World, envelope: Entity, event: &mut GetVerbs) {
    if event.kind != VerbKind::Alternative || !event.can_access || !event.can_interact {
        return;
    }
    if world.get::<crate::hands::Hands>(event.user).is_none() {
        return;
    }
    let Some(component) = world.get::<Envelope>(envelope).cloned() else {
        return;
    };
    if component.state == EnvelopeState::Torn {
        return;
    }
    let user = event.user;
    let open = component.state == EnvelopeState::Open;
    let key = if open {
        "envelope-verb-seal"
    } else {
        "envelope-verb-tear"
    };
    let delay = if open {
        component.seal_delay
    } else {
        component.tear_delay
    };
    let text = loc(world, key, &[]);
    event
        .verbs
        .push(Verb::new(VerbKind::Alternative, text, move |world| {
            try_start(world, envelope, user, delay);
        }));
}

fn on_done(world: &mut World, envelope: Entity, event: &mut DoAfterDone<EnvelopeDoAfter>) {
    let Some(component) = world.get::<Envelope>(envelope).cloned() else {
        return;
    };
    if let Some(mut stored) = world.get_mut::<Envelope>(envelope) {
        stored.busy = false;
    }
    if event.cancelled {
        return;
    }
    let user = event.user;
    match component.state {
        EnvelopeState::Open => {
            if let Some(sound) = &component.seal_sound {
                world.play_entity(sound, envelope, None);
            }
            if let Some(mut stored) = world.get_mut::<Envelope>(envelope) {
                stored.state = EnvelopeState::Sealed;
            }
        }
        EnvelopeState::Sealed => {
            if let Some(sound) = &component.tear_sound {
                world.play_entity(sound, envelope, None);
            }
            if let Some(mut stored) = world.get_mut::<Envelope>(envelope) {
                stored.state = EnvelopeState::Torn;
            }
            crate::item_slots::try_eject_to_hands(world, envelope, &component.slot_id, Some(user));
        }
        EnvelopeState::Torn => {}
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Envelope>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<Envelope, Examined>(|world, envelope, event| {
        let key = match state(world, envelope) {
            Some(EnvelopeState::Sealed) => "envelope-sealed-examine",
            Some(EnvelopeState::Torn) => "envelope-torn-examine",
            _ => return,
        };
        let name = LocArg::from(world.entity_arg(envelope));
        let text = loc(world, key, &[("envelope", name)]);
        event.push_markup(text, 0);
    });
    world.subscribe::<Envelope, ItemSlotInsertAttempt>(|world, envelope, event| {
        if event.slot_entity == envelope && state(world, envelope) != Some(EnvelopeState::Open) {
            event.cancelled = true;
        }
    });
    world.subscribe::<Envelope, ItemSlotEjectAttempt>(|world, envelope, event| {
        if event.slot_entity == envelope && state(world, envelope) == Some(EnvelopeState::Sealed) {
            event.cancelled = true;
        }
    });
    world.subscribe::<Envelope, GetVerbs>(on_verbs);
    world.subscribe::<Envelope, DoAfterDone<EnvelopeDoAfter>>(on_done);
}

#[cfg(test)]
mod tests {
    use astrocore_ecs::GameWorldExt;

    use super::*;
    use crate::testing::{spawn_at, station, world_with};

    const PROTOTYPES: &str = r#"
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
  id: Letter
  components:
  - type: Item
  - type: Paper
- type: entity
  id: Mail
  components:
  - type: Item
  - type: Envelope
  - type: ItemSlots
    slots:
      letter_slot:
        whitelist:
          components: [ Paper ]
"#;

    fn run(world: &mut World, seconds: f32) {
        let rate = f32::from(world.resource::<astrocore_ecs::GameTime>().tick_rate);
        for _ in 0..(seconds * rate).ceil() as u32 {
            world.run_tick();
        }
    }

    #[test]
    fn sealed_envelope_keeps_the_letter_until_torn() {
        let mut world = world_with(PROTOTYPES);
        let grid = station(&mut world);
        let user = spawn_at(&mut world, "Human", grid, 2, 2);
        let mail = spawn_at(&mut world, "Mail", grid, 2, 2);
        let letter = spawn_at(&mut world, "Letter", grid, 2, 2);
        assert!(crate::item_slots::can_insert(
            &mut world,
            mail,
            "letter_slot",
            letter,
            false,
            Some(user)
        ));
        assert!(crate::item_slots::insert(
            &mut world,
            mail,
            "letter_slot",
            letter
        ));
        try_start(&mut world, mail, user, 1.0);
        run(&mut world, 1.1);
        assert_eq!(state(&world, mail), Some(EnvelopeState::Sealed));
        assert!(!crate::item_slots::can_eject(
            &mut world,
            mail,
            "letter_slot",
            Some(user)
        ));
        try_start(&mut world, mail, user, 1.0);
        run(&mut world, 1.1);
        assert_eq!(state(&world, mail), Some(EnvelopeState::Torn));
        assert!(crate::item_slots::slot_item(&world, mail, "letter_slot").is_none());
        // В разорванный ничего не положить.
        assert!(!crate::item_slots::can_insert(
            &mut world,
            mail,
            "letter_slot",
            letter,
            false,
            Some(user)
        ));
    }
}
