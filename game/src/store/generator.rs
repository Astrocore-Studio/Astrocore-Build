//! Копилка валюты: со временем копит валюту до предела, магазин (сам или предметом)
//! забирает накопленное. Образец — `SharedStoreSystem.Generator`,
//! `StoreCurrencyGeneratorComponent` SS14 @ 2f4a2aad (кокон генокрада).
//!
//! Как в SS14: прибавка раз в задержку, пока копилка включена и не полна; обход копилок
//! прерывается целиком на первой, которой ещё рано, выключенной или полной (`return`
//! вместо `continue`); забрать может только магазин, прошедший белый и чёрный списки;
//! осмотр показывает накопленное (если задано — только подходящему магазину).

use astrocore_audio::AudioWorldExt;
use astrocore_ecs::{EventWorldExt, GameTime, GameWorldExt, MapInit, Update};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::balance::try_add_currency;
use super::components::{Store, StoreCurrencyGenerator};
use super::data::{Currencies, currency_prototype};
use crate::examine::{Examined, loc};
use crate::fixed_point::FixedPoint2;
use crate::interaction::{InteractHand, InteractUsing};
use crate::popups::{PopupType, PopupWorldExt};
use crate::whitelist::check_both;

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

/// Прибавки копилок (`UpdateGenerator`).
pub fn update_generators(world: &mut World) {
    let time = now(world);
    let mut generators: Vec<Entity> = world
        .query::<(Entity, &StoreCurrencyGenerator)>()
        .iter(world)
        .map(|(e, _)| e)
        .collect();
    generators.sort();
    for entity in generators {
        let Some(mut generator) = world.get_mut::<StoreCurrencyGenerator>(entity) else {
            continue;
        };
        if generator.next_generation_time > time {
            return;
        }
        generator.next_generation_time += generator.generation_delay;
        if !generator.enabled || generator.amount >= generator.max_amount {
            return;
        }
        let added = generator.generated_amount;
        generator.amount += added;
    }
}

/// Забрать накопленное в магазин `collector` (`AttemptCollection`).
pub fn attempt_collection(world: &mut World, generator: Entity, collector: Entity, user: Entity) {
    if world.get::<Store>(collector).is_none() {
        return;
    }
    let Some(comp) = world.get::<StoreCurrencyGenerator>(generator).cloned() else {
        return;
    };
    if !check_both(
        world,
        collector,
        comp.blacklist.as_ref(),
        comp.whitelist.as_ref(),
    ) {
        return;
    }
    let Some(proto) = currency_prototype(world, &comp.currency) else {
        return;
    };
    if comp.amount == FixedPoint2::ZERO {
        let text = loc(world, &comp.empty_popup, &[]);
        world.popup_entity_for(&text, generator, user, PopupType::Small);
        return;
    }
    // Как в SS14: сообщение и звук — для самого магазина.
    let user = collector;
    let currency: Currencies = [(proto.id.clone(), comp.amount)].into_iter().collect();
    if !try_add_currency(world, &currency, collector) {
        return;
    }
    let args = [
        ("amount", LocArg::from(comp.amount.double())),
        (
            "currency",
            LocArg::from(loc(world, &proto.display_name, &[])),
        ),
        ("entity", LocArg::from(world.entity_arg(generator))),
    ];
    let text = loc(world, &comp.collect_popup, &args);
    world.popup_entity_for(&text, generator, user, PopupType::Small);
    if let Some(mut g) = world.get_mut::<StoreCurrencyGenerator>(generator) {
        g.amount = FixedPoint2::ZERO;
    }
    if let Some(sound) = &comp.collect_sound {
        world.play_entity(sound, generator, None);
    }
}

fn on_examined(world: &mut World, generator: Entity, event: &mut Examined) {
    if !event.is_in_details_range {
        return;
    }
    let Some(comp) = world.get::<StoreCurrencyGenerator>(generator).cloned() else {
        return;
    };
    if comp.store_examinable
        && (world.get::<Store>(event.examiner).is_none()
            || !check_both(
                world,
                event.examiner,
                comp.blacklist.as_ref(),
                comp.whitelist.as_ref(),
            ))
    {
        return;
    }
    let Some(proto) = currency_prototype(world, &comp.currency) else {
        return;
    };
    let args = [
        ("amount", LocArg::from(comp.amount.double())),
        (
            "currency",
            LocArg::from(loc(world, &proto.display_name, &[])),
        ),
        ("entity", LocArg::from(world.entity_arg(generator))),
    ];
    let text = loc(world, "store-generator-examine", &args);
    event.push_markup(text, 0);
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<StoreCurrencyGenerator, MapInit>(|world, generator, _| {
        let time = now(world);
        if let Some(mut g) = world.get_mut::<StoreCurrencyGenerator>(generator) {
            g.next_generation_time = time + g.generation_delay;
        }
    });
    world.subscribe::<StoreCurrencyGenerator, InteractHand>(|world, generator, event| {
        attempt_collection(world, generator, event.user, event.user);
    });
    world.subscribe::<StoreCurrencyGenerator, InteractUsing>(|world, generator, event| {
        attempt_collection(world, generator, event.used, event.user);
    });
    world.subscribe::<StoreCurrencyGenerator, Examined>(on_examined);
    world.add_game_systems(Update, update_generators);
}
