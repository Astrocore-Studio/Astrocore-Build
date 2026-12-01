//! Роли разума: сущности ролей из прототипов `MindRole*` в разуме (должность, наблюдатель,
//! антагонисты, роли призраков), поиск и удаление по маркеру или прототипу, тип роли
//! разума по последней роли с типом, сведения о ролях для итогов и админки, брифинг,
//! приветствие должности, роль при появлении (`StartingMindRole`). Образец —
//! `SharedRoleSystem`, `RoleSystem` сервера, `RoleBriefingSystem`, `SharedJobSystem`
//! (`MindTryGetJob`, `MindTryGetJobName`, `MindHasJobWithId`), `JobSystem` сервера,
//! `MindRoleComponent`, компоненты-маркеры `Content.Shared/Roles/Components`,
//! `RoleTypePrototype`, `AntagPrototype`, `RoleAddedEvent`, `RoleRemovedEvent`,
//! `GetBriefingEvent` SS14 @ 2f4a2aad (ADR-0022).
//!
//! Как в SS14: повторное добавление того же прототипа создаёт вторую сущность роли;
//! роль-должность меняет прототип вместо второй роли; поиск по маркеру отдаёт первую
//! подходящую роль; тип роли — последней роли с типом, без ролей — `Neutral`; сообщение
//! «Ваша роль» приходит только при смене типа. Отличие: роли хранятся списком в разуме, а
//! не в контейнере (у разума нет положения). Нет пока: окна персонажа на клиенте
//! (`MindRoleTypeChangedEvent`), учёта наигранного времени по ролям, требований ролей
//! (`JobRequirementOverride`), команд `addrole`, `rmrole`, `mindinfo`.

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_data::DataNode;
use astrocore_ecs::{EventWorldExt, LifecycleWorldExt, MetaData, RegistryWorldExt};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_net::NetTarget;
use astrocore_prototypes::{PrototypeWorldExt, Prototypes};
use bevy_ecs::component::{Component, Mutable};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::examine::loc;
use crate::mind::Mind;
use crate::whitelist::EntityWhitelist;

/// Прототип роли-должности (`MindRoleJob`).
pub const MIND_ROLE_JOB: &str = "MindRoleJob";
/// Прототип роли наблюдателя (`MindRoleObserver`).
pub const MIND_ROLE_OBSERVER: &str = "MindRoleObserver";
/// Тип роли без ролей (`Neutral`).
pub const NEUTRAL: &str = "Neutral";

/// Роль разума (`MindRoleComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MindRole {
    pub antag: bool,
    pub role_type: Option<String>,
    pub subtype: Option<String>,
    pub exclusive_antag: bool,
    pub antag_prototype: Option<String>,
    pub job_prototype: Option<String>,
    pub sort_weight: i32,
}

/// Компоненты-метки без полей и функция их регистрации `register_markers`.
#[macro_export]
macro_rules! marker_components {
    ($($(#[$doc:meta])* $name:ident),* $(,)?) => {
        $(
            $(#[$doc])*
            #[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
            pub struct $name {}
        )*
        fn register_markers(world: &mut World) {
            $(world.register_data_component::<$name>();)*
        }
    };
}

crate::marker_components! {
    /// Должность (`JobRoleComponent`).
    JobRole,
    /// Наблюдатель (`ObserverRoleComponent`).
    ObserverRole,
    /// Роль призрака (`GhostRoleMarkerRoleComponent`).
    GhostRoleMarkerRole,
    /// Предатель (`TraitorRoleComponent`).
    TraitorRole,
    /// Ядерный оперативник (`NukeopsRoleComponent`).
    NukeopsRole,
    /// Зомби (`ZombieRoleComponent`).
    ZombieRole,
    /// Первый заражённый (`InitialInfectedRoleComponent`).
    InitialInfectedRole,
    /// Генокрад (`ChangelingRoleComponent`).
    ChangelingRole,
    /// Ниндзя (`NinjaRoleComponent`).
    NinjaRole,
    /// Дракон (`DragonRoleComponent`).
    DragonRole,
    /// Вор (`ThiefRoleComponent`).
    ThiefRole,
    /// Волшебник (`WizardRoleComponent`).
    WizardRole,
    /// Выживший (`SurvivorRoleComponent`).
    SurvivorRole,
    /// Мозг силикона (`SiliconBrainRoleComponent`).
    SiliconBrainRole,
    /// Взломанный силикон (`SubvertedSiliconRoleComponent`).
    SubvertedSiliconRole,
    /// Ксеноборг (`XenoborgRoleComponent`).
    XenoborgRole,
}

fn paradox_name() -> Option<String> {
    Some("paradox-clone-ghost-name-modifier".into())
}

/// Парадоксальный клон (`ParadoxCloneRoleComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParadoxCloneRole {
    #[serde(default = "paradox_name")]
    pub name_modifier: Option<String>,
}

/// Революционер (`RevolutionaryRoleComponent`): сколько обратил.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RevolutionaryRole {
    pub converted_count: u32,
}

/// Брифинг роли (`RoleBriefingComponent`): ключ локализации.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoleBriefing {
    pub briefing: String,
}

fn yes() -> bool {
    true
}

/// Роль, которую тело даёт разуму при появлении игрока (`StartingMindRoleComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartingMindRole {
    pub mind_role: String,
    #[serde(default = "yes")]
    pub silent: bool,
}

/// Роль добавлена (`RoleAddedEvent`). Широковещательно и на разуме. `role_type_update` —
/// сменился тип роли разума.
#[derive(Debug, Clone, Copy)]
pub struct RoleAdded {
    pub mind: Entity,
    pub role_type_update: bool,
    pub silent: bool,
}

/// Роли удалены (`RoleRemovedEvent`). Широковещательно и на разуме.
#[derive(Debug, Clone, Copy)]
pub struct RoleRemoved {
    pub mind: Entity,
    pub role_type_update: bool,
}

/// Собрать брифинг (`GetBriefingEvent`). Поднимается на каждой сущности роли разума.
#[derive(Debug, Clone)]
pub struct GetBriefing {
    pub mind: Entity,
    pub briefing: Option<String>,
}

impl GetBriefing {
    /// Добавить строку (`Append`).
    pub fn append(&mut self, text: &str) {
        match &mut self.briefing {
            Some(briefing) => {
                briefing.push('\n');
                briefing.push_str(text);
            }
            None => self.briefing = Some(text.to_owned()),
        }
    }
}

/// Сведения о роли (`RoleInfo`).
#[derive(Debug, Clone, PartialEq)]
pub struct RoleInfo {
    pub name: String,
    pub antagonist: bool,
    pub play_time_tracker: Option<String>,
    pub prototype: String,
}

fn roles_of(world: &World, mind: Entity) -> Vec<Entity> {
    world
        .get::<Mind>(mind)
        .map(|m| m.roles.clone())
        .unwrap_or_default()
}

fn node<'a>(world: &'a World, kind: &str, id: &str) -> Option<&'a DataNode> {
    world.get_resource::<Prototypes>()?.resolved_node(kind, id)
}

fn text(node: Option<&DataNode>, field: &str) -> Option<String> {
    node?.get(field)?.as_str().map(str::to_owned)
}

fn owner_name(world: &World, mind: Entity) -> String {
    match world.get::<Mind>(mind).and_then(|m| m.owned_entity) {
        Some(owned) => world.entity_name(owned),
        None => world.entity_name(mind),
    }
}

/// Добавить роли (`MindAddRoles`).
pub fn mind_add_roles(world: &mut World, mind: Entity, roles: &[String], silent: bool) {
    for role in roles {
        mind_add_role(world, mind, role, silent);
    }
}

/// Добавить роль из прототипа (`MindAddRole`). `MindRoleJob` — должность без прототипа.
pub fn mind_add_role(world: &mut World, mind: Entity, prototype: &str, silent: bool) {
    if prototype == MIND_ROLE_JOB {
        mind_add_job_role(world, mind, silent, Some(""));
    } else {
        add_role_do(world, mind, prototype, silent, None);
    }
}

/// Добавить должность (`MindAddJobRole`): уже есть — меняет её прототип.
pub fn mind_add_job_role(world: &mut World, mind: Entity, silent: bool, job: Option<&str>) {
    if world.get::<Mind>(mind).is_none() {
        return;
    }
    if let Some(role) = mind_has_role::<JobRole>(world, mind) {
        let current = world
            .get::<MindRole>(role)
            .and_then(|r| r.job_prototype.clone());
        if current.as_deref() != job {
            let text = format!(
                "Job Role of {} changed from '{}' to '{}'",
                owner_name(world, mind),
                current.unwrap_or_default(),
                job.unwrap_or_default()
            );
            add_admin_log(world, LogType::Mind, LogImpact::Low, &text, &[], &[]);
            if let Some(mut r) = world.get_mut::<MindRole>(role) {
                r.job_prototype = job.map(str::to_owned);
            }
            return;
        }
    }
    add_role_do(world, mind, MIND_ROLE_JOB, silent, job);
}

fn add_role_do(world: &mut World, mind: Entity, prototype: &str, silent: bool, job: Option<&str>) {
    if world.get::<Mind>(mind).is_none() {
        eprintln!("роль {prototype}: нет разума {mind:?}");
        return;
    }
    let role = match world.spawn_prototype(prototype) {
        Ok(role) => role,
        Err(error) => {
            eprintln!("роль {prototype}: {error}");
            return;
        }
    };
    world.initialize_and_start(role, false);
    if let Some(mut state) = world.get_mut::<Mind>(mind) {
        state.roles.push(role);
    }
    if world.get::<MindRole>(role).is_none() {
        world.add_comp(role, MindRole::default());
    }
    if let Some(job) = job {
        if let Some(mut r) = world.get_mut::<MindRole>(role) {
            r.job_prototype = Some(job.to_owned());
        }
        if world.get::<JobRole>(role).is_none() {
            world.add_comp(role, JobRole {});
        }
    }
    let update = mind_roles_update(world, mind);
    world.raise_and_broadcast(
        mind,
        &mut RoleAdded {
            mind,
            role_type_update: update,
            silent,
        },
    );
    let name = world
        .get_resource::<Prototypes>()
        .and_then(|p| p.entity(prototype))
        .and_then(|p| p.name.clone())
        .map(|n| loc(world, &n, &[]))
        .unwrap_or_else(|| prototype.to_owned());
    let has_owner = world
        .get::<Mind>(mind)
        .is_some_and(|m| m.owned_entity.is_some());
    let text = if has_owner {
        format!("{name} added to mind of {}", owner_name(world, mind))
    } else {
        format!("{name} added to {}", world.entity_name(mind))
    };
    add_admin_log(world, LogType::Mind, LogImpact::Low, &text, &[], &[]);
}

/// Последняя роль с типом (`GetRoleCompByTime`).
pub fn role_by_time(world: &World, mind: Entity) -> Option<Entity> {
    roles_of(world, mind).into_iter().rfind(|r| {
        world
            .get::<MindRole>(*r)
            .is_some_and(|m| m.role_type.is_some())
    })
}

/// Пересчитать тип роли (`MindRolesUpdate`); `true` — изменился.
fn mind_roles_update(world: &mut World, mind: Entity) -> bool {
    let (role_type, subtype) =
        match role_by_time(world, mind).and_then(|r| world.get::<MindRole>(r)) {
            Some(r) => (
                r.role_type.clone().unwrap_or_else(|| NEUTRAL.into()),
                r.subtype.clone(),
            ),
            None => (NEUTRAL.into(), None),
        };
    let Some(state) = world.get::<Mind>(mind) else {
        return false;
    };
    if state.role_type == role_type && state.subtype == subtype {
        return false;
    }
    set_role_type(world, mind, &role_type, subtype);
    true
}

fn set_role_type(world: &mut World, mind: Entity, role_type: &str, subtype: Option<String>) {
    let known = world
        .get_resource::<Prototypes>()
        .is_none_or(|p| p.resolved_node("roleType", role_type).is_some());
    if !known {
        eprintln!("неизвестный тип роли {role_type}");
        return;
    }
    let owned = world.get::<Mind>(mind).and_then(|m| m.owned_entity);
    if let Some(mut state) = world.get_mut::<Mind>(mind) {
        state.role_type = role_type.to_owned();
        state.subtype = subtype.clone();
    }
    let what = format!("{role_type}, {}", subtype.unwrap_or_default());
    match owned {
        Some(owned) => {
            let text = format!(
                "Role Type of {} changed to {what}",
                world.entity_name(owned)
            );
            add_admin_log(world, LogType::Mind, LogImpact::High, &text, &[], &[]);
        }
        None => {
            let text = format!("Role Type of {} changed to {what}", world.entity_name(mind));
            add_admin_log(world, LogType::Mind, LogImpact::Medium, &text, &[], &[]);
        }
    }
}

fn remove_roles(world: &mut World, mind: Entity, delete: Vec<Entity>, log_name: &str) -> bool {
    if delete.is_empty() {
        eprintln!("у разума {mind:?} нет роли {log_name}");
        return false;
    }
    if let Some(mut state) = world.get_mut::<Mind>(mind) {
        state.roles.retain(|r| !delete.contains(r));
    }
    for role in delete {
        world.delete_entity(role);
    }
    let update = mind_roles_update(world, mind);
    world.raise_and_broadcast(
        mind,
        &mut RoleRemoved {
            mind,
            role_type_update: update,
        },
    );
    let text = format!(
        "All roles of type {log_name} removed from mind of {}",
        owner_name(world, mind)
    );
    add_admin_log(world, LogType::Mind, LogImpact::Low, &text, &[], &[]);
    true
}

/// Имена удаляемых ролей для журнала (`RemoveRoleLogNameGeneration`).
fn log_names(world: &World, delete: &[Entity], original: String) -> String {
    let mut name = original.clone();
    for role in delete {
        let role_name = world.entity_name(*role);
        if name == original {
            name = format!("'{role_name}'");
        } else if !name.contains(&role_name) {
            name = format!("{name}, '{role_name}'");
        }
    }
    name
}

/// Удалить все роли с маркером `T` (`MindRemoveRole<T>`).
pub fn mind_remove_role<T: Component>(world: &mut World, mind: Entity) -> bool {
    if world.get::<Mind>(mind).is_none() {
        return false;
    }
    let delete: Vec<Entity> = roles_of(world, mind)
        .into_iter()
        .filter(|r| world.get::<MindRole>(*r).is_some() && world.get::<T>(*r).is_some())
        .collect();
    let original = format!("'{}'", short_type_name::<T>());
    let name = log_names(world, &delete, original);
    remove_roles(world, mind, delete, &name)
}

/// Удалить роли прототипа (`MindRemoveRole(EntProtoId)`).
pub fn mind_remove_role_prototype(world: &mut World, mind: Entity, prototype: &str) -> bool {
    if world.get::<Mind>(mind).is_none() {
        return false;
    }
    let delete: Vec<Entity> = roles_of(world, mind)
        .into_iter()
        .filter(|r| {
            world.get::<MindRole>(*r).is_some()
                && world
                    .get::<MetaData>(*r)
                    .and_then(|m| m.prototype.as_deref())
                    == Some(prototype)
        })
        .collect();
    let name = log_names(world, &delete, format!("'{prototype}'"));
    remove_roles(world, mind, delete, &name)
}

fn short_type_name<T>() -> &'static str {
    let full = std::any::type_name::<T>();
    full.rsplit("::").next().unwrap_or(full)
}

/// Первая роль с маркером `T` (`MindHasRole<T>`).
pub fn mind_has_role<T: Component>(world: &World, mind: Entity) -> Option<Entity> {
    roles_of(world, mind)
        .into_iter()
        .find(|r| world.get::<T>(*r).is_some() && world.get::<MindRole>(*r).is_some())
}

/// Есть ли роль, проходящая белый список (`MindHasRole(EntityWhitelist)`).
pub fn mind_has_role_whitelist(world: &World, mind: Entity, whitelist: &EntityWhitelist) -> bool {
    roles_of(world, mind)
        .into_iter()
        .any(|r| whitelist.is_valid(world, r))
}

/// Изменить данные роли `T` (для систем антагонистов).
pub fn with_role<T: Component<Mutability = Mutable>, R>(
    world: &mut World,
    mind: Entity,
    f: impl FnOnce(&mut T) -> R,
) -> Option<R> {
    let role = mind_has_role::<T>(world, mind)?;
    let mut component = world.get_mut::<T>(role)?;
    Some(f(&mut component))
}

/// Сведения обо всех ролях (`MindGetAllRoleInfo`): только с известной должностью или
/// антагонистом.
pub fn mind_get_all_role_info(world: &World, mind: Entity) -> Vec<RoleInfo> {
    let mut result = Vec::new();
    for role in roles_of(world, mind) {
        let Some(comp) = world.get::<MindRole>(role) else {
            eprintln!("роль {role:?} без MindRole");
            continue;
        };
        let mut info = None;
        match (&comp.job_prototype, &comp.antag_prototype) {
            (Some(job), None) => match node(world, "job", job) {
                Some(n) => {
                    info = Some(RoleInfo {
                        name: text(Some(n), "name").unwrap_or_default(),
                        antagonist: comp.antag,
                        play_time_tracker: text(Some(n), "playTimeTracker"),
                        prototype: job.clone(),
                    });
                }
                None => eprintln!("роль {role:?}: неизвестная должность {job}"),
            },
            (None, Some(antag)) => match node(world, "antag", antag) {
                Some(n) => {
                    info = Some(RoleInfo {
                        name: text(Some(n), "name").unwrap_or_default(),
                        antagonist: comp.antag,
                        play_time_tracker: None,
                        prototype: antag.clone(),
                    });
                }
                None => eprintln!("роль {role:?}: неизвестный антагонист {antag}"),
            },
            (Some(_), Some(_)) => eprintln!("роль {role:?}: и должность, и антагонист"),
            (None, None) => {}
        }
        result.extend(info);
    }
    result
}

/// Теги антагонистов разума (`TryGetAllAntagTags`); `None` — не антагонист.
pub fn try_get_all_antag_tags(world: &World, mind: Entity) -> Option<Vec<String>> {
    let mut found = false;
    let mut tags = Vec::new();
    for role in mind_get_all_role_info(world, mind) {
        if !role.antagonist {
            continue;
        }
        let Some(n) = node(world, "antag", &role.prototype) else {
            continue;
        };
        found = true;
        for tag in n.get("tags").and_then(DataNode::as_seq).unwrap_or(&[]) {
            if let Some(tag) = tag.as_str()
                && !tags.iter().any(|t| t == tag)
            {
                tags.push(tag.to_owned());
            }
        }
    }
    found.then_some(tags)
}

fn antagonist_status(world: &World, mind: Entity) -> (bool, bool) {
    let mut antag = false;
    let mut exclusive = false;
    for role in roles_of(world, mind) {
        let Some(comp) = world.get::<MindRole>(role) else {
            continue;
        };
        antag |= comp.antag;
        exclusive |= comp.exclusive_antag;
    }
    (antag, exclusive)
}

/// Антагонист ли (`MindIsAntagonist`).
pub fn mind_is_antagonist(world: &World, mind: Option<Entity>) -> bool {
    mind.is_some_and(|m| antagonist_status(world, m).0)
}

/// Исключительный антагонист (`MindIsExclusiveAntagonist`).
pub fn mind_is_exclusive_antagonist(world: &World, mind: Option<Entity>) -> bool {
    mind.is_some_and(|m| antagonist_status(world, m).1)
}

/// Звук игроку разума (`MindPlaySound`).
pub fn mind_play_sound(world: &mut World, mind: Entity, sound: &SoundSpecifier) {
    let Some(user) = world.get::<Mind>(mind).and_then(|m| m.user_id) else {
        return;
    };
    if let Some(session) = crate::mind::session_of_user(world, user) {
        world.play_global(sound, NetTarget::Session(session));
    }
}

/// Брифинг разума (`MindGetBriefing`): от каждой роли.
pub fn mind_get_briefing(world: &mut World, mind: Option<Entity>) -> Option<String> {
    let mind = mind?;
    if world.get::<Mind>(mind).is_none() {
        eprintln!("брифинг: нет разума {mind:?}");
        return None;
    }
    let mut event = GetBriefing {
        mind,
        briefing: None,
    };
    for role in roles_of(world, mind) {
        world.raise(role, &mut event);
    }
    event.briefing
}

/// Сообщение «Ваша роль» (`RoleUpdateMessage`).
pub fn role_update_message(world: &mut World, mind: Entity) {
    let Some(state) = world.get::<Mind>(mind).cloned() else {
        return;
    };
    let Some(session) = state
        .user_id
        .and_then(|u| crate::mind::session_of_user(world, u))
    else {
        return;
    };
    let Some(proto) = node(world, "roleType", &state.role_type) else {
        return;
    };
    let name = text(Some(proto), "name").unwrap_or_else(|| "role-type-crew-aligned-name".into());
    let color = text(Some(proto), "color").unwrap_or_else(|| "#eeeeee".into());
    let role = loc(world, &name, &[]);
    let message = loc(
        world,
        "role-type-update-message",
        &[("color", LocArg::from(color)), ("role", LocArg::from(role))],
    );
    crate::chat::dispatch_server_message(world, session, &message);
}

// Должность (`SharedJobSystem`).

/// Прототип должности разума (`MindTryGetJobId`).
pub fn mind_try_get_job_id(world: &World, mind: Option<Entity>) -> Option<String> {
    let role = mind_has_role::<JobRole>(world, mind?)?;
    world.get::<MindRole>(role)?.job_prototype.clone()
}

/// Есть ли должность из списка (`MindHasJobWithId`).
pub fn mind_has_job_with_id(world: &World, mind: Option<Entity>, jobs: &[&str]) -> bool {
    mind_try_get_job_id(world, mind).is_some_and(|j| jobs.contains(&j.as_str()))
}

/// Отделы с должностью по порядку прототипов (`TryGetAllDepartments`); `primary` —
/// только основные или только неосновные.
fn departments_where(world: &World, job: &str, primary: Option<bool>) -> Vec<String> {
    let Some(prototypes) = world.get_resource::<Prototypes>() else {
        return Vec::new();
    };
    let mut ids: Vec<&str> = prototypes.ids("department").collect();
    ids.sort_unstable();
    ids.into_iter()
        .filter(|id| {
            let Some(node) = prototypes.resolved_node("department", id) else {
                return false;
            };
            let is_primary = node.get("primary").and_then(DataNode::as_str) != Some("false");
            primary.is_none_or(|p| p == is_primary)
                && node
                    .get("roles")
                    .and_then(DataNode::as_seq)
                    .is_some_and(|roles| roles.iter().any(|r| r.as_str() == Some(job)))
        })
        .map(str::to_owned)
        .collect()
}

/// Все отделы должности (`TryGetAllDepartments`).
pub fn job_departments(world: &World, job: &str) -> Vec<String> {
    departments_where(world, job, None)
}

/// Неосновные отделы должности, иначе основной (`TryGetSecondaryDepartmentsOrFallback`):
/// у глав — командование, у учёного — наука.
pub fn secondary_departments_or_fallback(world: &World, job: &str) -> Vec<String> {
    let secondary = departments_where(world, job, Some(false));
    if !secondary.is_empty() {
        return secondary;
    }
    departments_where(world, job, Some(true))
        .into_iter()
        .take(1)
        .collect()
}

/// Входит ли должность в отдел (`JobIsInDepartment`).
pub fn job_is_in_department(world: &World, job: &str, department: &str) -> bool {
    job_departments(world, job).iter().any(|d| d == department)
}

/// Название должности разума (`MindTryGetJobName`): нет — «неизвестно».
pub fn mind_try_get_job_name(world: &World, mind: Option<Entity>) -> Option<String> {
    let job = mind_try_get_job_id(world, mind)?;
    let key = text(node(world, "job", &job), "name")?;
    Some(loc(world, &key, &[]))
}

/// Название должности или «неизвестно» (`MindTryGetJobName(EntityUid?)`).
pub fn job_name_or_unknown(world: &World, mind: Option<Entity>) -> String {
    mind_try_get_job_name(world, mind).unwrap_or_else(|| loc(world, "generic-unknown-title", &[]))
}

/// Добавить должность, если её нет (`MindAddJob`).
pub fn mind_add_job(world: &mut World, mind: Entity, job: &str) {
    if mind_has_job_with_id(world, Some(mind), &[job]) {
        return;
    }
    mind_add_job_role(world, mind, false, Some(job));
}

/// Приветствие должности (`MindOnDoGreeting`).
fn greet(world: &mut World, mind: Entity, silent: bool) {
    if silent {
        return;
    }
    let Some(session) = world
        .get::<Mind>(mind)
        .and_then(|m| m.user_id)
        .and_then(|u| crate::mind::session_of_user(world, u))
    else {
        return;
    };
    let Some(job) = mind_try_get_job_id(world, Some(mind)) else {
        return;
    };
    let Some(n) = node(world, "job", &job) else {
        return;
    };
    let name_key = text(Some(n), "name").unwrap_or_default();
    let supervisors_key = text(Some(n), "supervisors").unwrap_or_default();
    let admin_notify = text(Some(n), "requireAdminNotify").is_some_and(|t| t == "true");
    let job_name = loc(world, &name_key, &[]);
    let message = loc(
        world,
        "job-greet-introduce-job-name",
        &[(
            "jobName",
            LocArg::from(crate::game_ticker::title_case(&job_name)),
        )],
    );
    crate::chat::dispatch_server_message(world, session, &message);
    if admin_notify {
        let message = loc(world, "job-greet-important-disconnect-admin-notify", &[]);
        crate::chat::dispatch_server_message(world, session, &message);
    }
    let supervisors = loc(world, &supervisors_key, &[]);
    let message = loc(
        world,
        "job-greet-supervisors-warning",
        &[
            ("jobName", LocArg::from(job_name)),
            ("supervisors", LocArg::from(supervisors)),
        ],
    );
    crate::chat::dispatch_server_message(world, session, &message);
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<MindRole>();
    world.register_data_component::<ParadoxCloneRole>();
    world.register_data_component::<RevolutionaryRole>();
    world.register_data_component::<RoleBriefing>();
    world.register_data_component::<StartingMindRole>();
    register_markers(world);
    if !side.is_server() {
        return;
    }
    // Брифинг роли (`RoleBriefingSystem`).
    world.subscribe::<RoleBriefing, GetBriefing>(|world, role, event| {
        if let Some(key) = world.get::<RoleBriefing>(role).map(|b| b.briefing.clone()) {
            let text = loc(world, &key, &[]);
            event.append(&text);
        }
    });
    // Приветствие должности и сообщение о смене типа (`JobSystem`).
    world.subscribe_broadcast::<RoleAdded>(|world, event| {
        greet(world, event.mind, event.silent);
        if event.role_type_update {
            role_update_message(world, event.mind);
        }
    });
    world.subscribe_broadcast::<RoleRemoved>(|world, event| {
        if event.role_type_update {
            role_update_message(world, event.mind);
        }
    });
    // Роль при появлении (`StartingMindRoleComponent`, `PlayerSpawnCompleteEvent`).
    world.subscribe_broadcast::<crate::game_ticker::PlayerSpawnComplete>(|world, event| {
        let Some(start) = world.get::<StartingMindRole>(event.mob).cloned() else {
            return;
        };
        let Some(mind) = crate::mind::mind_of(world, event.mob) else {
            return;
        };
        mind_add_role(world, mind, &start.mind_role, start.silent);
    });
}

#[cfg(test)]
mod tests;
