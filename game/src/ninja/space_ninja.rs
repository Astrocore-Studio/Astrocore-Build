//! Сам ниндзя: костюм, перчатки и катана за ним, заряд из батареи костюма, полоса заряда,
//! удар и попадание снимают невидимость, стрелять нельзя. Образец —
//! `SharedSpaceNinjaSystem`, `SpaceNinjaSystem` сервера SS14 @ 2f4a2aad.
//!
//! Как в SS14: попадание по ниндзя снимает невидимость с выключением сил костюма, удар
//! самого ниндзя — без выключения.

use astrocore_ecs::EventWorldExt;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{NinjaSuit, SpaceNinja};
use crate::action_grant::BindItem;
use crate::combat::{Attacked, MeleeAttack};
use crate::examine::loc;
use crate::guns::ShotAttempted;
use crate::popups::{PopupType, PopupWorldExt};

/// Ниндзя ли (`IsNinja`).
pub fn is_ninja(world: &World, uid: Entity) -> bool {
    world.get::<SpaceNinja>(uid).is_some()
}

/// Запомнить костюм (`AssignSuit`).
pub fn assign_suit(world: &mut World, ninja: Entity, suit: Option<Entity>) {
    if let Some(mut comp) = world.get_mut::<SpaceNinja>(ninja)
        && comp.suit != suit
    {
        comp.suit = suit;
    }
}

/// Запомнить перчатки (`AssignGloves`).
pub fn assign_gloves(world: &mut World, ninja: Entity, gloves: Option<Entity>) {
    if let Some(mut comp) = world.get_mut::<SpaceNinja>(ninja)
        && comp.gloves != gloves
    {
        comp.gloves = gloves;
    }
}

/// Батарея в костюме ниндзя (`GetNinjaBattery`).
pub fn ninja_battery(world: &World, user: Entity) -> Option<Entity> {
    let suit = world.get::<SpaceNinja>(user)?.suit?;
    crate::power_cell::battery_in_slot(world, suit)
}

/// Потратить заряд костюма (`TryUseCharge`).
pub fn try_use_charge(world: &mut World, user: Entity, charge: f32) -> bool {
    ninja_battery(world, user).is_some_and(|b| crate::battery::try_use_charge(world, b, charge))
}

/// Полоса заряда костюма (`SetSuitPowerAlert`): 8 делений.
pub fn set_suit_power_alert(world: &mut World, uid: Entity) {
    let Some(comp) = world.get::<SpaceNinja>(uid).cloned() else {
        return;
    };
    let battery = comp.suit.and_then(|_| ninja_battery(world, uid));
    let max = battery.and_then(|b| world.get::<crate::power::Battery>(b).map(|c| c.max_charge));
    match (battery, max) {
        (Some(battery), Some(max)) => {
            let charge = crate::battery::charge(world, battery).max(0.0);
            let severity =
                crate::temperature::round_to_levels(f64::from(charge), f64::from(max), 8);
            crate::alerts::show_alert(world, uid, &comp.suit_power_alert, Some(severity as i16));
        }
        _ => crate::alerts::clear_alert(world, uid, &comp.suit_power_alert),
    }
}

/// Полосы заряда всех ниндзя (`Update`).
pub fn update(world: &mut World) {
    let mut ninjas: Vec<Entity> = world
        .query_filtered::<Entity, bevy_ecs::query::With<SpaceNinja>>()
        .iter(world)
        .collect();
    ninjas.sort();
    for uid in ninjas {
        set_suit_power_alert(world, uid);
    }
}

/// Снять невидимость костюма (`TryRevealNinja`).
fn try_reveal(world: &mut World, uid: Entity, disable: bool) {
    let Some(suit) = world.get::<SpaceNinja>(uid).and_then(|n| n.suit) else {
        return;
    };
    if world.get::<NinjaSuit>(suit).is_some() {
        super::suit::reveal_ninja(world, suit, uid, disable);
    }
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<SpaceNinja, BindItem>(|world, uid, event| {
        if let Some(mut comp) = world.get_mut::<SpaceNinja>(uid)
            && comp.katana.is_none()
        {
            comp.katana = Some(event.item);
        }
    });
    world.subscribe::<SpaceNinja, Attacked>(|world, uid, _| try_reveal(world, uid, true));
    world.subscribe::<SpaceNinja, MeleeAttack>(|world, uid, _| try_reveal(world, uid, false));
    world.subscribe::<SpaceNinja, ShotAttempted>(|world, uid, event| {
        let text = loc(world, "gun-disabled", &[]);
        world.popup_entity_for(&text, uid, uid, PopupType::Small);
        event.cancelled = true;
    });
}
