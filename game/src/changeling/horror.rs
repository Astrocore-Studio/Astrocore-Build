//! Форма ужаса генокрада: личность открывается покупкой, превращение в неё — сразу и
//! только при запасе ДНК; весь запас переходит во время формы (по 3 с за единицу и 5 с
//! сверху), форма даёт свои действия, выключает помеченные, лечит и снимает наручники;
//! по истечении времени генокрад принудительно возвращается в прежний облик и падает
//! оглушённым; досрочный выход возвращает остаток ДНК. Образец — `ChangelingHorrorSystem`,
//! `ServerChangelingHorrorSystem`, `ChangelingHorrorComponent`,
//! `ChangelingHorrorDisableComponent` SS14 @ 2f4a2aad.
//!
//! Как в SS14: компонент формы переносится на генокрада настройками клонирования; форма
//! не считается безопасной личностью.
//! Нет пока: счётчика секунд на значке тревоги (`GetGenericAlertCounterAmountEvent`).

use astrocore_audio::AudioWorldExt;
use astrocore_ecs::{EventWorldExt, GameTime, GameWorldExt, LifecycleWorldExt, Update};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::{EntityCoordinates, SpawnWorldExt};
use astrocore_math::Vec2;
use astrocore_prototypes::PrototypeWorldExt;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{
    AfterChangelingTransform, BeforeChangelingTransform, ChangelingAttemptTransformInto,
    ChangelingHorror, ChangelingHorrorDisable, ChangelingIdentity, ChangelingTransform,
    ChangelingUncountedIdentity, ChangelingUnremovableIdentity, IsIdentitySafe,
    UNLOCK_HORROR_EVENT,
};
use super::identity::{grant_identity, is_safe};
use super::transform::transform_into_now;
use crate::actions::ActionsWorldExt;
use crate::examine::loc;
use crate::fixed_point::FixedPoint2;
use crate::popups::{PopupType, PopupWorldExt};
use crate::store::Store;
use crate::store::purchase::ListingProductEvent;

/// Валюта генокрада (`_currency`).
pub const DNA: &str = "ChangelingDNA";
/// Тело формы ужаса (`_protoId`).
pub const HORROR_PROTOTYPE: &str = "MobHorror";

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

/// Время формы за ДНК (`DNAToTime`).
pub fn dna_to_time(dna: FixedPoint2, second_per_dna: f64, grace: f64) -> f64 {
    f64::from(dna.float()) * second_per_dna + grace
}

/// ДНК за оставшееся время (`TimeToDNA`).
pub fn time_to_dna(time: f64, second_per_dna: f64, grace: f64) -> FixedPoint2 {
    let dna = (((time - grace) / second_per_dna) as i32).max(0);
    FixedPoint2::new(dna)
}

fn dna_balance(world: &World, ling: Entity) -> Option<FixedPoint2> {
    world.get::<Store>(ling)?.balance.get(DNA).copied()
}

fn add_dna(world: &mut World, ling: Entity, amount: FixedPoint2) {
    if world.get::<Store>(ling).is_none() {
        return;
    }
    let currency = [(DNA.to_owned(), amount)].into_iter().collect();
    crate::store::balance::try_add_currency(world, &currency, ling);
}

/// Нельзя в форму без запаса ДНК (`OnChangelingTransformIntoEvent`).
fn on_attempt_into(world: &mut World, horror: Entity, event: &mut ChangelingAttemptTransformInto) {
    let minimum = world
        .get::<ChangelingHorror>(horror)
        .map_or(0, |h| h.minimum_dna);
    if dna_balance(world, event.changeling).is_some_and(|k| k >= FixedPoint2::new(minimum)) {
        return;
    }
    event.cancelled = true;
    event.reason = Some(loc(world, "changeling-horror-transform-fail", &[]));
}

/// Выход из формы (`OnBeforeTransform` формы): действия возвращаются, остаток — в ДНК.
fn on_leave(world: &mut World, ling: Entity, event: &BeforeChangelingTransform) {
    if world
        .get::<ChangelingHorror>(event.stored_identity)
        .is_some()
    {
        return;
    }
    let Some(comp) = world.get::<ChangelingHorror>(ling).cloned() else {
        return;
    };
    for action in world.actions_of(ling) {
        if world.get::<ChangelingHorrorDisable>(action).is_some() {
            world.set_action_enabled(action, true);
        }
    }
    crate::alerts::clear_alert(world, ling, &comp.time_alert);
    let left = comp.end_time - now(world);
    add_dna(
        world,
        ling,
        time_to_dna(left, comp.second_per_dna, comp.grace_period),
    );
    for action in comp.stored_actions {
        world.remove_action(ling, action);
    }
    if let Some(mut c) = world.get_mut::<ChangelingHorror>(ling) {
        c.stored_actions.clear();
    }
}

/// Вход в форму (`OnBeforeTransform` превращения): помеченные действия выключаются.
fn on_enter(world: &mut World, ling: Entity, event: &BeforeChangelingTransform) {
    if world
        .get::<ChangelingHorror>(event.stored_identity)
        .is_none()
    {
        return;
    }
    for action in world.actions_of(ling) {
        let Some(disable) = world.get::<ChangelingHorrorDisable>(action).copied() else {
            continue;
        };
        if disable.toggle_off {
            let toggled = world
                .get::<crate::actions::Action>(action)
                .is_some_and(|a| a.toggled);
            if toggled {
                world.perform_action(ling, action, None, None);
            }
            world.set_toggled(action, false);
        }
        world.set_action_enabled(action, false);
    }
}

/// Форма началась (`OnAfterTransform`).
fn on_after(world: &mut World, ling: Entity, event: &AfterChangelingTransform) {
    if world
        .get::<ChangelingHorror>(event.stored_identity)
        .is_none()
    {
        return;
    }
    let Some(comp) = world.get::<ChangelingHorror>(ling).cloned() else {
        return;
    };
    let mut duration = comp.grace_period;
    if let Some(dna) = dna_balance(world, ling) {
        add_dna(world, ling, -dna);
        duration = dna_to_time(dna, comp.second_per_dna, comp.grace_period);
    }
    let end = now(world) + duration;
    if let Some(mut c) = world.get_mut::<ChangelingHorror>(ling) {
        c.end_time = end;
        c.last_identity = event.previous_identity;
    }
    crate::alerts::show_alert(world, ling, &comp.time_alert, None);
    if comp.spawn_effects.is_some() {
        let effects = crate::entity_effects::parse_effects(world, comp.spawn_effects.as_ref());
        crate::entity_effects::apply_effects(world, ling, &effects, 1.0, None);
    }
    if let Some(cuff) = crate::cuffs::cuffs_of(world, ling).last().copied() {
        crate::cuffs::uncuff(world, ling, Some(ling), cuff);
    }
    if let Some(sound) = &comp.spawn_sound {
        world.play_entity(sound, ling, None);
    }
    let _ = world.spawn_attached(
        &comp.spawn_screech,
        EntityCoordinates::new(ling, Vec2::ZERO),
    );
    let mut stored = Vec::new();
    for proto in comp.actions.iter().flatten() {
        if let Some(action) = world.add_action(ling, proto, None) {
            stored.push(action);
        }
    }
    if let Some(mut c) = world.get_mut::<ChangelingHorror>(ling) {
        c.stored_actions.extend(stored);
    }
}

/// Открыть форму (`OnUnlock`): личность из тела формы, не считается и не выбрасывается.
pub fn unlock_horror(world: &mut World, ling: Entity) {
    let Ok(body) = world.spawn_prototype(HORROR_PROTOTYPE) else {
        return;
    };
    world.initialize_and_start(body, true);
    if let Some(identity) = grant_identity(world, ling, body, false) {
        world.ensure_comp::<ChangelingUncountedIdentity>(identity);
        world.ensure_comp::<ChangelingUnremovableIdentity>(identity);
    }
    world.queue_delete(body);
}

/// Время формы вышло (`ServerChangelingHorrorSystem.Update`).
pub fn update(world: &mut World) {
    let time = now(world);
    let mut horrors: Vec<Entity> = world
        .query_filtered::<Entity, (
            bevy_ecs::query::With<ChangelingHorror>,
            bevy_ecs::query::With<ChangelingIdentity>,
        )>()
        .iter(world)
        .collect();
    horrors.sort();
    for ling in horrors {
        let Some(comp) = world.get::<ChangelingHorror>(ling).cloned() else {
            continue;
        };
        if time <= comp.end_time {
            continue;
        }
        let identities = world
            .get::<ChangelingIdentity>(ling)
            .map(|c| c.consumed_identities.clone())
            .unwrap_or_default();
        let back = comp
            .last_identity
            .filter(|last| identities.iter().any(|d| d.identity == Some(*last)));
        let target = match back {
            Some(last) => last,
            None => {
                let safe = identities
                    .iter()
                    .filter_map(|d| d.identity)
                    .find(|i| is_safe(world, *i));
                let Some(safe) = safe else {
                    continue;
                };
                safe
            }
        };
        world.ensure_comp::<ChangelingTransform>(ling);
        transform_into_now(world, ling, target);
        let user = [("user", LocArg::from(world.entity_name(ling)))];
        let own = loc(world, "changeling-horror-force-transform-self", &user);
        let others = loc(world, "changeling-horror-force-transform-others", &user);
        world.popup_entity_split(&own, &others, ling, ling, PopupType::MediumCaution);
        let stun = std::time::Duration::from_secs_f64(comp.stun_time);
        crate::stun::try_add_stun_duration(world, ling, stun, false);
        crate::stun::try_knockdown(world, ling, Some(stun), true, true, true, false);
    }
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<ChangelingHorror, ChangelingAttemptTransformInto>(on_attempt_into);
    world.subscribe::<ChangelingHorror, BeforeChangelingTransform>(|world, ling, event| {
        on_leave(world, ling, event);
    });
    world.subscribe::<ChangelingTransform, BeforeChangelingTransform>(|world, ling, event| {
        on_enter(world, ling, event);
    });
    world.subscribe::<ChangelingHorror, AfterChangelingTransform>(|world, ling, event| {
        on_after(world, ling, event);
    });
    world.subscribe::<ChangelingHorror, IsIdentitySafe>(|_, _, event| event.is_safe = false);
    world.subscribe::<ChangelingIdentity, ListingProductEvent>(|world, ling, event| {
        if event.kind == UNLOCK_HORROR_EVENT {
            unlock_horror(world, ling);
        }
    });
    world.add_game_systems(Update, update);
}
