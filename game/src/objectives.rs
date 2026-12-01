//! Цели антагонистов: цель — сущность из прототипа с `Objective` (сложность, кто выдал,
//! единственность, значок), список целей в разуме; создание с проверкой требований,
//! назначением и настройкой названия; прогресс от систем условий; случайная цель по
//! группам весов с пределом сложности; итоги раунда по правилам режима («под стражей»,
//! успех, частичный успех, провал); требования (не эта должность, есть роль, нет целей из
//! чёрного списка, вид, не командный состав, несколько антагонистов); цели с
//! целью-человеком (случайный живой гуманоид по условиям, заданный цель-человек), убить,
//! сохранить жизнь, сбежать на шаттле, выжить, умереть, бесплатная, число; условия на
//! разум (`AntagonistTagCondition`,
//! `AntagonistCondition`, `RoleCondition`, `JobCondition`, `ObjectiveCondition`,
//! `ObjectiveTargetCondition`, `BodyWhitelistCondition`, `DifferentDepartmentCondition`).
//! Образец — `SharedObjectivesSystem`, `ObjectivesSystem` сервера, `SharedMindSystem`
//! (`TryAddObjective`, `AddObjective`, `TryRemoveObjective`, `TryGetObjectiveComp`,
//! `TryFindObjective`, `PickFromPool`, `IsCharacterUnrevivableIc`), `ObjectiveComponent` и
//! события, `ObjectiveIssuerPrototype`, системы требований и условий
//! `Content.Server/Objectives/Systems`, `AliveHumanoidTargetSystem`,
//! `GenericTargetSystem`, условия `Content.Shared/EntityConditions/Conditions/Mind`,
//! `ObjectiveTargetEntityConditionSystem` SS14 @ 2f4a2aad.
//!
//! Как в SS14: цель без значка не попадает в итоги (`GetInfo` отдаёт ничего);
//! повторяющаяся единственная цель того же прототипа не назначается; цель удаляется, только
//! если её не держит ни один разум; «убить» без шаттла эвакуации требует смерти; отдел
//! должности — первый по алфавиту прототипа отдела, где она есть. Предел целей между
//! предателями (`ObjectiveLimit`) проверяет `traitor/rule.rs`. Нет пока: пулов целей
//! кроме живых гуманоидов (`AliveAiPool` — вместе с ИИ станции); условий кражи и особых
//! условий антагонистов — вместе с ними; команд `addobjective`, `lsobjectives`,
//! `rmobjective`; окна персонажа.

use std::sync::Arc;

use astrocore_console::{CVarDef, CVarFlags, ConfigWorldExt};
use astrocore_data::DataNode;
use astrocore_ecs::{EventWorldExt, LifecycleWorldExt, MetaData, RegistryWorldExt};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_prototypes::{PrototypeWorldExt, Prototypes};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::entity_effects::{ConditionKind, EffectsWorldExt, EntityCondition, field};
use crate::examine::loc;
use crate::game_ticker::{ActiveGameRule, GameRule, RoundEndTextAppend};
use crate::mind::{Mind, is_character_dead_ic};
use crate::mobs::MobStateWorldExt;
use crate::roles;
use crate::whitelist::EntityWhitelist;

pub const GAME_SHOW_GREENTEXT: CVarDef<bool> = CVarDef::new(
    "game.showgreentext",
    true,
    CVarFlags::ARCHIVE.union(CVarFlags::SERVERONLY),
    "Показывать в итогах раунда, выполнены ли цели.",
);

fn yes() -> bool {
    true
}
fn unknown_issuer() -> String {
    "Unknown".into()
}

/// Цель (`ObjectiveComponent`).
#[derive(Component, Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Objective {
    pub difficulty: f32,
    #[serde(default = "unknown_issuer")]
    pub issuer: String,
    /// Не выдавать второй цели того же прототипа.
    #[serde(default = "yes")]
    pub unique: bool,
    #[serde(default)]
    pub icon: Option<DataNode>,
}

// События.

/// Подходит ли цель разуму (`RequirementCheckEvent`). На цели.
#[derive(Debug, Clone, Copy)]
pub struct RequirementCheck {
    pub mind: Entity,
    pub cancelled: bool,
}

/// Цель назначается (`ObjectiveAssignedEvent`): выбор цели-человека и чисел. На цели.
#[derive(Debug, Clone, Copy)]
pub struct ObjectiveAssigned {
    pub mind: Entity,
    pub cancelled: bool,
}

/// Цель назначена: название и описание (`ObjectiveAfterAssignEvent`). На цели.
#[derive(Debug, Clone, Copy)]
pub struct ObjectiveAfterAssign {
    pub mind: Entity,
}

/// Прогресс цели от 0 до 1 (`ObjectiveGetProgressEvent`). На цели.
#[derive(Debug, Clone, Copy)]
pub struct ObjectiveGetProgress {
    pub mind: Entity,
    pub progress: Option<f32>,
}

/// Разумы правила для итогов и имя агента (`ObjectivesTextGetInfoEvent`). На правиле.
#[derive(Debug, Clone, Default)]
pub struct ObjectivesTextGetInfo {
    pub minds: Vec<(Entity, String)>,
    pub agent_name: String,
}

/// Текст перед списком агентов правила (`ObjectivesTextPrependEvent`). На правиле.
#[derive(Debug, Clone, Default)]
pub struct ObjectivesTextPrepend {
    pub text: String,
}

/// Тело не оживить по смыслу игры (`GetCharacterUnrevivableIcEvent`). На теле.
#[derive(Debug, Clone, Copy, Default)]
pub struct GetCharacterUnrevivableIc {
    pub unrevivable: Option<bool>,
}

/// Сведения о цели (`ObjectiveInfo`).
#[derive(Debug, Clone)]
pub struct ObjectiveInfo {
    pub title: String,
    pub description: Option<String>,
    pub icon: DataNode,
    pub progress: f32,
}

// Требования.

/// Не для этих должностей (`NotJobRequirementComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotJobRequirement {
    pub jobs: Vec<String>,
}

/// Нужна одна из ролей по имени компонента (`RoleRequirementComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RoleRequirement {
    pub roles: Vec<String>,
}

/// Не больше стольких предателей с этой целью (`ObjectiveLimitComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ObjectiveLimit {
    pub limit: u32,
}

/// Нет целей из чёрного списка (`ObjectiveBlacklistRequirementComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ObjectiveBlacklistRequirement {
    pub blacklist: EntityWhitelist,
}

/// Только для видов (`SpeciesRequirementComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SpeciesRequirement {
    pub allowed_species: Vec<String>,
}

/// Не командный состав (`NotCommandRequirementComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct NotCommandRequirement {}

fn two() -> i32 {
    2
}

/// Нужно несколько антагонистов (`MultipleAntagsRequirementComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MultipleAntagsRequirement {
    #[serde(default = "two")]
    pub count: i32,
    #[serde(default)]
    pub antags: Vec<String>,
}

// Цель-человек.

/// Цель с человеком (`TargetObjectiveComponent`): название с `targetName`, `job`,
/// `department`; цель — разум.
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TargetObjective {
    pub title: String,
    #[serde(skip)]
    pub target: Option<Entity>,
}

/// Случайный человек из пула по условиям (`PickRandomPersonComponent`).
#[derive(Component, Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PickRandomPerson {
    pub pool: Option<DataNode>,
    pub conditions: Vec<DataNode>,
}

/// Человек, заданный телу владельца (`PickSpecificPersonComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct PickSpecificPerson {}

/// Заданная цель-человек на теле (`TargetOverrideComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct TargetOverride {
    #[serde(skip)]
    pub target: Option<Entity>,
}

// Условия.

/// Убить цель или оставить на станции (`KillPersonConditionComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct KillPersonCondition {
    pub require_dead: bool,
    pub require_maroon: bool,
}

crate::marker_components! {
    /// Цель должна быть жива (`KeepAliveConditionComponent`).
    KeepAliveCondition,
    /// Сбежать на шаттле эвакуации (`EscapeShuttleConditionComponent`).
    EscapeShuttleCondition,
    /// Выжить (`SurviveConditionComponent`).
    SurviveCondition,
    /// Умереть (`DieConditionComponent`).
    DieCondition,
    /// Выполнена всегда (`FreeObjectiveComponent`).
    FreeObjective,
    /// Метка «общаться с людьми» для чёрных списков (`SocialObjectiveComponent`).
    SocialObjective,
}

/// Цель с числом из отрезка (`NumberObjectiveComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NumberObjective {
    pub target: i32,
    pub min: i32,
    pub max: i32,
    pub title: Option<String>,
    pub description: Option<String>,
}

// Разум и цели (`SharedMindSystem`).

fn objectives_of(world: &World, mind: Entity) -> Vec<Entity> {
    world
        .get::<Mind>(mind)
        .map(|m| m.objectives.clone())
        .unwrap_or_default()
}

fn prototype_of(world: &World, entity: Entity) -> Option<String> {
    world
        .get::<MetaData>(entity)?
        .prototype
        .as_deref()
        .map(str::to_owned)
}

fn owner_string(world: &World, mind: Entity) -> String {
    match world.get::<Mind>(mind).and_then(|m| m.owned_entity) {
        Some(owned) => world.entity_name(owned),
        None => world.entity_name(mind),
    }
}

/// Создать и добавить цель (`TryAddObjective`).
pub fn try_add_objective(world: &mut World, mind: Entity, prototype: &str) -> bool {
    let Some(objective) = try_create_objective(world, mind, prototype) else {
        return false;
    };
    add_objective(world, mind, objective);
    true
}

/// Добавить готовую цель (`AddObjective`).
pub fn add_objective(world: &mut World, mind: Entity, objective: Entity) {
    let text = format!(
        "Objective {objective:?} ({}) added to mind of {}",
        world.entity_name(objective),
        owner_string(world, mind)
    );
    add_admin_log(world, LogType::Mind, LogImpact::Low, &text, &[], &[]);
    if let Some(mut state) = world.get_mut::<Mind>(mind) {
        state.objectives.push(objective);
    }
}

/// Убрать цель по номеру (`TryRemoveObjective`): сущность удаляется, если её не держит
/// ни один разум.
pub fn try_remove_objective(world: &mut World, mind: Entity, index: usize) -> bool {
    let Some(objective) = objectives_of(world, mind).get(index).copied() else {
        return false;
    };
    let text = format!(
        "Objective {objective:?} ({}) removed from the mind of {}",
        world.entity_name(objective),
        owner_string(world, mind)
    );
    add_admin_log(world, LogType::Mind, LogImpact::Low, &text, &[], &[]);
    if let Some(mut state) = world.get_mut::<Mind>(mind) {
        state.objectives.remove(index);
    }
    let shared = world
        .query::<&Mind>()
        .iter(world)
        .any(|m| m.objectives.contains(&objective));
    if !shared {
        world.delete_entity(objective);
    }
    true
}

/// Первая цель разума с компонентом `T` (`TryGetObjectiveComp`).
pub fn objective_with<T: Component>(world: &World, mind: Entity) -> Option<Entity> {
    objectives_of(world, mind)
        .into_iter()
        .find(|o| world.get::<T>(*o).is_some())
}

/// Цель разума из прототипа (`TryFindObjective`).
pub fn find_objective(world: &World, mind: Entity, prototype: &str) -> Option<Entity> {
    objectives_of(world, mind)
        .into_iter()
        .find(|o| prototype_of(world, *o).as_deref() == Some(prototype))
}

/// Перенести цели другому разуму (`CopyObjectives`).
pub fn copy_objectives(
    world: &mut World,
    source: Entity,
    target: Entity,
    whitelist: Option<&EntityWhitelist>,
    blacklist: Option<&EntityWhitelist>,
) {
    if world.get::<Mind>(target).is_none() {
        return;
    }
    for objective in objectives_of(world, source) {
        if objectives_of(world, target).contains(&objective) {
            continue;
        }
        let pass = whitelist.is_none_or(|w| w.is_valid(world, objective))
            && blacklist.is_none_or(|b| !b.is_valid(world, objective));
        if pass {
            add_objective(world, target, objective);
        }
    }
}

/// Тело не оживить физически (`IsCharacterUnrevivablePhysically`).
pub fn is_character_unrevivable_physically(world: &World, mind: Entity) -> bool {
    let Some(owned) = world.get::<Mind>(mind).and_then(|m| m.owned_entity) else {
        return true;
    };
    world.mob_state(owned).is_none()
}

/// Тело не оживить по смыслу игры (`IsCharacterUnrevivableIc`).
pub fn is_character_unrevivable_ic(world: &mut World, mind: Entity) -> bool {
    if let Some(owned) = world.get::<Mind>(mind).and_then(|m| m.owned_entity) {
        let mut event = GetCharacterUnrevivableIc::default();
        world.raise(owned, &mut event);
        if let Some(value) = event.unrevivable {
            return value;
        }
    }
    is_character_unrevivable_physically(world, mind)
}

// Цели (`SharedObjectivesSystem`).

/// Подходит ли цель разуму (`CanBeAssigned`): требования и единственность.
pub fn can_be_assigned(world: &mut World, objective: Entity, mind: Entity) -> bool {
    let Some(unique) = world.get::<Objective>(objective).map(|o| o.unique) else {
        return false;
    };
    let mut check = RequirementCheck {
        mind,
        cancelled: false,
    };
    world.raise(objective, &mut check);
    if check.cancelled {
        return false;
    }
    if unique {
        let proto = prototype_of(world, objective);
        if objectives_of(world, mind)
            .into_iter()
            .any(|o| prototype_of(world, o) == proto)
        {
            return false;
        }
    }
    true
}

/// Создать цель для разума (`TryCreateObjective`); не подошла — удаляется.
pub fn try_create_objective(world: &mut World, mind: Entity, prototype: &str) -> Option<Entity> {
    let objective = world.spawn_prototype(prototype).ok()?;
    world.initialize_and_start(objective, false);
    if world.get::<Objective>(objective).is_none() {
        world.delete_entity(objective);
        eprintln!("цель {prototype} без Objective");
        return None;
    }
    if !can_be_assigned(world, objective, mind) {
        // Как в SS14: неподходящая цель не удаляется.
        return None;
    }
    let mut assigned = ObjectiveAssigned {
        mind,
        cancelled: false,
    };
    world.raise(objective, &mut assigned);
    if assigned.cancelled {
        world.delete_entity(objective);
        return None;
    }
    world.raise(objective, &mut ObjectiveAfterAssign { mind });
    Some(objective)
}

/// Прогресс цели (`GetProgress`); не задан — `None`.
pub fn get_progress(world: &mut World, objective: Entity, mind: Entity) -> Option<f32> {
    let mut event = ObjectiveGetProgress {
        mind,
        progress: None,
    };
    world.raise(objective, &mut event);
    if event.progress.is_none() {
        eprintln!("цель {objective:?} не дала прогресса");
    }
    event.progress
}

/// Выполнена ли цель (`IsCompleted`).
pub fn is_completed(world: &mut World, objective: Entity, mind: Entity) -> bool {
    get_progress(world, objective, mind).unwrap_or(0.0) >= 0.999
}

/// Сведения о цели (`GetInfo`): без значка или прогресса — `None`.
pub fn get_info(world: &mut World, objective: Entity, mind: Entity) -> Option<ObjectiveInfo> {
    world.get::<Mind>(mind)?;
    let progress = get_progress(world, objective, mind)?;
    let icon = world.get::<Objective>(objective)?.icon.clone();
    let Some(icon) = icon else {
        eprintln!("у цели {objective:?} нет значка");
        return None;
    };
    Some(ObjectiveInfo {
        title: world.entity_name(objective),
        description: world.entity_description(objective),
        icon,
        progress,
    })
}

/// Задать значок (`SetIcon`).
pub fn set_icon(world: &mut World, objective: Entity, icon: DataNode) {
    if let Some(mut o) = world.get_mut::<Objective>(objective) {
        o.icon = Some(icon);
    }
}

fn set_name(world: &mut World, entity: Entity, name: String) {
    if let Some(mut meta) = world.get_mut::<MetaData>(entity) {
        meta.name = Some(name);
    }
}

fn set_description(world: &mut World, entity: Entity, description: String) {
    if let Some(mut meta) = world.get_mut::<MetaData>(entity) {
        meta.description = Some(description);
    }
}

/// Веса группы (`WeightedRandomPrototype.Weights`) по порядку.
fn weights(world: &World, id: &str) -> Option<Vec<(String, f32)>> {
    let node = world
        .get_resource::<Prototypes>()?
        .resolved_node("weightedRandom", id)?;
    let map = node.get("weights")?.as_map()?;
    Some(
        map.iter()
            .filter_map(|(k, v)| {
                let weight = v.as_str()?.parse::<f32>().ok()?;
                Some((k.to_owned(), weight))
            })
            .collect(),
    )
}

/// Взять и убрать вариант по весам (`TryPickAndTake`).
fn pick_and_take(world: &mut World, list: &mut Vec<(String, f32)>) -> Option<String> {
    let values: Vec<f32> = list.iter().map(|(_, w)| *w).collect();
    let index = crate::random::random(world).pick_weighted(&values)?;
    Some(list.remove(index).0)
}

/// Случайная цель из групп с пределом сложности (`GetRandomObjective`).
pub fn get_random_objective(
    world: &mut World,
    mind: Entity,
    group_prototype: &str,
    max_difficulty: f32,
) -> Option<Entity> {
    let Some(mut groups) = weights(world, group_prototype) else {
        eprintln!("нет группы целей {group_prototype}");
        return None;
    };
    while let Some(group) = pick_and_take(world, &mut groups) {
        let Some(mut objectives) = weights(world, &group) else {
            eprintln!("нет группы целей {group}");
            return None;
        };
        while let Some(prototype) = pick_and_take(world, &mut objectives) {
            let Some(difficulty) = prototype_difficulty(world, &prototype) else {
                continue;
            };
            if difficulty <= max_difficulty
                && let Some(objective) = try_create_objective(world, mind, &prototype)
            {
                return Some(objective);
            }
        }
    }
    None
}

fn prototype_difficulty(world: &World, prototype: &str) -> Option<f32> {
    let proto = world.get_resource::<Prototypes>()?.entity(prototype)?;
    let component = proto.component("Objective")?;
    component
        .node
        .get("difficulty")?
        .as_str()?
        .parse::<f32>()
        .ok()
}

/// Все прототипы целей (`Objectives`): для команд.
pub fn objective_prototypes(world: &World) -> Vec<String> {
    let Some(prototypes) = world.get_resource::<Prototypes>() else {
        return Vec::new();
    };
    let mut ids: Vec<String> = prototypes
        .ids("entity")
        .filter(|id| {
            prototypes
                .entity(id)
                .is_some_and(|p| !p.is_abstract && p.component("Objective").is_some())
        })
        .map(str::to_owned)
        .collect();
    ids.sort();
    ids
}

// Итоги раунда (`ObjectivesSystem`).

/// Под стражей (`IsInCustody`): в наручниках на шаттле эвакуации; призрак не спасает.
pub fn is_in_custody(world: &World, mind: Entity) -> bool {
    let Some(state) = world.get::<Mind>(mind) else {
        return false;
    };
    let custody = |e: Entity| {
        crate::cuffs::is_cuffed(world, e, false)
            && crate::emergency_shuttle::is_target_escaping(world, e)
    };
    let original = state
        .original_owned_entity
        .filter(|o| Some(*o) != state.owned_entity && world.get_entity(*o).is_ok())
        .is_some_and(custody);
    original || state.owned_entity.is_some_and(custody)
}

/// Подпись агента в итогах (`GetTitle`): имя, должность и логин.
pub fn get_title(world: &mut World, mind: Entity, name: &str) -> String {
    let user = world
        .get::<Mind>(mind)
        .and_then(|m| m.original_owner_user_id);
    let username = user.and_then(|u| {
        world
            .get_resource::<crate::game_ticker::GameTicker>()?
            .player_names
            .get(&u)
            .cloned()
    });
    if let Some(username) = username {
        let mut with_job = name.to_owned();
        if let Some(job) = roles::mind_try_get_job_name(world, Some(mind)) {
            with_job = format!("{with_job}, {job}");
        }
        return loc(
            world,
            "objectives-player-user-named",
            &[
                ("user", LocArg::from(username)),
                ("name", LocArg::from(with_job)),
            ],
        );
    }
    loc(
        world,
        "objectives-player-named",
        &[("name", LocArg::from(name.to_owned()))],
    )
}

fn issuer_name(world: &World, issuer: &str) -> Option<String> {
    let node = world
        .get_resource::<Prototypes>()?
        .resolved_node("objectiveIssuer", issuer)?;
    let key = node.get("name")?.as_str()?;
    Some(loc(world, key, &[]))
}

/// Строки агентов правила (`AddSummary`): по успешности.
fn add_summary(world: &mut World, result: &mut String, agent: &str, minds: &[(Entity, String)]) {
    let show_greentext = world.cvar(&GAME_SHOW_GREENTEXT);
    let mut summaries: Vec<(String, f32, i32)> = Vec::new();
    for (mind, name) in minds {
        if world.get::<Mind>(*mind).is_none() {
            continue;
        }
        let title = get_title(world, *mind, name);
        let custody = if is_in_custody(world, *mind) {
            loc(world, "objectives-in-custody", &[])
        } else {
            String::new()
        };
        let objectives = objectives_of(world, *mind);
        if objectives.is_empty() {
            let text = loc(
                world,
                "objectives-no-objectives",
                &[
                    ("custody", LocArg::from(custody)),
                    ("title", LocArg::from(title)),
                    ("agent", LocArg::from(agent.to_owned())),
                ],
            );
            summaries.push((text, 0.0, 0));
            continue;
        }
        let mut completed = 0;
        let mut total = 0;
        let mut summary = loc(
            world,
            "objectives-with-objectives",
            &[
                ("custody", LocArg::from(custody)),
                ("title", LocArg::from(title)),
                ("agent", LocArg::from(agent.to_owned())),
            ],
        );
        summary.push('\n');
        // Группы по выдавшему в порядке первого появления (`GroupBy`).
        let mut groups: Vec<(String, Vec<Entity>)> = Vec::new();
        for objective in objectives {
            let issuer = world
                .get::<Objective>(objective)
                .map(|o| o.issuer.clone())
                .unwrap_or_else(unknown_issuer);
            match groups.iter_mut().find(|(i, _)| *i == issuer) {
                Some((_, list)) => list.push(objective),
                None => groups.push((issuer, vec![objective])),
            }
        }
        for (issuer, list) in groups {
            let Some(issuer_name) = issuer_name(world, &issuer) else {
                eprintln!("неизвестный выдавший цели {issuer}");
                continue;
            };
            summary.push_str(&issuer_name);
            summary.push('\n');
            for objective in list {
                let Some(info) = get_info(world, objective, *mind) else {
                    continue;
                };
                total += 1;
                summary.push_str("- ");
                let progress = info.progress;
                let key = if !show_greentext {
                    None
                } else if progress > 0.99 {
                    completed += 1;
                    Some("objectives-objective-success")
                } else if progress >= 0.5 {
                    Some("objectives-objective-partial-success")
                } else if progress > 0.0 {
                    Some("objectives-objective-partial-failure")
                } else {
                    Some("objectives-objective-fail")
                };
                let line = match key {
                    None => info.title,
                    Some(key) => loc(
                        world,
                        key,
                        &[
                            ("objective", LocArg::from(info.title)),
                            ("progress", LocArg::from(f64::from(progress))),
                        ],
                    ),
                };
                summary.push_str(&line);
                summary.push('\n');
            }
        }
        let rate = if total > 0 {
            completed as f32 / total as f32
        } else {
            0.0
        };
        summaries.push((summary, rate, completed));
    }
    summaries.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(b.2.cmp(&a.2))
    });
    for (summary, _, _) in summaries {
        result.push_str(&summary);
        result.push('\n');
    }
}

/// Итоги целей по правилам режима (`OnRoundEndText`).
fn on_round_end_text(world: &mut World, event: &mut RoundEndTextAppend) {
    let rules: Vec<Entity> = world
        .query_filtered::<Entity, (
            bevy_ecs::query::With<ActiveGameRule>,
            bevy_ecs::query::With<GameRule>,
        )>()
        .iter(world)
        .collect();
    // Агент → (вступление → разумы), в порядке появления.
    type Summary = Vec<(String, Vec<(Entity, String)>)>;
    let mut summaries: Vec<(String, Summary)> = Vec::new();
    for rule in rules {
        let mut info = ObjectivesTextGetInfo::default();
        world.raise(rule, &mut info);
        if info.minds.is_empty() {
            continue;
        }
        let mut prepend = ObjectivesTextPrepend::default();
        world.raise(rule, &mut prepend);
        let index = match summaries.iter().position(|(a, _)| *a == info.agent_name) {
            Some(index) => index,
            None => {
                summaries.push((info.agent_name.clone(), Vec::new()));
                summaries.len() - 1
            }
        };
        let summary = &mut summaries[index].1;
        match summary.iter_mut().find(|(p, _)| *p == prepend.text) {
            Some((_, minds)) => minds.extend(info.minds),
            None => summary.push((prepend.text, info.minds)),
        }
    }
    let traitor_agent = loc(world, "traitor-round-end-agent-name", &[]);
    for (agent, summary) in summaries {
        let total: usize = summary.iter().map(|(_, m)| m.len()).sum();
        let in_custody = summary
            .iter()
            .flat_map(|(_, m)| m.iter())
            .filter(|(mind, _)| is_in_custody(world, *mind))
            .count();
        let mut result = loc(
            world,
            "objectives-round-end-result",
            &[
                ("count", LocArg::from(total as i64)),
                ("agent", LocArg::from(agent.clone())),
            ],
        );
        result.push('\n');
        if agent == traitor_agent {
            result.push_str(&loc(
                world,
                "objectives-round-end-result-in-custody",
                &[
                    ("count", LocArg::from(total as i64)),
                    ("custody", LocArg::from(in_custody as i64)),
                    ("agent", LocArg::from(agent.clone())),
                ],
            ));
            result.push('\n');
        }
        for (prepend, minds) in summary {
            if !prepend.is_empty() {
                result.push_str(&prepend);
            }
            result.push('\n');
            add_summary(world, &mut result, &agent, &minds);
        }
        result.push('\n');
        event.add_line(&result);
    }
}

// Цель-человек (`TargetObjectiveSystem`, `PickObjectiveTargetSystem`).

/// Цель-человек цели (`GetTarget`).
pub fn target_of(world: &World, objective: Entity) -> Option<Entity> {
    world.get::<TargetObjective>(objective)?.target
}

/// Задать цель-человека (`SetTarget`).
pub fn set_target(world: &mut World, objective: Entity, target: Entity) {
    if let Some(mut t) = world.get_mut::<TargetObjective>(objective) {
        t.target = Some(target);
    }
}

/// Отдел должности (`TryGetDepartment`): первый по прототипу отдел, где она есть.
pub fn job_department(world: &World, job: &str) -> Option<String> {
    let prototypes = world.get_resource::<Prototypes>()?;
    let mut ids: Vec<&str> = prototypes.ids("department").collect();
    ids.sort_unstable();
    ids.into_iter().find_map(|id| {
        let node = prototypes.resolved_node("department", id)?;
        let roles = node.get("roles")?.as_seq()?;
        roles.iter().any(|r| r.as_str() == Some(job)).then(|| {
            node.get("name")
                .and_then(DataNode::as_str)
                .map(str::to_owned)
        })?
    })
}

fn target_title(world: &World, target: Entity, title: &str) -> String {
    let target_name = world
        .get::<Mind>(target)
        .and_then(|m| m.character_name.clone())
        .unwrap_or_else(|| "Unknown".into());
    let job = roles::job_name_or_unknown(world, Some(target));
    let department = roles::mind_try_get_job_id(world, Some(target))
        .and_then(|j| job_department(world, &j))
        .unwrap_or_else(|| "department-Unknown".into());
    let department = loc(world, &department, &[]);
    loc(
        world,
        title,
        &[
            ("targetName", LocArg::from(target_name)),
            ("job", LocArg::from(job)),
            ("department", LocArg::from(department)),
        ],
    )
}

/// Живые гуманоиды с разумом (`AliveHumanoidTargetSystem`) по условиям, кроме `exclude`.
pub fn alive_humanoid_minds(
    world: &mut World,
    exclude: Option<Entity>,
    conditions: &[EntityCondition],
) -> Vec<Entity> {
    let minds: Vec<(Entity, Option<Entity>)> = world
        .query::<(Entity, &Mind)>()
        .iter(world)
        .map(|(e, m)| (e, m.current_entity()))
        .collect();
    let mut result = Vec::new();
    for (mind, current) in minds {
        if Some(mind) == exclude
            || !crate::entity_effects::try_conditions(world, mind, conditions, exclude)
        {
            continue;
        }
        let Some(body) = current else {
            continue;
        };
        if world.is_mob_alive(body) && world.get::<crate::body::HumanoidProfile>(body).is_some() {
            result.push(mind);
        }
    }
    result.sort();
    result
}

/// Случайный разум из пула (`PickFromPool`).
fn pick_from_pool(
    world: &mut World,
    exclude: Entity,
    conditions: &[EntityCondition],
) -> Option<Entity> {
    let minds = alive_humanoid_minds(world, Some(exclude), conditions);
    if minds.is_empty() {
        return None;
    }
    let index = crate::random::random(world).range(0, minds.len() as i32) as usize;
    minds.get(index).copied()
}

fn on_random_person_assigned(world: &mut World, objective: Entity, event: &mut ObjectiveAssigned) {
    let Some(target) = world.get::<TargetObjective>(objective) else {
        event.cancelled = true;
        return;
    };
    if target.target.is_some() {
        return;
    }
    let Some(pick) = world.get::<PickRandomPerson>(objective).cloned() else {
        return;
    };
    // Пул — только живые гуманоиды (`AliveHumansPool`).
    if pick
        .pool
        .as_ref()
        .is_some_and(|p| crate::entity_effects::tag(p) != "AliveHumansPool")
    {
        event.cancelled = true;
        return;
    }
    let node = DataNode::seq(pick.conditions.clone());
    let Some(conditions) = crate::entity_effects::parse_conditions(world, Some(&node)) else {
        event.cancelled = true;
        return;
    };
    match pick_from_pool(world, event.mind, &conditions) {
        Some(picked) => set_target(world, objective, picked),
        None => event.cancelled = true,
    }
}

fn on_specific_person_assigned(
    world: &mut World,
    objective: Entity,
    event: &mut ObjectiveAssigned,
) {
    let Some(target) = world.get::<TargetObjective>(objective) else {
        event.cancelled = true;
        return;
    };
    if target.target.is_some() {
        return;
    }
    let Some(user) = world.get::<Mind>(event.mind).and_then(|m| m.owned_entity) else {
        event.cancelled = true;
        return;
    };
    match world.get::<TargetOverride>(user).and_then(|t| t.target) {
        Some(picked) => set_target(world, objective, picked),
        None => event.cancelled = true,
    }
}

// Условия (`KillPersonConditionSystem` и др.).

fn kill_progress(
    world: &mut World,
    target: Entity,
    require_dead: bool,
    require_maroon: bool,
) -> f32 {
    let Some(owned) = world.get::<Mind>(target).and_then(|m| m.owned_entity) else {
        return 1.0;
    };
    let dead = is_character_dead_ic(world, target);
    let marooned = !crate::emergency_shuttle::is_target_escaping(world, owned)
        || is_character_unrevivable_ic(world, target);
    let (mut require_dead, mut require_maroon) = (require_dead, require_maroon);
    if !world.cvar(&crate::emergency_shuttle::EMERGENCY_SHUTTLE_ENABLED) && require_maroon {
        require_dead = true;
        require_maroon = false;
    }
    if require_dead && !dead {
        return 0.0;
    }
    let arrived = crate::emergency_shuttle::emergency_shuttle_arrived(world);
    let left = world
        .get_resource::<crate::emergency_shuttle::Evacuation>()
        .is_some_and(|e| e.left);
    if require_maroon && !arrived {
        return 0.0;
    }
    if require_maroon && !left {
        return if marooned { 0.5 } else { 0.0 };
    }
    if require_maroon && left {
        return if marooned { 1.0 } else { 0.0 };
    }
    1.0
}

fn escape_progress(world: &mut World, mind: Entity) -> f32 {
    let Some(owned) = world.get::<Mind>(mind).and_then(|m| m.owned_entity) else {
        return 0.0;
    };
    if is_character_dead_ic(world, mind) {
        return 0.0;
    }
    let escaping = crate::emergency_shuttle::is_target_escaping(world, owned);
    if crate::cuffs::is_cuffed(world, owned, true) {
        return if escaping { 0.5 } else { 0.0 };
    }
    if escaping { 1.0 } else { 0.0 }
}

// Условия на разум (`EntityConditions/Conditions/Mind`).

/// Теги антагониста (`AntagonistTagCondition`).
#[derive(Debug)]
struct AntagonistTagCondition {
    tags: Vec<String>,
    allow_non_antags: bool,
    inverted: bool,
}

impl ConditionKind for AntagonistTagCondition {
    fn check(&self, world: &mut World, target: Entity, _: Option<Entity>) -> bool {
        if world.get::<Mind>(target).is_none() {
            return false;
        }
        match roles::try_get_all_antag_tags(world, target) {
            Some(tags) => tags.iter().any(|t| self.tags.contains(t)),
            None => self.allow_non_antags && !self.inverted,
        }
    }
}

/// Антагонист (`AntagonistCondition`).
#[derive(Debug)]
struct AntagonistCondition;

impl ConditionKind for AntagonistCondition {
    fn check(&self, world: &mut World, target: Entity, _: Option<Entity>) -> bool {
        world.get::<Mind>(target).is_some() && roles::mind_is_antagonist(world, Some(target))
    }
}

/// Роль по белому списку (`RoleCondition`): на разуме или теле.
#[derive(Debug)]
struct RoleCondition {
    whitelist: EntityWhitelist,
}

fn mind_or_body(world: &World, target: Entity) -> Option<Entity> {
    if world.get::<Mind>(target).is_some() {
        return Some(target);
    }
    world
        .get::<crate::mind::MindContainer>(target)?
        .mind
        .filter(|m| world.get::<Mind>(*m).is_some())
}

impl ConditionKind for RoleCondition {
    fn check(&self, world: &mut World, target: Entity, _: Option<Entity>) -> bool {
        mind_or_body(world, target)
            .is_some_and(|m| roles::mind_has_role_whitelist(world, m, &self.whitelist))
    }
}

/// Должность из списка (`JobCondition`): на разуме или теле.
#[derive(Debug)]
struct JobCondition {
    jobs: Vec<String>,
}

impl ConditionKind for JobCondition {
    fn check(&self, world: &mut World, target: Entity, _: Option<Entity>) -> bool {
        let jobs: Vec<&str> = self.jobs.iter().map(String::as_str).collect();
        mind_or_body(world, target)
            .is_some_and(|m| roles::mind_has_job_with_id(world, Some(m), &jobs))
    }
}

/// Есть цель по спискам (`ObjectiveCondition`).
#[derive(Debug)]
struct ObjectiveCondition {
    whitelist: Option<EntityWhitelist>,
    blacklist: Option<EntityWhitelist>,
}

impl ConditionKind for ObjectiveCondition {
    fn check(&self, world: &mut World, target: Entity, _: Option<Entity>) -> bool {
        objectives_of(world, target).into_iter().any(|o| {
            self.whitelist.as_ref().is_none_or(|w| w.is_valid(world, o))
                && self
                    .blacklist
                    .as_ref()
                    .is_none_or(|b| !b.is_valid(world, o))
        })
    }
}

/// У источника есть цель на этот разум (`ObjectiveTargetCondition`).
#[derive(Debug)]
struct ObjectiveTargetCondition {
    whitelist: Option<EntityWhitelist>,
}

impl ConditionKind for ObjectiveTargetCondition {
    fn check(&self, world: &mut World, target: Entity, source: Option<Entity>) -> bool {
        if world.get::<Mind>(target).is_none() {
            return false;
        }
        let Some(source) = source.filter(|s| world.get::<Mind>(*s).is_some()) else {
            return false;
        };
        objectives_of(world, source).into_iter().any(|o| {
            target_of(world, o) == Some(target)
                && self.whitelist.as_ref().is_none_or(|w| w.is_valid(world, o))
        })
    }
}

/// Тело по спискам (`BodyWhitelistCondition`).
#[derive(Debug)]
struct BodyWhitelistCondition {
    whitelist: Option<EntityWhitelist>,
    blacklist: Option<EntityWhitelist>,
}

impl ConditionKind for BodyWhitelistCondition {
    fn check(&self, world: &mut World, target: Entity, _: Option<Entity>) -> bool {
        let Some(body) = world.get::<Mind>(target).and_then(|m| m.owned_entity) else {
            return false;
        };
        self.whitelist
            .as_ref()
            .is_none_or(|w| w.is_valid(world, body))
            && self
                .blacklist
                .as_ref()
                .is_none_or(|b| !b.is_valid(world, body))
    }
}

/// Другой отдел, чем у источника (`DifferentDepartmentCondition`).
#[derive(Debug)]
struct DifferentDepartmentCondition;

impl ConditionKind for DifferentDepartmentCondition {
    fn check(&self, world: &mut World, target: Entity, source: Option<Entity>) -> bool {
        if world.get::<Mind>(target).is_none() {
            return false;
        }
        let Some(source) = source else {
            return true;
        };
        let Some(source_job) = roles::mind_try_get_job_id(world, Some(source)) else {
            return true;
        };
        let Some(job) = roles::mind_try_get_job_id(world, Some(target)) else {
            return true;
        };
        let a = roles::job_departments(world, &source_job);
        let b = roles::job_departments(world, &job);
        !a.iter().any(|d| b.contains(d))
    }
}

fn whitelist(node: &DataNode, key: &str) -> Option<EntityWhitelist> {
    field::<EntityWhitelist>(node, key)
}

fn register_conditions(world: &mut World) {
    world.register_condition("AntagonistTagCondition", |node| {
        Some(Arc::new(AntagonistTagCondition {
            tags: field(node, "tags").unwrap_or_default(),
            allow_non_antags: crate::entity_effects::flag(node, "allowNonAntags").unwrap_or(true),
            inverted: crate::entity_effects::flag(node, "inverted").unwrap_or(false),
        }))
    });
    world.register_condition("AntagonistCondition", |_| {
        Some(Arc::new(AntagonistCondition))
    });
    world.register_condition("RoleCondition", |node| {
        Some(Arc::new(RoleCondition {
            whitelist: whitelist(node, "whitelist")?,
        }))
    });
    world.register_condition("JobCondition", |node| {
        Some(Arc::new(JobCondition {
            jobs: field(node, "jobs")?,
        }))
    });
    world.register_condition("ObjectiveCondition", |node| {
        Some(Arc::new(ObjectiveCondition {
            whitelist: whitelist(node, "whitelist"),
            blacklist: whitelist(node, "blacklist"),
        }))
    });
    world.register_condition("ObjectiveTargetCondition", |node| {
        Some(Arc::new(ObjectiveTargetCondition {
            whitelist: whitelist(node, "whitelist"),
        }))
    });
    world.register_condition("BodyWhitelistCondition", |node| {
        Some(Arc::new(BodyWhitelistCondition {
            whitelist: whitelist(node, "whitelist"),
            blacklist: whitelist(node, "blacklist"),
        }))
    });
    world.register_condition("DifferentDepartmentCondition", |_| {
        Some(Arc::new(DifferentDepartmentCondition))
    });
}

fn component_id_by_name(world: &World, name: &str) -> Option<bevy_ecs::component::ComponentId> {
    let registry = world.get_resource::<astrocore_ecs::ComponentRegistry>()?;
    Some(registry.get(name)?.id)
}

fn install_requirements(world: &mut World) {
    world.subscribe::<NotJobRequirement, RequirementCheck>(|world, objective, event| {
        if event.cancelled {
            return;
        }
        let Some(jobs) = world
            .get::<NotJobRequirement>(objective)
            .map(|r| r.jobs.clone())
        else {
            return;
        };
        if roles::mind_try_get_job_id(world, Some(event.mind)).is_some_and(|j| jobs.contains(&j)) {
            event.cancelled = true;
        }
    });
    world.subscribe::<RoleRequirement, RequirementCheck>(|world, objective, event| {
        if event.cancelled {
            return;
        }
        let Some(required) = world
            .get::<RoleRequirement>(objective)
            .map(|r| r.roles.clone())
        else {
            return;
        };
        let mind_roles = world
            .get::<Mind>(event.mind)
            .map(|m| m.roles.clone())
            .unwrap_or_default();
        for name in required {
            let Some(id) = component_id_by_name(world, &name) else {
                eprintln!("RoleRequirement: нет компонента роли {name}");
                continue;
            };
            let has = mind_roles.iter().any(|r| {
                world
                    .get_entity(*r)
                    .is_ok_and(|e| e.contains_id(id) && e.contains::<roles::MindRole>())
            });
            if has {
                return;
            }
        }
        event.cancelled = true;
    });
    world.subscribe::<ObjectiveBlacklistRequirement, RequirementCheck>(
        |world, objective, event| {
            if event.cancelled {
                return;
            }
            let Some(blacklist) = world
                .get::<ObjectiveBlacklistRequirement>(objective)
                .map(|r| r.blacklist.clone())
            else {
                return;
            };
            if objectives_of(world, event.mind)
                .into_iter()
                .any(|o| blacklist.is_valid(world, o))
            {
                event.cancelled = true;
            }
        },
    );
    world.subscribe::<SpeciesRequirement, RequirementCheck>(|world, objective, event| {
        if event.cancelled {
            return;
        }
        let allowed = world
            .get::<SpeciesRequirement>(objective)
            .map(|r| r.allowed_species.clone())
            .unwrap_or_default();
        let species = world
            .get::<Mind>(event.mind)
            .and_then(|m| m.owned_entity)
            .and_then(|o| world.get::<crate::body::HumanoidProfile>(o))
            .map(|p| p.species.clone());
        match species {
            Some(species) if allowed.contains(&species) => {}
            _ => event.cancelled = true,
        }
    });
    // Не меньше `count` назначенных антагонистов этих видов во всех правилах, считая себя.
    world.subscribe::<MultipleAntagsRequirement, RequirementCheck>(|world, objective, event| {
        if event.cancelled {
            return;
        }
        let Some(comp) = world.get::<MultipleAntagsRequirement>(objective).cloned() else {
            return;
        };
        let mut rules: Vec<Entity> = world
            .query_filtered::<Entity, bevy_ecs::query::With<crate::antag_selection::AntagSelection>>()
            .iter(world)
            .collect();
        rules.sort();
        let count: i32 = rules
            .into_iter()
            .flat_map(|rule| {
                comp.antags
                    .iter()
                    .map(move |proto| (rule, proto.clone()))
                    .collect::<Vec<_>>()
            })
            .map(|(rule, proto)| crate::antag_selection::assigned_antag_count(world, rule, &proto))
            .sum();
        if count < comp.count {
            event.cancelled = true;
        }
    });
    world.subscribe::<NotCommandRequirement, RequirementCheck>(|world, _, event| {
        if event.cancelled {
            return;
        }
        let command = world
            .get::<Mind>(event.mind)
            .and_then(|m| m.owned_entity)
            .is_some_and(|o| world.get::<crate::job_specials::CommandStaff>(o).is_some());
        if command {
            event.cancelled = true;
        }
    });
}

fn install_conditions(world: &mut World) {
    world.subscribe::<TargetObjective, ObjectiveAfterAssign>(|world, objective, _| {
        let Some(component) = world.get::<TargetObjective>(objective).cloned() else {
            return;
        };
        let Some(target) = component.target else {
            return;
        };
        let title = target_title(world, target, &component.title);
        set_name(world, objective, title);
    });
    world.subscribe::<PickRandomPerson, ObjectiveAssigned>(on_random_person_assigned);
    world.subscribe::<PickSpecificPerson, ObjectiveAssigned>(on_specific_person_assigned);
    world.subscribe::<KillPersonCondition, ObjectiveGetProgress>(|world, objective, event| {
        let Some(target) = target_of(world, objective) else {
            return;
        };
        let Some(c) = world.get::<KillPersonCondition>(objective).copied() else {
            return;
        };
        event.progress = Some(kill_progress(
            world,
            target,
            c.require_dead,
            c.require_maroon,
        ));
    });
    world.subscribe::<KeepAliveCondition, ObjectiveGetProgress>(|world, objective, event| {
        let Some(target) = target_of(world, objective) else {
            return;
        };
        let alive = world.get::<Mind>(target).is_some() && !is_character_dead_ic(world, target);
        event.progress = Some(if alive { 1.0 } else { 0.0 });
    });
    world.subscribe::<EscapeShuttleCondition, ObjectiveGetProgress>(|world, _, event| {
        event.progress = Some(escape_progress(world, event.mind));
    });
    world.subscribe::<SurviveCondition, ObjectiveGetProgress>(|world, _, event| {
        let dead = is_character_dead_ic(world, event.mind);
        event.progress = Some(if dead { 0.0 } else { 1.0 });
    });
    world.subscribe::<DieCondition, ObjectiveGetProgress>(|world, _, event| {
        let dead = is_character_dead_ic(world, event.mind);
        event.progress = Some(if dead { 1.0 } else { 0.0 });
    });
    world.subscribe::<FreeObjective, ObjectiveGetProgress>(|_, _, event| {
        event.progress = Some(1.0);
    });
    world.subscribe::<NumberObjective, ObjectiveAssigned>(|world, objective, _| {
        let Some((min, max)) = world
            .get::<NumberObjective>(objective)
            .map(|n| (n.min, n.max))
        else {
            return;
        };
        let target = crate::random::random(world).range(min, max + 1);
        if let Some(mut n) = world.get_mut::<NumberObjective>(objective) {
            n.target = target;
        }
    });
    world.subscribe::<NumberObjective, ObjectiveAfterAssign>(|world, objective, _| {
        let Some(n) = world.get::<NumberObjective>(objective).cloned() else {
            return;
        };
        let count = [("count", LocArg::from(i64::from(n.target)))];
        if let Some(title) = &n.title {
            let text = loc(world, title, &count);
            set_name(world, objective, text);
        }
        if let Some(description) = &n.description {
            let text = loc(world, description, &count);
            set_description(world, objective, text);
        }
    });
}

/// Число цели (`GetTarget`).
pub fn number_target(world: &World, objective: Entity) -> i32 {
    world
        .get::<NumberObjective>(objective)
        .map_or(0, |n| n.target)
}

pub fn install(world: &mut World, side: Side) {
    world.register_cvar(&GAME_SHOW_GREENTEXT);
    world.register_data_component::<Objective>();
    world.register_data_component::<NotJobRequirement>();
    world.register_data_component::<RoleRequirement>();
    world.register_data_component::<ObjectiveLimit>();
    world.register_data_component::<ObjectiveBlacklistRequirement>();
    world.register_data_component::<SpeciesRequirement>();
    world.register_data_component::<NotCommandRequirement>();
    world.register_data_component::<MultipleAntagsRequirement>();
    world.register_data_component::<TargetObjective>();
    world.register_data_component::<PickRandomPerson>();
    world.register_data_component::<PickSpecificPerson>();
    world.register_data_component::<TargetOverride>();
    world.register_data_component::<KillPersonCondition>();
    world.register_data_component::<NumberObjective>();
    register_markers(world);
    register_conditions(world);
    if !side.is_server() {
        return;
    }
    install_requirements(world);
    install_conditions(world);
    world.subscribe_broadcast::<RoundEndTextAppend>(on_round_end_text);
}

#[cfg(test)]
mod tests;
