//! Простые способности генокрада: растворение пут (наручники исчезают, тащащий оглушён,
//! лужа кислоты), жало ДНК (личность живого без поглощения), стойкость к разрушению.
//! Образец — `ChangelingAbilitySystem`, `ChangelingBiodegradeAbilityComponent`,
//! `DestructionResistanceSystem`, `DestructionResistanceComponent` SS14 @ 2f4a2aad.
//!
//! Как в SS14: растворение работает, только когда генокрад скован.
//! Нет пока: силков (`EnsnareableSystem`) — растворение снимает только наручники.

use astrocore_audio::AudioWorldExt;
use astrocore_ecs::{EventWorldExt, LifecycleWorldExt};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{
    BIODEGRADE_EVENT, ChangelingBiodegradeAbility, ChangelingIdentity, DestructionResistance,
    STING_DNA_EVENT,
};
use super::devour::can_devour_with;
use super::identity::grant_identity;
use crate::actions::ActionEvent;
use crate::destructible::DestructionAttempt;
use crate::examine::loc;
use crate::popups::{PopupType, PopupWorldExt};
use crate::pulling::PullingWorldExt;

/// Растворить путы (`OnBiodegradeAction`).
fn on_biodegrade(world: &mut World, uid: Entity, event: &mut ActionEvent) {
    if event.kind != BIODEGRADE_EVENT {
        return;
    }
    let performer = event.performer;
    if !crate::cuffs::is_cuffed(world, performer, false) {
        return;
    }
    let Some(comp) = world.get::<ChangelingBiodegradeAbility>(uid).cloned() else {
        return;
    };
    if let Some(puller) = world.puller_of(performer) {
        let stun = std::time::Duration::from_secs_f64(comp.puller_stun_duration);
        crate::stun::try_add_paralyze_duration(world, puller, Some(stun), true);
    }
    let cuffs = crate::cuffs::cuffs_of(world, performer);
    for cuff in &cuffs {
        crate::cuffs::uncuff(world, performer, Some(performer), *cuff);
    }
    event.handled = true;
    let restraint = cuffs
        .first()
        .map(|c| world.entity_name(*c))
        .unwrap_or_default();
    let args = [
        ("user", LocArg::from(world.entity_name(performer))),
        ("restraint", LocArg::from(restraint)),
    ];
    let own = loc(world, &comp.activated_popup_self, &args);
    let others = loc(world, &comp.activated_popup, &args);
    world.popup_entity_split(&own, &others, performer, performer, PopupType::LargeCaution);
    world.play_entity(&comp.activated_sound, performer, None);
    for cuff in cuffs {
        world.queue_delete(cuff);
    }
    if let Some(spill) = &comp.spill_solution {
        crate::puddle::try_spill_at_entity(world, performer, spill, false);
    }
}

/// Жало ДНК (`OnStingDna`): личность без поглощения, живого и в защите.
fn on_sting_dna(world: &mut World, ling: Entity, event: &mut ActionEvent) {
    if event.kind != STING_DNA_EVENT {
        return;
    }
    let Some(target) = event.target else {
        return;
    };
    if target == ling || !can_devour_with(world, ling, target, false, false, true) {
        return;
    }
    grant_identity(world, ling, target, false);
    event.handled = true;
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<ChangelingBiodegradeAbility, ActionEvent>(on_biodegrade);
    world.subscribe::<ChangelingIdentity, ActionEvent>(on_sting_dna);
    world.subscribe::<DestructionResistance, DestructionAttempt>(|world, uid, event| {
        if world
            .get::<DestructionResistance>(uid)
            .is_some_and(|d| d.enabled)
        {
            event.cancelled = true;
        }
    });
}
