//! Крюк для мяса: тушу (то, что можно разделать) подвешивают перетаскиванием на крюк за
//! несколько секунд; на крюке она получает колотый урон, раз в 10 с — ещё немного урона, и
//! ничего не может делать. Режущим инструментом её разделывают: каждый раз выпадает один
//! кусок из списка (с именем жертвы), туша получает режущий урон, а когда куски кончаются —
//! разрывается. Живую разделывать дольше, мёртвую — вдвое быстрее. Снять с крюка — глаголом.
//! Образец — `SharedKitchenSpikeSystem`, `KitchenSpikeComponent`, `KitchenSpikeHookedComponent`,
//! `KitchenSpikeVictimComponent`, `ButcherableComponent` SS14 @ 2f4a2aad.

use std::time::Duration;

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{
    ComponentInit, EventWorldExt, GameTime, GameWorldExt, MetaData, RegistryWorldExt, Update,
};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::{
    ContainerIsInsertingAttempt, ContainerKind, ContainerWorldExt, EntInsertedIntoContainer,
    EntRemovedFromContainer, TransformWorldExt,
};
use astrocore_net::AppearanceWorldExt;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::action_blocker::{AttackAttempt, DropAttempt, PickupAttempt, ThrowAttempt, UseAttempt};
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::container_fill::EntitySpawnEntry;
use crate::damage::{DamageSpecifier, DamageableWorldExt};
use crate::destructible::Destroyed;
use crate::do_after::{DoAfterArgs, DoAfterDone, DoAfterWorldExt};
use crate::drag_drop::{CanDropTarget, DragDropTarget};
use crate::examine::{Examined, examine_text, loc};
use crate::fixed_point::FixedPoint2;
use crate::interaction::{AccessibleOverride, InteractHand, InteractUsing, InteractionWorldExt};
use crate::inventory::{EquipAttempt, UnequipAttempt};
use crate::mobs::MobStateWorldExt;
use crate::mouse_rotator::ChangeDirectionAttempt;
use crate::popups::{PopupType, PopupWorldExt};
use crate::tools::{Tool, quality_name};
use crate::verbs::{GetVerbs, Verb, VerbKind};

/// Ключ вида (`KitchenSpikeVisuals.Status`) и его значения (`KitchenSpikeStatus`).
pub const STATUS: &str = "enum.KitchenSpikeVisuals.Status";
pub const EMPTY: &str = "Empty";
pub const BLOODY: &str = "Bloody";

fn slicing() -> String {
    "Slicing".into()
}

fn body() -> String {
    "body".into()
}

fn spike_sound() -> SoundSpecifier {
    SoundSpecifier::collection("Spike")
}

fn butcher_sound() -> SoundSpecifier {
    SoundSpecifier::collection("SpikeButcher")
}

fn damage(kind: &str, amount: i32) -> DamageSpecifier {
    DamageSpecifier::new([(kind, FixedPoint2::new(amount))])
}

fn spike_damage() -> DamageSpecifier {
    damage("Piercing", 10)
}

fn butcher_damage() -> DamageSpecifier {
    damage("Slash", 20)
}

fn time_damage() -> DamageSpecifier {
    // Существа разрываются только от ударного урона (по крайней мере пока).
    damage("Blunt", 1)
}

fn ten() -> f32 {
    10.0
}

fn seven() -> f32 {
    7.0
}

fn eight() -> f32 {
    8.0
}

fn half() -> f32 {
    0.5
}

/// Крюк (`KitchenSpikeComponent`). Времена — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KitchenSpike {
    #[serde(default = "slicing")]
    pub required_tool_quality: String,
    #[serde(default = "body")]
    pub container_id: String,
    #[serde(default = "spike_sound")]
    pub spike_sound: SoundSpecifier,
    #[serde(default = "butcher_sound")]
    pub butcher_sound: SoundSpecifier,
    #[serde(default = "spike_damage")]
    pub spike_damage: DamageSpecifier,
    #[serde(default = "butcher_damage")]
    pub butcher_damage: DamageSpecifier,
    #[serde(default = "time_damage")]
    pub time_damage: DamageSpecifier,
    /// Время сервера следующего урона.
    #[serde(skip)]
    pub next_damage: Duration,
    #[serde(default = "ten")]
    pub damage_interval: f32,
    #[serde(default = "seven")]
    pub hook_delay: f32,
    #[serde(default = "ten")]
    pub unhook_delay: f32,
    #[serde(default = "eight")]
    pub butcher_delay_alive: f32,
    #[serde(default = "half")]
    pub butcher_modifier_dead: f32,
}

/// Висит на крюке (`KitchenSpikeHookedComponent`): ничего не может делать.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq)]
pub struct KitchenSpikeHooked;

/// Уже разделывали (`KitchenSpikeVictimComponent`): видно при осмотре.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq)]
pub struct KitchenSpikeVictim;

/// Можно разделать (`ButcherableComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Butcherable {
    #[serde(default, rename = "spawned")]
    pub spawned_entities: Vec<EntitySpawnEntry>,
    #[serde(default = "eight")]
    pub butcher_delay: f32,
}

/// Подвесить (`SpikeHookDoAfterEvent`).
#[derive(Debug, Clone, Copy)]
pub struct SpikeHookDoAfter;

/// Снять (`SpikeUnhookDoAfterEvent`).
#[derive(Debug, Clone, Copy)]
pub struct SpikeUnhookDoAfter;

/// Отрезать кусок (`SpikeButcherDoAfterEvent`).
#[derive(Debug, Clone, Copy)]
pub struct SpikeButcherDoAfter;

fn now(world: &World) -> Duration {
    world.resource::<GameTime>().cur_time()
}

/// Кто висит на крюке.
pub fn victim(world: &World, spike: Entity) -> Option<Entity> {
    let id = world.get::<KitchenSpike>(spike)?.container_id.clone();
    world.container(spike, &id)?.entities().first().copied()
}

fn container_id(world: &World, spike: Entity) -> Option<String> {
    world
        .get::<KitchenSpike>(spike)
        .map(|s| s.container_id.clone())
}

/// Сообщение себе и другим: себя подвешивают иначе, чем другого (`ShowPopups`).
fn show_popups(world: &mut World, keys: [&str; 4], user: Entity, victim: Entity, hook: Entity) {
    let [self_self, self_others, other_self, other_others] = keys;
    let hook_arg = LocArg::from(world.entity_arg(hook));
    let victim_arg = LocArg::from(world.entity_arg(victim));
    let (mine, others) = if user == victim {
        (
            loc(world, self_self, &[("hook", hook_arg.clone())]),
            loc(
                world,
                self_others,
                &[("victim", victim_arg), ("hook", hook_arg)],
            ),
        )
    } else {
        let user_arg = LocArg::from(world.entity_arg(user));
        (
            loc(
                world,
                other_self,
                &[("victim", victim_arg.clone()), ("hook", hook_arg.clone())],
            ),
            loc(
                world,
                other_others,
                &[
                    ("user", user_arg),
                    ("victim", victim_arg),
                    ("hook", hook_arg),
                ],
            ),
        )
    };
    world.popup_entity_split(&mine, &others, hook, user, PopupType::MediumCaution);
}

fn need_tool_popup(world: &mut World, spike: Entity, victim: Entity, user: Entity) {
    let Some(quality) = world
        .get::<KitchenSpike>(spike)
        .map(|s| s.required_tool_quality.clone())
    else {
        return;
    };
    let target = LocArg::from(world.entity_arg(victim));
    let quality = quality_name(world, &quality);
    let text = loc(
        world,
        "comp-kitchen-spike-need-tool-quality",
        &[("target", target), ("quality", quality.into())],
    );
    world.popup_entity_for(&text, spike, user, PopupType::Medium);
}

fn log(world: &mut World, log_type: LogType, impact: LogImpact, text: String) {
    add_admin_log(world, log_type, impact, &text, &[], &[]);
}

fn humanoid(world: &World, entity: Entity) -> bool {
    world.get::<crate::body::HumanoidProfile>(entity).is_some()
}

fn on_interact_using(world: &mut World, spike: Entity, event: &mut InteractUsing) {
    let Some(victim) = victim(world, spike) else {
        return;
    };
    let Some(butcherable) = world.get::<Butcherable>(victim).cloned() else {
        return;
    };
    if event.handled {
        return;
    }
    let user = event.user;
    let victim_arg = LocArg::from(world.entity_arg(victim));
    if butcherable.spawned_entities.is_empty() {
        let text = loc(
            world,
            "comp-kitchen-spike-butcher-empty",
            &[("victim", victim_arg)],
        );
        world.popup_entity_for(&text, spike, user, PopupType::MediumCaution);
        return;
    }
    event.handled = true;
    let Some(spike_component) = world.get::<KitchenSpike>(spike).cloned() else {
        return;
    };
    let speed = world
        .get::<Tool>(event.used)
        .filter(|t| t.qualities.contains(&spike_component.required_tool_quality))
        .map(|t| t.speed_modifier);
    let Some(speed) = speed else {
        need_tool_popup(world, spike, victim, user);
        return;
    };
    let user_arg = LocArg::from(world.entity_arg(user));
    let mine = loc(
        world,
        "comp-kitchen-spike-begin-butcher-self",
        &[("victim", victim_arg.clone())],
    );
    let others = loc(
        world,
        "comp-kitchen-spike-begin-butcher",
        &[("user", user_arg), ("victim", victim_arg)],
    );
    world.popup_entity_split(&mine, &others, spike, user, PopupType::MediumCaution);
    let mut delay = butcherable.butcher_delay / speed;
    if world.is_mob_alive(victim) {
        delay += spike_component.butcher_delay_alive;
    } else {
        delay *= spike_component.butcher_modifier_dead;
    }
    let mut args = DoAfterArgs::new(
        user,
        f64::from(delay),
        Some(victim),
        Some(event.used),
        Some(spike),
    );
    args.break_on_damage = true;
    args.break_on_move = true;
    args.need_hand = true;
    world.try_start_do_after(args, SpikeButcherDoAfter);
}

fn on_butcher_done(world: &mut World, spike: Entity, event: &mut DoAfterDone<SpikeButcherDoAfter>) {
    if event.handled || event.cancelled || event.used.is_none() {
        return;
    }
    let Some(victim) = event.target else {
        return;
    };
    let Some(mut butcherable) = world.get::<Butcherable>(victim).cloned() else {
        return;
    };
    if butcherable.spawned_entities.is_empty() {
        return;
    }
    let user = event.user;
    let victim_arg = LocArg::from(world.entity_arg(victim));
    let user_arg = LocArg::from(world.entity_arg(user));
    let mine = loc(
        world,
        "comp-kitchen-spike-butcher-self",
        &[("victim", victim_arg.clone())],
    );
    let others = loc(
        world,
        "comp-kitchen-spike-butcher",
        &[("user", user_arg), ("victim", victim_arg.clone())],
    );
    world.popup_entity_split(&mine, &others, spike, user, PopupType::MediumCaution);
    // Случайный кусок из списка.
    let count = butcherable.spawned_entities.len() as i32;
    let index = crate::random::random(world).range(0, count) as usize;
    let mut entry = butcherable.spawned_entities[index].clone();
    if let Some(prototype) = entry.id.clone()
        && let Some(meat) = crate::entity_effects::spawn_next_to(world, &prototype, spike)
    {
        let name = world.entity_name(meat);
        let text = loc(
            world,
            "comp-kitchen-spike-meat-name",
            &[("name", name.into()), ("victim", victim_arg)],
        );
        if let Some(mut meta) = world.get_mut::<MetaData>(meat) {
            meta.name = Some(text);
        }
    }
    entry.amount -= 1;
    if entry.amount <= 0 {
        butcherable.spawned_entities.remove(index);
    } else {
        butcherable.spawned_entities[index] = entry;
    }
    let empty = butcherable.spawned_entities.is_empty();
    world.entity_mut(victim).insert(butcherable);
    let text = format!(
        "{} {} {} on the {}",
        world.entity_name(user),
        if empty {
            "finished butchering"
        } else {
            "butchered"
        },
        world.entity_name(victim),
        world.entity_name(spike)
    );
    if empty {
        // Больше нечего отрезать — туша разрывается.
        crate::gibbing::gib(world, victim, true);
        let impact = if humanoid(world, victim) {
            LogImpact::Extreme
        } else {
            LogImpact::High
        };
        log(world, LogType::Gib, impact, text);
    } else {
        world.entity_mut(victim).insert(KitchenSpikeVictim);
        if let Some(damage) = world
            .get::<KitchenSpike>(spike)
            .map(|s| s.butcher_damage.clone())
        {
            world.change_damage(victim, &damage, true, true, None);
        }
        log(world, LogType::Action, LogImpact::Medium, text);
    }
    if let Some(sound) = world
        .get::<KitchenSpike>(spike)
        .map(|s| s.butcher_sound.clone())
    {
        world.play_entity(&sound, spike, None);
    }
    event.handled = true;
}

fn on_drag_drop(world: &mut World, spike: Entity, event: &mut DragDropTarget) {
    if event.handled {
        return;
    }
    let Some(delay) = world.get::<KitchenSpike>(spike).map(|s| s.hook_delay) else {
        return;
    };
    show_popups(
        world,
        [
            "comp-kitchen-spike-begin-hook-self",
            "comp-kitchen-spike-begin-hook-self-other",
            "comp-kitchen-spike-begin-hook-other-self",
            "comp-kitchen-spike-begin-hook-other",
        ],
        event.user,
        event.dragged,
        spike,
    );
    let mut args = DoAfterArgs::new(
        event.user,
        f64::from(delay),
        Some(event.dragged),
        None,
        Some(spike),
    );
    args.break_on_damage = true;
    args.break_on_move = true;
    args.need_hand = true;
    world.try_start_do_after(args, SpikeHookDoAfter);
    event.handled = true;
}

fn on_hook_done(world: &mut World, spike: Entity, event: &mut DoAfterDone<SpikeHookDoAfter>) {
    if event.handled || event.cancelled {
        return;
    }
    let Some(target) = event.target else {
        return;
    };
    let Some(id) = container_id(world, spike) else {
        return;
    };
    if world.insert_into_container(target, spike, &id).is_ok() {
        show_popups(
            world,
            [
                "comp-kitchen-spike-hook-self",
                "comp-kitchen-spike-hook-self-other",
                "comp-kitchen-spike-hook-other-self",
                "comp-kitchen-spike-hook-other",
            ],
            event.user,
            target,
            spike,
        );
        // Гуманоидов — с высокой важностью, чтобы новички попали в тревоги админов.
        let impact = if humanoid(world, target) {
            LogImpact::High
        } else {
            LogImpact::Medium
        };
        let text = format!(
            "{} put {} on the {}",
            world.entity_name(event.user),
            world.entity_name(target),
            world.entity_name(spike)
        );
        log(world, LogType::Action, impact, text);
        if let Some(sound) = world
            .get::<KitchenSpike>(spike)
            .map(|s| s.spike_sound.clone())
        {
            world.play_entity(&sound, spike, None);
        }
    }
    event.handled = true;
}

/// Снять с крюка (`TryUnhook`).
pub fn try_unhook(world: &mut World, spike: Entity, user: Entity, target: Entity) {
    let Some(delay) = world.get::<KitchenSpike>(spike).map(|s| s.unhook_delay) else {
        return;
    };
    show_popups(
        world,
        [
            "comp-kitchen-spike-begin-unhook-self",
            "comp-kitchen-spike-begin-unhook-self-other",
            "comp-kitchen-spike-begin-unhook-other-self",
            "comp-kitchen-spike-begin-unhook-other",
        ],
        user,
        target,
        spike,
    );
    let mut args = DoAfterArgs::new(user, f64::from(delay), Some(target), None, Some(spike));
    args.break_on_damage = user != target;
    args.break_on_move = true;
    args.need_hand = false;
    world.try_start_do_after(args, SpikeUnhookDoAfter);
}

fn on_unhook_done(world: &mut World, spike: Entity, event: &mut DoAfterDone<SpikeUnhookDoAfter>) {
    if event.handled || event.cancelled {
        return;
    }
    let Some(target) = event.target else {
        return;
    };
    if victim(world, spike) == Some(target) && world.remove_from_container(target, None).is_ok() {
        show_popups(
            world,
            [
                "comp-kitchen-spike-unhook-self",
                "comp-kitchen-spike-unhook-self-other",
                "comp-kitchen-spike-unhook-other-self",
                "comp-kitchen-spike-unhook-other",
            ],
            event.user,
            target,
            spike,
        );
        let text = format!(
            "{} took {} off the {}",
            world.entity_name(event.user),
            world.entity_name(target),
            world.entity_name(spike)
        );
        log(world, LogType::Action, LogImpact::Medium, text);
        if let Some(sound) = world
            .get::<KitchenSpike>(spike)
            .map(|s| s.spike_sound.clone())
        {
            world.play_entity(&sound, spike, None);
        }
    }
    event.handled = true;
}

fn on_verbs(world: &mut World, spike: Entity, event: &mut GetVerbs) {
    if event.kind != VerbKind::Other {
        return;
    }
    let Some(target) = victim(world, spike) else {
        return;
    };
    let user = event.user;
    let text = loc(world, "comp-kitchen-spike-unhook-verb", &[]);
    event
        .verbs
        .push(Verb::new(VerbKind::Other, text, move |world| {
            try_unhook(world, spike, user, target);
        }));
}

fn on_examined(world: &mut World, spike: Entity, event: &mut Examined) {
    let Some(victim) = victim(world, spike) else {
        return;
    };
    let victim_arg = LocArg::from(world.entity_arg(victim));
    let text = loc(
        world,
        "comp-kitchen-spike-hooked",
        &[("victim", victim_arg)],
    );
    // В конце осмотра, чтобы смотрелось хорошо.
    event.push_markup(text, -1);
    let examiner = event.examiner;
    let lines = examine_text(world, examiner, victim);
    if !lines.is_empty() {
        event.push_markup(lines.join("\n"), -2);
    }
}

fn update(world: &mut World) {
    let time = now(world);
    let due: Vec<(Entity, Entity, DamageSpecifier)> = world
        .query::<(Entity, &KitchenSpike)>()
        .iter(world)
        .filter(|(_, s)| s.next_damage <= time)
        .map(|(e, s)| (e, s.time_damage.clone()))
        .collect::<Vec<_>>()
        .into_iter()
        .filter_map(|(e, d)| Some((e, victim(world, e)?, d)))
        .collect();
    for (spike, victim, damage) in due {
        if let Some(mut component) = world.get_mut::<KitchenSpike>(spike) {
            let interval = Duration::from_secs_f32(component.damage_interval);
            component.next_damage += interval;
        }
        world.change_damage(victim, &damage, true, true, None);
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<KitchenSpike>();
    world.register_data_component::<Butcherable>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<KitchenSpike, ComponentInit>(|world, spike, _| {
        if let Some(id) = container_id(world, spike) {
            world.ensure_container(spike, &id, ContainerKind::Slot);
        }
    });
    world.subscribe::<KitchenSpike, ContainerIsInsertingAttempt>(|world, _, event| {
        if !event.cancelled && world.get::<Butcherable>(event.entity).is_none() {
            event.cancelled = true;
        }
    });
    world.subscribe::<KitchenSpike, EntInsertedIntoContainer>(|world, spike, event| {
        let entity = event.entity;
        world.entity_mut(entity).insert(KitchenSpikeHooked);
        if let Some(damage) = world
            .get::<KitchenSpike>(spike)
            .map(|s| s.spike_damage.clone())
        {
            world.change_damage(entity, &damage, true, true, None);
        }
        let next = now(world);
        if let Some(mut component) = world.get_mut::<KitchenSpike>(spike) {
            component.next_damage = next + Duration::from_secs_f32(component.damage_interval);
        }
        world.set_appearance(spike, STATUS, BLOODY);
    });
    world.subscribe::<KitchenSpike, EntRemovedFromContainer>(|world, spike, event| {
        let entity = event.entity;
        world.entity_mut(entity).remove::<KitchenSpikeHooked>();
        if let Some(damage) = world
            .get::<KitchenSpike>(spike)
            .map(|s| s.spike_damage.clone())
        {
            world.change_damage(entity, &damage, true, true, None);
        }
        world.set_appearance(spike, STATUS, EMPTY);
    });
    world.subscribe::<KitchenSpike, InteractHand>(|world, spike, event| {
        let Some(victim) = victim(world, spike) else {
            return;
        };
        if event.handled {
            return;
        }
        need_tool_popup(world, spike, victim, event.user);
        event.handled = true;
    });
    world.subscribe::<KitchenSpike, InteractUsing>(on_interact_using);
    world.subscribe::<KitchenSpike, CanDropTarget>(|world, spike, event| {
        if event.handled {
            return;
        }
        let Some(id) = container_id(world, spike) else {
            return;
        };
        event.can_drop = world.can_insert(event.dragged, spike, &id).is_ok();
        event.handled = true;
    });
    world.subscribe::<KitchenSpike, DragDropTarget>(on_drag_drop);
    world.subscribe::<KitchenSpike, DoAfterDone<SpikeHookDoAfter>>(on_hook_done);
    world.subscribe::<KitchenSpike, DoAfterDone<SpikeUnhookDoAfter>>(on_unhook_done);
    world.subscribe::<KitchenSpike, DoAfterDone<SpikeButcherDoAfter>>(on_butcher_done);
    world.subscribe::<KitchenSpike, Examined>(on_examined);
    world.subscribe::<KitchenSpike, GetVerbs>(on_verbs);
    world.subscribe::<KitchenSpike, Destroyed>(|world, spike, _| {
        let Some(at) = world.coordinates(spike) else {
            return;
        };
        if let Some(victim) = victim(world, spike) {
            let _ = world.remove_from_container(victim, Some(at));
        }
    });
    world.subscribe::<KitchenSpikeVictim, Examined>(|world, entity, event| {
        let target = LocArg::from(world.entity_arg(entity));
        let text = loc(
            world,
            "comp-kitchen-spike-victim-examine",
            &[("target", target)],
        );
        event.push_markup(text, 0);
    });
    // На крюке ничего не сделать.
    world.subscribe::<KitchenSpikeHooked, ChangeDirectionAttempt>(|_, _, e| e.cancelled = true);
    world.subscribe::<KitchenSpikeHooked, UseAttempt>(|_, _, e| e.cancelled = true);
    world.subscribe::<KitchenSpikeHooked, ThrowAttempt>(|_, _, e| e.cancelled = true);
    world.subscribe::<KitchenSpikeHooked, DropAttempt>(|_, _, e| e.cancelled = true);
    world.subscribe::<KitchenSpikeHooked, AttackAttempt>(|_, _, e| e.cancelled = true);
    world.subscribe::<KitchenSpikeHooked, PickupAttempt>(|_, _, e| e.cancelled = true);
    world.subscribe::<KitchenSpikeHooked, EquipAttempt>(|_, entity, e| {
        if e.user == entity {
            e.cancelled = true;
        }
    });
    world.subscribe::<KitchenSpikeHooked, UnequipAttempt>(|_, entity, e| {
        if e.user == entity {
            e.cancelled = true;
        }
    });
    // Висящего можно трогать, если доступен сам крюк.
    world.subscribe::<KitchenSpikeHooked, AccessibleOverride>(|world, entity, event| {
        if event.accessible || event.target != entity {
            return;
        }
        let Some(parent) = world.containing_container(entity).map(|h| h.owner) else {
            return;
        };
        if !world.is_accessible(event.user, parent) {
            return;
        }
        event.accessible = true;
        event.handled = true;
    });
    world.add_game_systems(Update, update);
}

#[cfg(test)]
mod tests;
