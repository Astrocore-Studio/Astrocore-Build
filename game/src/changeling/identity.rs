//! Хранилище личностей генокрада: при появлении — своя, при поглощении — копия тела жертвы
//! на приостановленной карте-хранилище; не больше `maxStoredDisguises` личностей; лишнюю
//! можно выбросить; ссылки «кем поглощён» поддерживаются в обе стороны. Образец —
//! `SharedChangelingIdentitySystem`, `ChangelingIdentitySystem` сервера SS14 @ 2f4a2aad.
//!
//! Как в SS14: выбросить нельзя, если останется меньше двух безопасных личностей; карта
//! хранилища удаляется, когда в ней не остаётся копий.
//! Отличие: копии на карте-хранилище не передаются клиенту отдельно (`PvsOverride`) —
//! окно превращения получает имена личностей в своём состоянии.

use astrocore_ecs::{ComponentRemove, EventWorldExt, LifecycleWorldExt, MapInit};
use astrocore_map::{MapCoordinates, MapWorldExt};
use astrocore_math::Vec2;
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;

use super::components::{
    ChangelingDevoured, ChangelingDevouredEvent, ChangelingGainedOrUpdatedIdentity,
    ChangelingIdentity, ChangelingIdentityData, ChangelingStoredIdentity,
    ChangelingUncountedIdentity, ChangelingUnremovableIdentity, IsIdentitySafe, RecentlyDevoured,
};
use crate::mobs::{MobState, MobStateChanged};

/// Карта-хранилище копий (`PausedMapId`).
#[derive(Resource, Debug, Clone, Copy, Default)]
pub struct ChangelingPausedMap(pub Option<Entity>);

fn identities(world: &World, ling: Entity) -> Vec<ChangelingIdentityData> {
    world
        .get::<ChangelingIdentity>(ling)
        .map(|c| c.consumed_identities.clone())
        .unwrap_or_default()
}

/// Данные по копии (`TryGetDataFromIdentity`).
pub fn data_from_identity(
    world: &World,
    ling: Entity,
    identity: Entity,
) -> Option<ChangelingIdentityData> {
    identities(world, ling)
        .into_iter()
        .find(|d| d.identity == Some(identity))
}

/// Данные по оригиналу (`TryGetDataFromOriginal`).
pub fn data_from_original(
    world: &World,
    ling: Entity,
    original: Entity,
) -> Option<ChangelingIdentityData> {
    identities(world, ling)
        .into_iter()
        .find(|d| d.original == Some(original))
}

/// Данные текущей личности (`TryGetCurrentIdentityData`).
pub fn current_identity_data(world: &World, ling: Entity) -> Option<ChangelingIdentityData> {
    let current = world.get::<ChangelingIdentity>(ling)?.current_identity?;
    data_from_identity(world, ling, current)
}

/// Изменить данные личности по оригиналу.
fn modify_by_original(
    world: &mut World,
    ling: Entity,
    original: Entity,
    f: impl FnOnce(&mut ChangelingIdentityData),
) {
    if let Some(mut comp) = world.get_mut::<ChangelingIdentity>(ling)
        && let Some(data) = comp
            .consumed_identities
            .iter_mut()
            .find(|d| d.original == Some(original))
    {
        f(data);
    }
}

/// Карта-хранилище, при надобности новая и приостановленная (`EnsurePausedMap`).
fn ensure_paused_map(world: &mut World) -> Option<Entity> {
    if let Some(map) = world
        .get_resource::<ChangelingPausedMap>()
        .and_then(|m| m.0)
        && world.get_entity(map).is_ok()
    {
        return Some(map);
    }
    let (map, _) = world.create_map(true);
    let name = crate::examine::loc(world, "changeling-paused-map-name", &[]);
    crate::stations::set_name(world, map, &name);
    world.set_map_paused(map, true);
    world.insert_resource(ChangelingPausedMap(Some(map)));
    Some(map)
}

/// Копия тела на карте-хранилище (`CloneToPausedMap`).
pub fn clone_to_paused_map(world: &mut World, settings: &str, target: Entity) -> Option<Entity> {
    let map = ensure_paused_map(world)?;
    let map_id = world.map_id_of(map)?;
    let at = MapCoordinates {
        map: map_id,
        position: Vec2::ZERO,
        z: 0,
    };
    let clone = crate::cloning::try_cloning(world, target, Some(at), settings)?;
    let session = world.get::<astrocore_net::Actor>(target).map(|a| a.session);
    world.entity_mut(clone).insert(ChangelingStoredIdentity {
        original_entity: Some(target),
        original_session: session,
    });
    Some(clone)
}

/// Заполнить данные личности (`UpdateIdentityData`).
fn identity_data(world: &World, identity: Entity, original: Entity) -> ChangelingIdentityData {
    let mind = crate::mind::mind_of(world, original);
    ChangelingIdentityData {
        identity: Some(identity),
        original: Some(original),
        original_mind: mind,
        original_job: mind.and_then(|m| crate::roles::mind_try_get_job_id(world, Some(m))),
        original_name: astrocore_loc::EntityNameWorldExt::entity_name(world, original),
        ..ChangelingIdentityData::default()
    }
}

/// Отметить тело поглощённым этим генокрадом (`AddDevouredReference`).
pub fn add_devoured_reference(world: &mut World, ling: Entity, target: Entity) {
    world.ensure_comp::<ChangelingDevoured>(target);
    if let Some(mut devoured) = world.get_mut::<ChangelingDevoured>(target) {
        devoured.devoured_by.insert(ling);
    }
}

/// Получить личность тела (`GrantIdentity`).
pub fn grant_identity(
    world: &mut World,
    ling: Entity,
    target: Entity,
    devoured: bool,
) -> Option<Entity> {
    let settings = world
        .get::<ChangelingIdentity>(ling)?
        .identity_cloning_settings
        .clone();
    let clone = clone_to_paused_map(world, &settings, target)?;
    let mut data = identity_data(world, clone, target);
    let existing = data_from_original(world, ling, target);
    let is_new = existing.is_none();
    if let Some(old) = existing {
        data.starting = old.starting;
    }
    data.granted_dna = devoured;
    if target == ling {
        data.starting = true;
        data.granted_dna = true;
    }
    if let Some(mut comp) = world.get_mut::<ChangelingIdentity>(ling) {
        match comp
            .consumed_identities
            .iter_mut()
            .find(|d| d.original == Some(target))
        {
            Some(slot) => *slot = data.clone(),
            None => comp.consumed_identities.push(data.clone()),
        }
    }
    add_devoured_reference(world, ling, target);
    world.raise_and_broadcast(
        ling,
        &mut ChangelingGainedOrUpdatedIdentity {
            changeling: ling,
            identity: data,
            new_identity: is_new,
        },
    );
    Some(clone)
}

/// Безопасна ли личность (`IsSafe`).
pub fn is_safe(world: &mut World, identity: Entity) -> bool {
    let mut event = IsIdentitySafe { is_safe: true };
    world.raise(identity, &mut event);
    event.is_safe
}

/// Сколько безопасных личностей (`GetSafeIdentityCount`).
pub fn safe_identity_count(world: &mut World, ling: Entity) -> usize {
    identities(world, ling)
        .into_iter()
        .filter_map(|d| d.identity)
        .filter(|i| is_safe(world, *i))
        .count()
}

/// Есть ли место для новой личности (`HasFreeDisguiseSlot`).
pub fn has_free_disguise_slot(world: &World, ling: Entity) -> bool {
    let Some(comp) = world.get::<ChangelingIdentity>(ling) else {
        return false;
    };
    let used = comp
        .consumed_identities
        .iter()
        .filter_map(|d| d.identity)
        .filter(|i| world.get::<ChangelingUncountedIdentity>(*i).is_none())
        .count();
    (used as i32) < comp.max_stored_disguises
}

/// Есть ли личность этого тела (`HasIdentity`).
pub fn has_identity(world: &World, ling: Entity, devoured: Entity) -> bool {
    identities(world, ling)
        .iter()
        .any(|d| d.original == Some(devoured) && d.identity.is_some())
}

/// Выбросить личность (`DropStoredIdentity`).
pub fn drop_stored_identity(world: &mut World, ling: Entity, identity: Entity) {
    if world.get::<ChangelingIdentity>(ling).is_none()
        || world.get::<ChangelingStoredIdentity>(identity).is_none()
    {
        return;
    }
    if safe_identity_count(world, ling) <= 1 {
        return;
    }
    if world
        .get::<ChangelingUnremovableIdentity>(identity)
        .is_some()
    {
        world.queue_delete(identity);
        return;
    }
    let dropped: Vec<Option<Entity>> = identities(world, ling)
        .into_iter()
        .filter(|d| d.identity == Some(identity))
        .map(|d| d.original)
        .collect();
    for original in dropped.iter().flatten() {
        if let Some(mut devoured) = world.get_mut::<ChangelingDevoured>(*original) {
            devoured.devoured_by.remove(&ling);
        }
    }
    if let Some(mut comp) = world.get_mut::<ChangelingIdentity>(ling) {
        for data in comp
            .consumed_identities
            .iter_mut()
            .filter(|d| d.identity == Some(identity))
        {
            data.identity = None;
        }
    }
    world.queue_delete(identity);
}

/// Генокрад пропал: копии и ссылки убираются (`OnShutdown`).
fn on_shutdown(world: &mut World, ling: Entity) {
    for data in identities(world, ling) {
        if let Some(identity) = data.identity {
            world.queue_delete(identity);
        }
        if let Some(original) = data.original
            && let Some(mut devoured) = world.get_mut::<ChangelingDevoured>(original)
        {
            devoured.devoured_by.remove(&ling);
        }
    }
}

pub(super) fn install(world: &mut World) {
    world.init_resource::<ChangelingPausedMap>();
    world.subscribe::<ChangelingIdentity, MapInit>(|world, ling, _| {
        grant_identity(world, ling, ling, false);
        let current = data_from_original(world, ling, ling).and_then(|d| d.identity);
        if let Some(mut comp) = world.get_mut::<ChangelingIdentity>(ling)
            && current.is_some()
        {
            comp.current_identity = current;
        }
    });
    world.subscribe::<ChangelingIdentity, ComponentRemove>(|world, ling, _| {
        on_shutdown(world, ling)
    });
    world.subscribe::<ChangelingIdentity, ChangelingDevouredEvent>(|world, ling, event| {
        if event.obtained_identity {
            grant_identity(world, ling, event.devoured, true);
        }
        if event.granted_dna {
            modify_by_original(world, ling, event.devoured, |d| d.granted_dna = true);
        }
    });
    // Тело пропало — ссылки на него у генокрадов обнуляются (`OnDevouredShutdown`).
    world.subscribe::<ChangelingDevoured, ComponentRemove>(|world, original, _| {
        let by: Vec<Entity> = world
            .get::<ChangelingDevoured>(original)
            .map(|d| d.devoured_by.iter().copied().collect())
            .unwrap_or_default();
        for ling in by {
            if let Some(mut comp) = world.get_mut::<ChangelingIdentity>(ling) {
                for data in comp
                    .consumed_identities
                    .iter_mut()
                    .filter(|d| d.original == Some(original))
                {
                    data.original = None;
                }
            }
        }
    });
    world.subscribe::<RecentlyDevoured, MobStateChanged>(|world, uid, event| {
        if event.new_state == MobState::Alive {
            world.remove_comp::<RecentlyDevoured>(uid);
        }
    });
    // Последняя копия ушла — карта хранилища удаляется (`OnStoredRemove`).
    world.subscribe::<ChangelingStoredIdentity, ComponentRemove>(|world, _, _| {
        let count = world
            .query::<&ChangelingStoredIdentity>()
            .iter(world)
            .count();
        if count <= 1
            && let Some(map) = world
                .get_resource::<ChangelingPausedMap>()
                .and_then(|m| m.0)
        {
            world.queue_delete(map);
            world.insert_resource(ChangelingPausedMap(None));
        }
    });
}
