//! Переработчики материалов: утилизатор (включается конвейером, мгновенно перерабатывает
//! предметы, упавшие в его щель) и промышленный гриндер (перерабатывает поданное в руки).
//! Предмет из белого и не из чёрного списка разбирается на материалы своего состава (они
//! сразу выпадают стопками) и химикаты (состав и сливаемый или измельчаемый раствор — в
//! буфер машины или лужей); у хранилищ содержимое высыпается. Обработка длится по сумме
//! материалов (не меньше минимума), прерывание обесточиванием уменьшает выход. Образец —
//! `SharedMaterialReclaimerSystem`, `MaterialReclaimerSystem` (сервер),
//! `MaterialReclaimerComponent`, `ActiveMaterialReclaimerComponent`,
//! `CollideMaterialReclaimerComponent`, `GotReclaimedEvent`, `RecyclerVisuals`,
//! `SharedStorageSystem.OnReclaimed` SS14 @ 2f4a2aad.
//!
//! Как в SS14: живых существ берёт только взломанный электромагнитом переработчик, поэтому
//! без взлома они не перерабатываются; звук — не чаще раза в 0,8 с; счётчик переработанного
//! виден при осмотре; поломка выключает машину; эффективность режет только химический состав,
//! раствор предмета переходит целиком; доля выхода при прерывании округляется до
//! целого (`Math.Round`), то есть 0 или 1. Взломанный работающий переработчик ранит
//! существо (`DamageOnEmag`, по умолчанию 35 рубящего) и разрывает его, если оно
//! разрушаемо; после этого машина в крови. Поломка снимает взлом. Нет пока: ремонта (`RepairedEvent`), самоубийства в утилизаторе
//! (`SuicideByEnvironmentEvent`), тайников и раздатчиков (`SecretStash`, `EntityProvider`).

use astrocore_audio::{AmbientSound, AudioWorldExt, SoundSpecifier, SoundStream};
use astrocore_ecs::{
    ComponentRemove, ComponentStartup, EventWorldExt, GameTime, GameWorldExt, LifecycleWorldExt,
    MapInit, RegistryWorldExt, Update,
};
use astrocore_loc::EntityNameWorldExt;
use astrocore_map::{ContainerKind, ContainerWorldExt, EntityCoordinates, TransformWorldExt};
use astrocore_net::AppearanceWorldExt;
use astrocore_physics::StartCollide;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::damage::{DamageSpecifier, DamageableWorldExt};
use crate::emag::{EmagType, Emagged, GotEmagged, check_flag, interaction_applies};
use crate::examine::{Examined, loc};
use crate::fixed_point::FixedPoint2;
use crate::interaction::InteractUsing;
use crate::power::PowerChanged;
use crate::pricing::PhysicalComposition;
use crate::solution::{ReagentId, Solution};
use crate::solution_container as containers;
use crate::whitelist::EntityWhitelist;

/// Контейнер обрабатываемого (`ActiveReclaimerContainerId`).
pub const ACTIVE_CONTAINER: &str = "active-material-reclaimer-container";
/// Вид утилизатора: кровь (`RecyclerVisuals.Bloody`).
pub const VISUALS_BLOODY: &str = "enum.RecyclerVisuals.Bloody";
/// Вид утилизатора: сломан (`RecyclerVisuals.Broken`).
pub const VISUALS_BROKEN: &str = "enum.RecyclerVisuals.Broken";

fn yes() -> bool {
    true
}
fn one() -> f32 {
    1.0
}
fn hundred() -> f32 {
    100.0
}
fn half() -> f64 {
    0.5
}
fn cooldown() -> f64 {
    0.8
}
fn fixture_id() -> String {
    "brrt".into()
}
fn bloody() -> String {
    "bld".into()
}
fn base_key() -> String {
    "recycler-o".into()
}

/// Переработчик (`MaterialReclaimerComponent`). Время — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MaterialReclaimer {
    #[serde(default)]
    pub powered: bool,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub broken: bool,
    #[serde(default = "one")]
    pub efficiency: f32,
    #[serde(default = "yes")]
    pub scale_process_speed: bool,
    #[serde(default = "hundred")]
    pub material_process_rate: f32,
    #[serde(default = "half")]
    pub minimum_process_duration: f64,
    #[serde(default)]
    pub solution_container_id: Option<String>,
    #[serde(default = "yes")]
    pub reclaim_materials: bool,
    #[serde(default = "yes")]
    pub reclaim_solutions: bool,
    #[serde(default = "yes")]
    pub only_reclaim_drainable: bool,
    #[serde(default)]
    pub whitelist: Option<EntityWhitelist>,
    #[serde(default)]
    pub blacklist: Option<EntityWhitelist>,
    #[serde(default)]
    pub sound: Option<SoundSpecifier>,
    #[serde(default = "yes")]
    pub cut_off_sound: bool,
    #[serde(default)]
    pub next_sound: f64,
    #[serde(default = "cooldown")]
    pub sound_cooldown: f64,
    #[serde(skip)]
    pub stream: Option<SoundStream>,
    #[serde(default)]
    pub items_processed: i32,
    #[serde(default)]
    pub reclaim_on_interact: bool,
    /// Урон существу во взломанном переработчике (`DamageOnEmag`).
    #[serde(default = "damage_on_emag")]
    pub damage_on_emag: Option<DamageSpecifier>,
    /// Разрывать существ во взломанном (`GibOnEmag`).
    #[serde(default = "yes")]
    pub gib_on_emag: bool,
}

fn damage_on_emag() -> Option<DamageSpecifier> {
    Some(DamageSpecifier::new([("Slash", FixedPoint2::new(35))]))
}

/// Идёт обработка (`ActiveMaterialReclaimerComponent`). Время — секунды.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct ActiveMaterialReclaimer {
    pub end_time: f64,
    pub duration: f64,
}

/// Перерабатывает упавшее на фикстуру (`CollideMaterialReclaimerComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CollideMaterialReclaimer {
    #[serde(default = "fixture_id")]
    pub fixture_id: String,
}

/// Вид утилизатора на клиенте (`RecyclerVisualsComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecyclerVisuals {
    #[serde(default = "bloody")]
    pub bloody_key: String,
    #[serde(default = "base_key")]
    pub base_key: String,
}

/// Предмет пошёл в переработку (`GotReclaimedEvent`). На предмете.
#[derive(Debug, Clone, Copy)]
pub struct GotReclaimed {
    pub reclaimer_coordinates: EntityCoordinates,
}

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

/// Можно ли разрушить (`CanDestroy`).
fn can_destroy(world: &mut World, entity: Entity) -> bool {
    let mut attempt = crate::destructible::DestructionAttempt::default();
    world.raise(entity, &mut attempt);
    !attempt.cancelled
}

/// Может ли начать (`CanStart`).
pub fn can_start(world: &World, reclaimer: Entity) -> bool {
    if world.get::<ActiveMaterialReclaimer>(reclaimer).is_some() {
        return false;
    }
    world
        .get::<MaterialReclaimer>(reclaimer)
        .is_some_and(|c| c.powered && c.enabled && !c.broken)
}

/// Может ли брать живых (`CanDamageAndGib`): только работающий взломанный электромагнитом.
pub fn can_damage_and_gib(world: &World, reclaimer: Entity, victim: Entity) -> bool {
    world
        .get::<MaterialReclaimer>(reclaimer)
        .is_some_and(|c| c.powered && c.enabled && !c.broken)
        && world.get::<crate::body::Body>(victim).is_some()
        && check_flag(world, reclaimer, EmagType::INTERACTION)
}

/// Включить или выключить (`SetReclaimerEnabled`): сломанный не включается. Без
/// переработчика — всегда можно.
pub fn set_reclaimer_enabled(world: &mut World, reclaimer: Entity, enabled: bool) -> bool {
    let Some(c) = world.get::<MaterialReclaimer>(reclaimer) else {
        return true;
    };
    if c.broken && enabled {
        return false;
    }
    let powered = c.powered;
    if let Some(mut c) = world.get_mut::<MaterialReclaimer>(reclaimer) {
        c.enabled = enabled;
    }
    set_ambience(world, reclaimer, enabled && powered);
    true
}

fn set_ambience(world: &mut World, entity: Entity, enabled: bool) {
    if let Some(mut ambient) = world.get_mut::<AmbientSound>(entity)
        && ambient.enabled != enabled
    {
        ambient.enabled = enabled;
    }
}

/// Длительность обработки (`GetReclaimingDuration`), секунды.
pub fn reclaiming_duration(world: &World, reclaimer: Entity, item: Entity) -> f64 {
    let Some(c) = world.get::<MaterialReclaimer>(reclaimer) else {
        return 0.0;
    };
    let Some(composition) = world
        .get::<PhysicalComposition>(item)
        .filter(|_| c.scale_process_speed)
    else {
        return c.minimum_process_duration;
    };
    let mut sum: i32 = composition.material_composition.values().sum();
    sum *= world
        .get::<crate::stack::Stack>(item)
        .map_or(1, |s| s.count);
    let duration = f64::from(sum as f32 / c.material_process_rate);
    duration.max(c.minimum_process_duration)
}

/// Начать обработку (`TryStartProcessItem`).
pub fn try_start_process_item(
    world: &mut World,
    reclaimer: Entity,
    item: Entity,
    user: Option<Entity>,
) -> bool {
    if crate::destructible::is_destroyed(world, item) {
        return false;
    }
    let Some(c) = world.get::<MaterialReclaimer>(reclaimer).cloned() else {
        return false;
    };
    if !can_start(world, reclaimer) {
        return false;
    }
    if world.get::<crate::mobs::MobStateComponent>(item).is_some()
        && !can_damage_and_gib(world, reclaimer, item)
    {
        return false;
    }
    if c.whitelist
        .as_ref()
        .is_some_and(|w| !w.is_valid(world, item))
        || c.blacklist
            .as_ref()
            .is_some_and(|b| b.is_valid(world, item))
    {
        return false;
    }
    if world.containing_container(item).is_some()
        && world.remove_from_container(item, None).is_err()
    {
        return false;
    }
    if let Some(user) = user {
        let name = |e| astrocore_loc::EntityNameWorldExt::entity_name(world, e);
        let text = format!(
            "{} destroyed {} in the material reclaimer, {}",
            name(user),
            name(item),
            name(reclaimer),
        );
        add_admin_log(world, LogType::Action, LogImpact::High, &text, &[], &[]);
    }
    let current = now(world);
    if current > c.next_sound {
        let stream = c
            .sound
            .as_ref()
            .and_then(|sound| world.play_entity_stream(sound, reclaimer, None));
        if let Some(mut c) = world.get_mut::<MaterialReclaimer>(reclaimer) {
            c.stream = stream;
            c.next_sound = current + c.sound_cooldown;
        }
    }
    if let Some(at) = world.coordinates(reclaimer) {
        world.raise(
            item,
            &mut GotReclaimed {
                reclaimer_coordinates: at,
            },
        );
    }
    let duration = reclaiming_duration(world, reclaimer, item);
    if duration == 0.0 {
        reclaim(world, reclaimer, item, 1.0);
        return true;
    }
    world.entity_mut(reclaimer).insert(ActiveMaterialReclaimer {
        end_time: current + duration,
        duration,
    });
    world.ensure_container(reclaimer, ACTIVE_CONTAINER, ContainerKind::List);
    let _ = world.insert_into_container(item, reclaimer, ACTIVE_CONTAINER);
    true
}

/// Закончить обработку (`TryFinishProcessItem`).
pub fn try_finish_process_item(world: &mut World, reclaimer: Entity) -> bool {
    let Some(active) = world.get::<ActiveMaterialReclaimer>(reclaimer).copied() else {
        return false;
    };
    world.remove_comp::<ActiveMaterialReclaimer>(reclaimer);
    let Some(item) = world
        .container(reclaimer, ACTIVE_CONTAINER)
        .and_then(|c| c.entities().first().copied())
    else {
        return false;
    };
    let _ = world.remove_from_container(item, None);
    // Прерванная обработка даёт меньше (`Math.Round` — 0 или 1).
    let left = if active.duration > 0.0 {
        ((active.end_time - now(world)) / active.duration).round() as f32
    } else {
        0.0
    };
    let completion = 1.0 - left.clamp(0.0, 1.0);
    reclaim(world, reclaimer, item, completion);
    true
}

/// Разобрать предмет (`Reclaim`).
pub fn reclaim(world: &mut World, reclaimer: Entity, item: Entity, completion: f32) {
    if crate::destructible::is_destroyed(world, item) {
        return;
    }
    let Some(c) = world.get::<MaterialReclaimer>(reclaimer).cloned() else {
        return;
    };
    let stream = {
        let mut c = world
            .get_mut::<MaterialReclaimer>(reclaimer)
            .expect("проверено");
        c.items_processed += 1;
        if c.cut_off_sound {
            c.stream.take()
        } else {
            None
        }
    };
    if let Some(stream) = stream {
        world.stop_stream(stream);
    }
    if c.reclaim_materials {
        spawn_materials(world, reclaimer, item, completion * c.efficiency);
    }
    if can_damage_and_gib(world, reclaimer, item) {
        // Урон с учётом брони; разрываемое — в клочья, машина в крови.
        let mut bloody = c.damage_on_emag.as_ref().is_some_and(|damage| {
            world
                .change_damage(item, damage, false, true, None)
                .any_positive()
        });
        if can_destroy(world, item) && c.gib_on_emag {
            let impact = if world.get::<crate::body::HumanoidProfile>(item).is_some() {
                LogImpact::Extreme
            } else {
                LogImpact::Medium
            };
            let text = format!(
                "{} was gibbed by {}",
                world.entity_name(item),
                world.entity_name(reclaimer)
            );
            add_admin_log(world, LogType::Gib, impact, &text, &[], &[]);
            crate::gibbing::gib(world, item, true);
            bloody = true;
        }
        if bloody {
            world.set_appearance(reclaimer, VISUALS_BLOODY, true);
        }
        return;
    }
    if can_destroy(world, item) && c.reclaim_solutions {
        spawn_chemicals(world, reclaimer, item, completion, &c);
    }
    crate::destructible::destroy_entity(world, item);
}

/// Материалы из состава (`SpawnMaterialsFromComposition`).
fn spawn_materials(world: &mut World, reclaimer: Entity, item: Entity, efficiency: f32) {
    if world
        .get::<crate::materials::MaterialStorage>(reclaimer)
        .is_none()
    {
        return;
    }
    let Some(composition) = world.get::<PhysicalComposition>(item).cloned() else {
        return;
    };
    let modifier = world
        .get::<crate::stack::Stack>(item)
        .map_or(1.0, |s| s.count as f32);
    for (material, amount) in &composition.material_composition {
        let output = (*amount as f32 * efficiency * modifier) as i32;
        crate::materials::try_change_material_amount(world, reclaimer, material, output, false);
    }
    crate::materials::eject_all_material(world, reclaimer);
}

/// Химикаты из состава и раствора (`SpawnChemicalsFromComposition`).
fn spawn_chemicals(
    world: &mut World,
    reclaimer: Entity,
    item: Entity,
    efficiency: f32,
    c: &MaterialReclaimer,
) {
    let efficiency = efficiency * c.efficiency;
    if efficiency <= 0.0 {
        return;
    }
    let catalog = crate::solution::reagents(world);
    let mut total = Solution::default();
    if let Some(composition) = world.get::<PhysicalComposition>(item).cloned() {
        for (reagent, value) in &composition.chemical_composition {
            total.add_reagent(
                ReagentId::new(reagent.clone()),
                FixedPoint2::from_f32(value.float() * efficiency),
            );
        }
    }
    let source = if c.only_reclaim_drainable {
        containers::drainable_solution(world, item)
    } else {
        world
            .get::<crate::reagent_grinder::Extractable>(item)
            .and_then(|e| e.grindable_solution_name.clone())
            .and_then(|name| containers::try_get_solution(world, item, &name))
    };
    if let Some(solution) = source.and_then(|s| containers::solution(world, s).cloned()) {
        total.add_solution(&solution, &catalog);
    }
    if total.volume <= FixedPoint2::ZERO {
        return;
    }
    let output = c
        .solution_container_id
        .as_deref()
        .and_then(|id| containers::try_get_solution(world, reclaimer, id));
    let volume = total.volume;
    let moved = output
        .is_some_and(|output| containers::try_transfer_solution(world, output, &mut total, volume));
    if !moved {
        crate::puddle::try_spill_at_entity(world, reclaimer, &total, true);
    }
}

/// Сломать или починить (`SetBroken`).
pub fn set_broken(world: &mut World, reclaimer: Entity, value: bool) {
    if world
        .get::<MaterialReclaimer>(reclaimer)
        .is_none_or(|c| c.broken == value)
    {
        return;
    }
    world.set_appearance(reclaimer, VISUALS_BROKEN, value);
    set_reclaimer_enabled(world, reclaimer, false);
    if let Some(mut c) = world.get_mut::<MaterialReclaimer>(reclaimer) {
        c.broken = value;
    }
}

fn update(world: &mut World) {
    let current = now(world);
    let done: Vec<Entity> = world
        .query::<(Entity, &ActiveMaterialReclaimer)>()
        .iter(world)
        .filter(|(_, a)| current >= a.end_time)
        .map(|(e, _)| e)
        .collect();
    for reclaimer in done {
        try_finish_process_item(world, reclaimer);
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<MaterialReclaimer>();
    world.register_data_component::<CollideMaterialReclaimer>();
    world.register_data_component::<RecyclerVisuals>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<MaterialReclaimer, InteractUsing>(|world, reclaimer, event| {
        if event.handled
            || !world
                .get::<MaterialReclaimer>(reclaimer)
                .is_some_and(|c| c.reclaim_on_interact)
        {
            return;
        }
        // Забирают раствор из машины — не перерабатывать ёмкость.
        let output_id = world
            .get::<MaterialReclaimer>(reclaimer)
            .and_then(|c| c.solution_container_id.clone());
        if let Some(id) = output_id
            && let Some(output) = containers::try_get_solution(world, reclaimer, &id)
            && containers::solution(world, output).is_some_and(|s| !s.contents.is_empty())
        {
            let used = event.used;
            let has_space = containers::enumerate_solutions(world, used)
                .into_iter()
                .any(|(_, s)| {
                    containers::solution(world, s)
                        .is_some_and(|s| s.available_volume() > FixedPoint2::ZERO)
                });
            if has_space {
                if crate::openable::is_closed(world, used, None) {
                    return;
                }
                if world
                    .get::<crate::solution_transfer::SolutionTransfer>(used)
                    .is_some_and(|t| t.can_send)
                {
                    return;
                }
            }
        }
        let (used, user) = (event.used, event.user);
        event.handled = try_start_process_item(world, reclaimer, used, Some(user));
    });
    world.subscribe::<MaterialReclaimer, MapInit>(|world, reclaimer, _| {
        let current = now(world);
        if let Some(mut c) = world.get_mut::<MaterialReclaimer>(reclaimer) {
            c.next_sound = current;
        }
    });
    world.subscribe::<MaterialReclaimer, ComponentRemove>(|world, reclaimer, _| {
        let stream = world
            .get_mut::<MaterialReclaimer>(reclaimer)
            .and_then(|mut c| c.stream.take());
        if let Some(stream) = stream {
            world.stop_stream(stream);
        }
    });
    world.subscribe::<MaterialReclaimer, Examined>(|world, reclaimer, event| {
        let items = world
            .get::<MaterialReclaimer>(reclaimer)
            .map_or(0, |c| c.items_processed);
        event.push_markup(
            loc(
                world,
                "recycler-count-items",
                &[("items", astrocore_loc::LocArg::from(items))],
            ),
            0,
        );
    });
    world.subscribe::<CollideMaterialReclaimer, StartCollide>(|world, reclaimer, event| {
        let matches = world
            .get::<CollideMaterialReclaimer>(reclaimer)
            .is_some_and(|c| c.fixture_id == event.our_fixture);
        if !matches || world.get::<MaterialReclaimer>(reclaimer).is_none() {
            return;
        }
        let item = event.other_entity;
        try_start_process_item(world, reclaimer, item, None);
    });
    world.subscribe::<MaterialReclaimer, ComponentStartup>(|world, reclaimer, _| {
        world.ensure_container(reclaimer, ACTIVE_CONTAINER, ContainerKind::List);
    });
    world.subscribe::<MaterialReclaimer, PowerChanged>(|world, reclaimer, event| {
        let powered = event.powered;
        let enabled = world
            .get::<MaterialReclaimer>(reclaimer)
            .is_some_and(|c| c.enabled);
        set_ambience(world, reclaimer, enabled && powered);
        if let Some(mut c) = world.get_mut::<MaterialReclaimer>(reclaimer) {
            c.powered = powered;
        }
        if !powered && world.get::<ActiveMaterialReclaimer>(reclaimer).is_some() {
            try_finish_process_item(world, reclaimer);
        }
    });
    world.subscribe::<MaterialReclaimer, crate::destructible::Broken>(|world, reclaimer, _| {
        // Поломка снимает взлом (`OnBreakage`).
        world.remove_comp::<Emagged>(reclaimer);
        set_broken(world, reclaimer, true);
    });
    world.subscribe::<MaterialReclaimer, GotEmagged>(|world, reclaimer, event| {
        if interaction_applies(world, reclaimer, event) {
            event.handled = true;
        }
    });
    // Содержимое хранилища высыпается у переработчика (`SharedStorageSystem.OnReclaimed`).
    world.subscribe::<crate::storage::Storage, GotReclaimed>(|world, storage, event| {
        let at = event.reclaimer_coordinates;
        let contents: Vec<Entity> = world
            .container(storage, crate::storage::STORAGE_CONTAINER)
            .map(|c| c.entities().to_vec())
            .unwrap_or_default();
        for item in contents {
            let _ = world.remove_from_container(item, Some(at));
        }
    });
    world.add_game_systems(Update, update);
}

#[cfg(test)]
mod tests;
