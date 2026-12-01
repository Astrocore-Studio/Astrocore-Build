//! Выбор антагонистов правилами режима: описание антагониста (`antagSpecifier`: роли
//! настроек, должности, списки сущностей, компоненты, роли разума, снаряжение, брифинг,
//! спавнер роли призрака), число по игрокам (постоянное или линейное), отбор из игроков
//! по настройкам персонажа до появления, после раздачи должностей или при запуске правила,
//! выдача сущности (на месте, новое тело от правила или своя сущность игрока), компонентов,
//! снаряжения, разума, ролей и брифинга; поздний вход с шансом 50 %; спавнеры ролей
//! призраков для недобранных мест; запреты должностей выбранным; цели антагонистам
//! (постоянные и случайные по группам); итоги — агенты правила. Образец —
//! `AntagSelectionSystem` (с `.API`, `.API.Assignment`), `ServerAntagSelectionSystem`,
//! `AntagSpecifierPrototype`, `AntagSelectionComponent`, `GhostRoleAntagSpawnerComponent`,
//! `AntagCountSelector`, `FixedAntagCount`, `LinearAntagCount`, `AntagObjectivesSystem`,
//! `AntagRandomObjectivesSystem`, `AntagSpawnerSystem`, `AntagMultipleRoleSpawnerSystem`,
//! `AntagImmuneComponent`, `NoJobsAvailableSpawningEvent` SS14 @ 2f4a2aad.
//!
//! Как в SS14: игроки берутся в случайном порядке с равным весом, описания антагонистов —
//! с конца списка; занятое место убирается обменом с последним (`RemoveSwap`); число
//! следующего описания считается от игроков, оставшихся после предыдущих (`PlayerRatio`);
//! проверка исключительного антагониста передаёт тело вместо разума и поэтому не видит
//! уже назначенных; компоненты разума описания (`mindComponents`) не применяются.
//! Отличие: отключённых сессий нет — у вышедшего игрока сессия удаляется. Нет пока:
//! запретов на роли антагонистов (банов ролей), учёта наигранного времени, переноса
//! наблюдающих за спавнером призраков (`TransferFollowers`), случайного места на станции
//! (`AntagRandomSpawn`), принудительного назначения админом (`ForceMakeAntag`), проверки
//! прибывающих на шаттле (`IsOnArrivals`).

use std::collections::BTreeSet;
use std::sync::Arc;

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_data::DataNode;
use astrocore_ecs::{ComponentRegistry, EventWorldExt, LifecycleWorldExt, RegistryWorldExt};
use astrocore_loc::EntityNameWorldExt;
use astrocore_map::{MapCoordinates, MapWorldExt, SpawnWorldExt, TransformWorldExt};
use astrocore_net::{NetEventWorldExt, NetTarget, NetUserId, Session};
use astrocore_prototypes::Prototypes;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::entity_effects::{field, flag, tag, text};
use crate::examine::loc;
use crate::game_ticker::{
    ActiveGameRule, DelayedStartRule, GameRule, GameRuleEvent, GameRunLevel, PlayerSpawnComplete,
    RulePlayerJobsAssigned, RulePlayerSpawning,
};
use crate::ghost::Ghost;
use crate::mind::Mind;
use crate::objectives::{ObjectivesTextGetInfo, add_objective, get_random_objective};
use crate::roles;
use crate::whitelist::EntityWhitelist;

/// Шанс стать антагонистом при позднем входе (`LateJoinRandomChance`).
pub const LATE_JOIN_RANDOM_CHANCE: f32 = 0.5;

/// Можно ли быть антагонистом нескольких правил (`AntagAcceptability`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AntagAcceptability {
    #[default]
    None,
    NotExclusive,
    All,
}

/// Брифинг антагонисту (`BriefingData`).
#[derive(Debug, Clone, Default)]
pub struct BriefingData {
    pub text: Option<String>,
    pub color: Option<String>,
    pub sound: Option<SoundSpecifier>,
}

/// Описание антагониста (`AntagSpecifierPrototype`).
#[derive(Debug, Clone, Default)]
pub struct AntagSpecifier {
    pub id: String,
    pub pref_roles: Vec<String>,
    pub multi_antag_setting: AntagAcceptability,
    pub pick_player: bool,
    pub job_whitelist: Option<BTreeSet<String>>,
    pub job_blacklist: Option<BTreeSet<String>>,
    pub allow_non_humans: bool,
    pub whitelist: Option<EntityWhitelist>,
    pub blacklist: Option<EntityWhitelist>,
    /// Компоненты сущности антагониста (`ComponentRegistry`): узлы `- type: Имя`.
    pub components: Vec<DataNode>,
    pub mind_roles: Vec<String>,
    pub starting_gear: Option<String>,
    pub role_loadout: Vec<String>,
    pub briefing: Option<BriefingData>,
    pub spawner_prototype: Option<String>,
}

fn strings(node: Option<&DataNode>) -> Vec<String> {
    node.and_then(DataNode::as_seq)
        .map(|l| {
            l.iter()
                .filter_map(|n| n.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// Описание по имени: поля `[AlwaysPushInheritance]` складываются с родительскими.
pub fn antag_specifier(world: &World, id: &str) -> Option<Arc<AntagSpecifier>> {
    const KIND: &str = "antagSpecifier";
    let prototypes = world.get_resource::<Prototypes>()?;
    let node = prototypes.resolved_node(KIND, id)?;
    let mut spec = AntagSpecifier {
        id: id.to_owned(),
        pref_roles: strings(node.get("prefRoles")),
        multi_antag_setting: match text(node, "multiAntagSetting").as_deref() {
            Some("NotExclusive") => AntagAcceptability::NotExclusive,
            Some("All") => AntagAcceptability::All,
            _ => AntagAcceptability::None,
        },
        pick_player: flag(node, "pickPlayer").unwrap_or(true),
        allow_non_humans: flag(node, "allowNonHumans").unwrap_or(false),
        starting_gear: text(node, "startingGear"),
        role_loadout: strings(node.get("roleLoadout")),
        spawner_prototype: text(node, "spawnerPrototype"),
        briefing: node.get("briefing").map(|b| BriefingData {
            text: text(b, "text"),
            color: text(b, "color"),
            sound: field(b, "sound"),
        }),
        ..AntagSpecifier::default()
    };
    // Складываемые поля — по всем предкам.
    let mut queue = vec![id.to_owned()];
    let mut seen = BTreeSet::new();
    let mut mind_roles = Vec::new();
    while let Some(next) = queue.pop() {
        if !seen.insert(next.clone()) {
            continue;
        }
        let Some(node) = prototypes.resolved_node(KIND, &next) else {
            continue;
        };
        let raw = |key: &str| strings(node.get(key));
        if node.get("jobWhitelist").is_some() {
            spec.job_whitelist
                .get_or_insert_with(BTreeSet::new)
                .extend(raw("jobWhitelist"));
        }
        if node.get("jobBlacklist").is_some() {
            spec.job_blacklist
                .get_or_insert_with(BTreeSet::new)
                .extend(raw("jobBlacklist"));
        }
        if spec.whitelist.is_none() {
            spec.whitelist = field(node, "whitelist");
        }
        if spec.blacklist.is_none() {
            spec.blacklist = field(node, "blacklist");
        }
        for component in node
            .get("components")
            .and_then(DataNode::as_seq)
            .unwrap_or(&[])
        {
            let name = text(component, "type");
            if !spec.components.iter().any(|c| text(c, "type") == name) {
                spec.components.push(component.clone());
            }
        }
        for role in raw("mindRoles") {
            if !mind_roles.contains(&role) {
                mind_roles.push(role);
            }
        }
        queue.extend(prototypes.parents(KIND, &next).iter().cloned());
    }
    spec.mind_roles = mind_roles;
    Some(Arc::new(spec))
}

/// Число антагонистов описания (`AntagCountSelector`).
#[derive(Debug, Clone, PartialEq)]
pub struct AntagCountSelector {
    pub proto: String,
    pub player_ratio: i32,
    pub kind: AntagCountKind,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AntagCountKind {
    /// Всегда столько (`FixedAntagCount`).
    Fixed(i32),
    /// Игроки / `PlayerRatio` в пределах (`LinearAntagCount`).
    Linear { min: i32, max: i32 },
}

impl AntagCountSelector {
    fn parse(node: &DataNode) -> Option<Self> {
        let proto = text(node, "proto")?;
        let player_ratio = field(node, "playerRatio").unwrap_or(10);
        let kind = match tag(node) {
            "FixedAntagCount" => AntagCountKind::Fixed(field(node, "count").unwrap_or(1)),
            "LinearAntagCount" => {
                let range = node.get("range")?;
                AntagCountKind::Linear {
                    min: field::<f32>(range, "min").unwrap_or(0.0) as i32,
                    max: field::<f32>(range, "max").unwrap_or(0.0) as i32,
                }
            }
            other => {
                eprintln!("неизвестный счётчик антагонистов {other}");
                return None;
            }
        };
        Some(Self {
            proto,
            player_ratio,
            kind,
        })
    }

    /// Сколько антагонистов на игроков (`GetTargetAntagCount`).
    pub fn target_count(&self, player_count: i32) -> i32 {
        match self.kind {
            AntagCountKind::Fixed(count) => count,
            AntagCountKind::Linear { min, max } => {
                (player_count / self.player_ratio.max(1)).clamp(min, max.max(min))
            }
        }
    }
}

/// Когда выбирать (`AntagSelectionTime`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AntagSelectionTime {
    PrePlayerSpawn,
    JobsAssigned,
    #[default]
    RuleStarted,
    Never,
}

fn yes() -> bool {
    true
}

/// Выбор антагонистов правила (`AntagSelectionComponent`).
#[derive(Component, Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AntagSelection {
    #[serde(default)]
    pub assignment_handled: bool,
    #[serde(default)]
    pub pre_selections_complete: bool,
    #[serde(default)]
    pub late_join_additional: bool,
    #[serde(default)]
    pub antags: Vec<DataNode>,
    #[serde(default)]
    pub selection_time: AntagSelectionTime,
    #[serde(default)]
    pub agent_name: Option<String>,
    #[serde(default = "yes")]
    pub remove_upon_failed_spawn: bool,
    /// Описание → предвыбранные сессии, по порядку (`PreSelectedSessions`).
    #[serde(skip)]
    pub pre_selected: Vec<(String, Vec<Entity>)>,
    /// Описание → разумы и имена (`AssignedMinds`).
    #[serde(skip)]
    pub assigned_minds: Vec<(String, Vec<(Entity, String)>)>,
}

impl AntagSelection {
    pub fn selectors(&self) -> Vec<AntagCountSelector> {
        self.antags
            .iter()
            .filter_map(AntagCountSelector::parse)
            .collect()
    }

    fn pre_selected_set(&self, proto: &str) -> Option<&Vec<Entity>> {
        self.pre_selected
            .iter()
            .find(|(p, _)| p == proto)
            .map(|(_, s)| s)
    }
}

/// Спавнер роли призрака антагониста (`GhostRoleAntagSpawnerComponent`).
#[derive(Component, Debug, Clone, Default, Serialize, Deserialize)]
pub struct GhostRoleAntagSpawner {
    #[serde(skip)]
    pub rule: Option<Entity>,
    #[serde(skip)]
    pub definition: Option<String>,
}

/// Не может стать антагонистом (`AntagImmuneComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct AntagImmune {}

/// Постоянные цели антагонистам правила (`AntagObjectivesComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AntagObjectives {
    pub objectives: Vec<String>,
}

fn one() -> f32 {
    1.0
}
fn twenty() -> i32 {
    20
}

/// Набор групп случайных целей (`AntagObjectiveSet`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AntagObjectiveSet {
    pub groups: String,
    #[serde(default = "one")]
    pub prob: f32,
    #[serde(default = "twenty")]
    pub max_picks: i32,
}

/// Случайные цели антагонистам правила (`AntagRandomObjectivesComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AntagRandomObjectives {
    pub sets: Vec<AntagObjectiveSet>,
    pub max_difficulty: f32,
}

/// Правило создаёт антагониста из прототипа (`AntagSpawnerComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AntagSpawner {
    pub prototype: String,
}

/// Прототипы по описанию антагониста (`AntagMultipleRoleSpawnerComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AntagMultipleRoleSpawner {
    pub antag_role_to_prototypes: std::collections::BTreeMap<String, Vec<String>>,
    pub pick_and_take: bool,
}

// События.

/// Правило создаёт сущность антагониста (`AntagSelectEntityEvent`). На правиле и
/// широковещательно.
#[derive(Debug, Clone)]
pub struct AntagSelectEntity {
    pub rule: Entity,
    pub antag: Arc<AntagSpecifier>,
    pub coords: MapCoordinates,
    pub session: Option<Entity>,
    pub entity: Option<Entity>,
}

/// Где появиться антагонисту (`AntagSelectLocationEvent`). На правиле и широковещательно.
#[derive(Debug, Clone)]
pub struct AntagSelectLocation {
    pub rule: Entity,
    pub antag: Arc<AntagSpecifier>,
    pub session: Option<Entity>,
    pub coordinates: Vec<MapCoordinates>,
}

/// Антагонист назначен (`AfterAntagEntitySelectedEvent`). На правиле и широковещательно.
#[derive(Debug, Clone)]
pub struct AfterAntagEntitySelected {
    pub session: Option<Entity>,
    pub entity: Entity,
    pub rule: Entity,
    pub def: Arc<AntagSpecifier>,
}

/// Игроку не досталось должности (`NoJobsAvailableSpawningEvent`). Широковещательно.
#[derive(Debug, Clone, Copy)]
pub struct NoJobsAvailableSpawning {
    pub player: Entity,
}

/// Место антагониста правила (`AntagRule`).
#[derive(Debug, Clone)]
struct AntagRule {
    rule: Entity,
    def: Arc<AntagSpecifier>,
    active: bool,
    count: i32,
}

/// Отбор между событиями раунда (`_preSpawnRules`, `_postSpawnRules`, `_delayedAntags`).
#[derive(Resource, Default)]
struct SelectionState {
    post_spawn: Option<Vec<AntagRule>>,
    delayed: Vec<(Entity, Arc<AntagSpecifier>, Entity)>,
}

// Игроки (`AntagSelectionSystem.API`).

fn session_attached(world: &World, session: Entity) -> Option<Entity> {
    world.get::<Session>(session)?.attached
}

fn session_user(world: &World, session: Entity) -> Option<NetUserId> {
    world.get::<Session>(session).map(|s| s.user_id)
}

/// Отключён ли (`IsDisconnected`): сессии больше нет.
pub fn is_disconnected(world: &World, session: Entity) -> bool {
    world.get::<Session>(session).is_none()
}

fn all_sessions(world: &mut World) -> Vec<Entity> {
    let mut list: Vec<Entity> = world
        .query_filtered::<Entity, bevy_ecs::query::With<Session>>()
        .iter(world)
        .collect();
    list.sort();
    list
}

/// Играющие (`GetActivePlayers`): с сущностью, не призраки.
pub fn active_players(world: &mut World) -> Vec<Entity> {
    all_sessions(world)
        .into_iter()
        .filter(|s| {
            !is_disconnected(world, *s)
                && session_attached(world, *s).is_some_and(|e| world.get::<Ghost>(e).is_none())
        })
        .collect()
}

/// Сколько играет (`GetActivePlayerCount`).
pub fn active_player_count(world: &mut World) -> i32 {
    active_players(world).len() as i32
}

fn session_mind(world: &World, session: Entity) -> Option<Entity> {
    crate::mind::mind_of_user(world, session_user(world, session)?)
}

// Правила.

fn all_rules(world: &mut World) -> Vec<Entity> {
    let mut list: Vec<Entity> = world
        .query_filtered::<Entity, (
            bevy_ecs::query::With<AntagSelection>,
            bevy_ecs::query::With<GameRule>,
        )>()
        .iter(world)
        .collect();
    list.sort();
    list
}

fn is_active(world: &World, rule: Entity) -> bool {
    world.get::<ActiveGameRule>(rule).is_some()
}

fn selection(world: &World, rule: Entity) -> Option<AntagSelection> {
    world.get::<AntagSelection>(rule).cloned()
}

fn with_selection<R>(
    world: &mut World,
    rule: Entity,
    f: impl FnOnce(&mut AntagSelection) -> R,
) -> Option<R> {
    let mut comp = world.get_mut::<AntagSelection>(rule)?;
    Some(f(&mut comp))
}

/// Число описания с учётом занятых предыдущими (`GetTargetAntagCount`).
fn target_count(selector: &AntagCountSelector, player_count: i32, running: &mut i32) -> i32 {
    let count = selector.target_count(player_count - *running);
    *running += count * selector.player_ratio;
    count
}

/// Описания правила с числами (`GetAntags`).
fn get_antags(world: &World, rule: Entity, player_count: i32) -> Vec<(Arc<AntagSpecifier>, i32)> {
    let Some(comp) = selection(world, rule) else {
        return Vec::new();
    };
    let mut running = 0;
    let mut antags = Vec::new();
    for selector in comp.selectors() {
        let Some(def) = antag_specifier(world, &selector.proto) else {
            continue;
        };
        antags.push((def, target_count(&selector, player_count, &mut running)));
    }
    antags
}

/// Всего антагонистов правила (`GetTotalAntagCount`).
pub fn total_antag_count(world: &World, rule: Entity, player_count: i32) -> i32 {
    get_antags(world, rule, player_count)
        .iter()
        .map(|(_, c)| c)
        .sum()
}

/// Сколько нужно антагонистов описания (`GetTargetAntagCount`).
pub fn target_antag_count(world: &World, rule: Entity, player_count: i32, proto: &str) -> i32 {
    match get_antags(world, rule, player_count)
        .into_iter()
        .find(|(d, _)| d.id == proto)
    {
        Some((_, count)) => count,
        None => {
            eprintln!("в правиле {rule:?} нет антагониста {proto}");
            0
        }
    }
}

/// Назначено антагонистов описания (`GetAssignedAntagCount`).
pub fn assigned_antag_count(world: &World, rule: Entity, proto: &str) -> i32 {
    world
        .get::<AntagSelection>(rule)
        .and_then(|c| c.assigned_minds.iter().find(|(p, _)| p == proto))
        .map_or(0, |(_, m)| m.len() as i32)
}

/// Все ли места описания заняты (`AllAntagsAssigned`).
pub fn all_antags_assigned(world: &World, rule: Entity, proto: &str, players: i32) -> bool {
    assigned_antag_count(world, rule, proto) >= target_antag_count(world, rule, players, proto)
}

/// Разумы и имена антагонистов правила (`GetAntagIdentities`).
pub fn antag_identities(world: &World, rule: Entity) -> Vec<(Entity, String)> {
    world
        .get::<AntagSelection>(rule)
        .map(|c| {
            c.assigned_minds
                .iter()
                .flat_map(|(_, m)| m.iter().cloned())
                .collect()
        })
        .unwrap_or_default()
}

/// Имя игрока антагониста для итогов (`SessionData.UserName` из `GetAntagIdentifiers`):
/// по первому владельцу разума.
pub fn antag_username(world: &World, mind: Entity) -> String {
    world
        .get::<crate::mind::Mind>(mind)
        .and_then(|m| m.original_owner_user_id)
        .and_then(|u| {
            world
                .resource::<crate::game_ticker::GameTicker>()
                .player_names
                .get(&u)
                .cloned()
        })
        .unwrap_or_default()
}

/// Разумы антагонистов с владельцем (`GetAntagMinds`).
pub fn antag_minds(world: &World, rule: Entity) -> Vec<Entity> {
    antag_identities(world, rule)
        .into_iter()
        .map(|(m, _)| m)
        .filter(|m| {
            world
                .get::<Mind>(*m)
                .is_some_and(|s| s.original_owner_user_id.is_some())
        })
        .collect()
}

/// Первые тела живых антагонистов (`GetAliveAntags`).
pub fn alive_antags(world: &mut World, rule: Entity) -> Vec<Entity> {
    let mut result = Vec::new();
    for mind in antag_minds(world, rule) {
        if crate::mind::is_character_dead_ic(world, mind) {
            continue;
        }
        if let Some(original) = world
            .get::<Mind>(mind)
            .and_then(|m| m.original_owned_entity)
        {
            result.push(original);
        }
    }
    result
}

/// Сколько антагонистов живы (`GetAliveAntagCount`).
pub fn alive_antag_count(world: &mut World, rule: Entity) -> i32 {
    let minds = antag_minds(world, rule);
    minds
        .into_iter()
        .filter(|m| !crate::mind::is_character_dead_ic(world, *m))
        .count() as i32
}

/// Есть ли живые (`AnyAliveAntags`).
pub fn any_alive_antags(world: &mut World, rule: Entity) -> bool {
    !alive_antags(world, rule).is_empty()
}

/// Все живы (`AllAntagsAlive`): как в SS14, сравнивается с числом описаний.
pub fn all_antags_alive(world: &mut World, rule: Entity) -> bool {
    let descriptions = world
        .get::<AntagSelection>(rule)
        .map_or(0, |c| c.assigned_minds.len() as i32);
    alive_antag_count(world, rule) == descriptions
}

// Брифинг (`SendBriefing`).

/// Брифинг игроку: звук и сообщение в чат сервера цветом.
pub fn send_briefing(
    world: &mut World,
    session: Option<Entity>,
    briefing: &str,
    color: Option<String>,
    sound: Option<&SoundSpecifier>,
) {
    let Some(session) = session.filter(|s| !is_disconnected(world, *s)) else {
        return;
    };
    if let Some(sound) = sound {
        world.play_global(sound, NetTarget::Session(session));
    }
    if !briefing.is_empty() {
        let wrapped = loc(
            world,
            "chat-manager-server-wrap-message",
            &[("message", astrocore_loc::LocArg::from(briefing.to_owned()))],
        );
        let message = crate::chat::chat_message(
            world,
            crate::chat::ChatChannel::SERVER,
            briefing,
            &wrapped,
            None,
            false,
            color,
            None,
        );
        world.send_net_event(NetTarget::Session(session), &message);
    }
}

/// Брифинг телу антагониста (`SendBriefing(EntityUid, …)`).
pub fn send_briefing_to_entity(
    world: &mut World,
    entity: Entity,
    briefing: &str,
    color: Option<String>,
    sound: Option<&SoundSpecifier>,
) {
    let Some(user) = crate::mind::mind_of(world, entity)
        .and_then(|m| world.get::<Mind>(m))
        .and_then(|m| m.user_id)
    else {
        return;
    };
    let session = crate::mind::session_of_user(world, user);
    send_briefing(world, session, briefing, color, sound);
}

fn send_briefing_data(world: &mut World, session: Entity, data: Option<&BriefingData>) {
    let Some(data) = data else {
        return;
    };
    let text = data
        .text
        .as_deref()
        .map(|t| loc(world, t, &[]))
        .unwrap_or_default();
    send_briefing(
        world,
        Some(session),
        &text,
        data.color.clone(),
        data.sound.as_ref(),
    );
}

// Проверки (`AntagSelectionSystem.API.Assignment`).

/// Настройки антагонистов игрока, подходящие под фильтр (`GetValidAntagPreferences`).
pub fn valid_antag_preferences(
    world: &mut World,
    session: Entity,
    filter: Option<&[String]>,
) -> Vec<String> {
    let Some(user) = session_user(world, session) else {
        return Vec::new();
    };
    let profile = crate::game_ticker::player_profile(world, user);
    profile
        .antag_preferences
        .into_iter()
        .filter(|a| filter.is_none_or(|f| f.contains(a)))
        .collect()
}

/// Запрещён ли антагонист игроку (`IsAntagBanned`): запретов ролей пока нет.
pub fn is_antag_banned(_world: &World, _session: Entity, _def: &AntagSpecifier) -> bool {
    false
}

/// Подходит ли должность разума (`IsMindValid`).
fn is_mind_valid(world: &World, mind: Option<Entity>, def: &AntagSpecifier) -> bool {
    let Some(job) = roles::mind_try_get_job_id(world, mind) else {
        return true;
    };
    if def.job_blacklist.as_ref().is_some_and(|b| b.contains(&job)) {
        return false;
    }
    if def
        .job_whitelist
        .as_ref()
        .is_some_and(|w| !w.contains(&job))
    {
        return false;
    }
    true
}

/// Подходит ли сущность (`IsEntityValid`): списки, не призрак, гуманоид.
pub fn is_entity_valid(world: &World, entity: Option<Entity>, def: &AntagSpecifier) -> bool {
    let Some(entity) = entity else {
        return false;
    };
    if def
        .blacklist
        .as_ref()
        .is_some_and(|b| b.is_valid(world, entity))
        || def
            .whitelist
            .as_ref()
            .is_some_and(|w| !w.is_valid(world, entity))
    {
        return false;
    }
    if crate::arrivals::is_on_arrivals(world, entity) {
        return false;
    }
    if world.get::<Ghost>(entity).is_some() {
        return false;
    }
    if !def.allow_non_humans && world.get::<crate::body::HumanoidProfile>(entity).is_none() {
        return false;
    }
    true
}

fn is_session_entity_valid(world: &World, session: Entity, def: &AntagSpecifier) -> bool {
    is_mind_valid(world, session_mind(world, session), def)
        && is_entity_valid(world, session_attached(world, session), def)
}

/// Назначен ли антагонистом где-либо, кроме правила `ignored` (`IsAssignedAntag`).
pub fn is_assigned_antag_except(world: &mut World, session: Entity, ignored: Entity) -> bool {
    if roles::mind_is_antagonist(world, session_mind(world, session)) {
        return true;
    }
    all_rules(world)
        .into_iter()
        .filter(|r| *r != ignored)
        .any(|r| {
            world
                .get::<AntagSelection>(r)
                .is_some_and(|c| c.pre_selected.iter().any(|(_, s)| s.contains(&session)))
        })
}

/// Назначен ли исключительным антагонистом, кроме правила (`IsAssignedExclusiveAntag`).
pub fn is_assigned_exclusive_antag(world: &mut World, session: Entity, ignored: Entity) -> bool {
    // Как в SS14: передаётся тело, а не разум, поэтому проверка разума всегда ложна.
    if roles::mind_is_exclusive_antagonist(world, session_attached(world, session))
        && session_attached(world, session).is_some_and(|e| world.get::<Mind>(e).is_some())
    {
        return true;
    }
    for rule in all_rules(world).into_iter().filter(|r| *r != ignored) {
        let Some(comp) = selection(world, rule) else {
            continue;
        };
        for (proto, sessions) in &comp.pre_selected {
            let Some(def) = antag_specifier(world, proto) else {
                continue;
            };
            if sessions.contains(&session) && def.multi_antag_setting == AntagAcceptability::None {
                return true;
            }
        }
    }
    false
}

/// Предвыбран ли игрок описанием правила (`IsAssignedAntag(rule, antag, player)`).
pub fn is_assigned_antag_in(world: &World, rule: Entity, proto: &str, session: Entity) -> bool {
    world
        .get::<AntagSelection>(rule)
        .and_then(|c| c.pre_selected_set(proto).cloned())
        .is_some_and(|s| s.contains(&session))
}

/// Может ли игрок стать этим антагонистом (`IsSessionValid`).
pub fn is_session_valid(
    world: &mut World,
    session: Entity,
    rule: Entity,
    def: &AntagSpecifier,
) -> bool {
    if is_disconnected(world, session) || is_antag_banned(world, session, def) {
        return false;
    }
    match def.multi_antag_setting {
        AntagAcceptability::None => {
            if is_assigned_antag_except(world, session, rule) {
                return false;
            }
        }
        AntagAcceptability::NotExclusive => {
            if is_assigned_exclusive_antag(world, session, rule) {
                return false;
            }
        }
        AntagAcceptability::All => {}
    }
    match session_attached(world, session) {
        None => true,
        Some(e) if world.get::<Ghost>(e).is_some() => true,
        Some(_) => is_session_entity_valid(world, session, def),
    }
}

/// Может ли стать антагонистом (`CanBeAntag`).
pub fn can_be_antag(
    world: &mut World,
    session: Entity,
    rule: Entity,
    def: &AntagSpecifier,
    check_pref: bool,
) -> bool {
    if !is_session_valid(world, session, rule, def) {
        return false;
    }
    if is_assigned_antag_in(world, rule, &def.id, session) {
        return false;
    }
    if check_pref && valid_antag_preferences(world, session, Some(&def.pref_roles)).is_empty() {
        return false;
    }
    true
}

fn prefs_contain(prefs: &[String], roles: &[String]) -> bool {
    roles.iter().any(|r| prefs.contains(r))
}

// Выбор.

fn log_selection(world: &mut World, text: &str) {
    add_admin_log(
        world,
        LogType::AntagSelection,
        LogImpact::Medium,
        text,
        &[],
        &[],
    );
}

fn session_name(world: &World, session: Entity) -> String {
    world
        .get::<Session>(session)
        .map(|s| s.name.clone())
        .unwrap_or_default()
}

/// Предвыбрать игрока (`PreSelectSession`).
pub fn pre_select_session(world: &mut World, rule: Entity, proto: &str, session: Entity) {
    let added = with_selection(world, rule, |c| {
        match c.pre_selected.iter_mut().find(|(p, _)| p == proto) {
            Some((_, set)) if set.contains(&session) => false,
            Some((_, set)) => {
                set.push(session);
                true
            }
            None => {
                c.pre_selected.push((proto.to_owned(), vec![session]));
                true
            }
        }
    })
    .unwrap_or(false);
    if added {
        let text = format!(
            "Pre-selected {} as antagonist: {}, {proto}",
            session_name(world, session),
            world.entity_name(rule)
        );
        log_selection(world, &text);
    }
}

/// Снять предвыбор (`DeSelectSession`).
fn de_select_session(world: &mut World, rule: Entity, proto: &str, session: Entity) {
    let removed = with_selection(world, rule, |c| {
        match c.pre_selected.iter_mut().find(|(p, _)| p == proto) {
            Some((_, set)) => {
                let before = set.len();
                set.retain(|s| *s != session);
                Some(set.len() != before)
            }
            None => None,
        }
    })
    .flatten();
    match removed {
        None => eprintln!("снятие предвыбора: правило {proto} ничего не выбирало"),
        Some(false) => eprintln!("снятие предвыбора: игрок не был выбран"),
        Some(true) => {
            let text = format!(
                "De-selected {} as antagonist: {}, {proto}",
                session_name(world, session),
                world.entity_name(rule)
            );
            log_selection(world, &text);
        }
    }
}

/// Место появления от правила (`GetValidSpawnPosition`).
fn valid_spawn_position(
    world: &mut World,
    rule: Entity,
    def: &Arc<AntagSpecifier>,
    session: Option<Entity>,
) -> Option<MapCoordinates> {
    let mut event = AntagSelectLocation {
        rule,
        antag: def.clone(),
        session,
        coordinates: Vec::new(),
    };
    world.raise_and_broadcast(rule, &mut event);
    if event.coordinates.is_empty() {
        return None;
    }
    let index = crate::random::random(world).range(0, event.coordinates.len() as i32) as usize;
    Some(event.coordinates[index])
}

/// Новое тело от правила (`TrySpawnAntagonist`).
fn try_spawn_antagonist(
    world: &mut World,
    rule: Entity,
    def: &Arc<AntagSpecifier>,
    session: Option<Entity>,
    coords: MapCoordinates,
) -> Option<Entity> {
    let mut event = AntagSelectEntity {
        rule,
        antag: def.clone(),
        coords,
        session,
        entity: None,
    };
    world.raise_and_broadcast(rule, &mut event);
    event.entity
}

/// Сущность антагониста (`GetAntagEntity`): без места — своя; иначе новое тело или своё,
/// перенесённое туда.
fn antag_entity(
    world: &mut World,
    rule: Entity,
    def: &Arc<AntagSpecifier>,
    session: Entity,
) -> Option<Entity> {
    let Some(coords) = valid_spawn_position(world, rule, def, Some(session)) else {
        return session_attached(world, session);
    };
    if let Some(entity) = try_spawn_antagonist(world, rule, def, Some(session), coords) {
        return Some(entity);
    }
    let Some(uid) = session_attached(world, session) else {
        eprintln!("антагонист {}: нет сущности для игрока", def.id);
        return None;
    };
    if let Some(at) = world.snap_to_grid_or_map(coords) {
        let _ = world.set_coordinates(uid, at, None);
    }
    Some(uid)
}

/// Попытаться сделать антагонистом (`TryInitializeAntag`).
fn try_initialize_antag(
    world: &mut World,
    rule: Entity,
    def: &Arc<AntagSpecifier>,
    session: Entity,
) -> bool {
    let Some(entity) = antag_entity(world, rule, def, session) else {
        de_select_session(world, rule, &def.id, session);
        return false;
    };
    if !is_entity_valid(world, Some(entity), def) {
        if Some(entity) != session_attached(world, session) {
            world.queue_delete(entity);
        }
        de_select_session(world, rule, &def.id, session);
        return false;
    }
    initialize_antag(world, rule, def, entity, session);
    true
}

/// Убрать компоненты, названные узлами `- type: Имя` (`RemoveComponents`).
pub fn remove_components(world: &mut World, entity: Entity, components: &[DataNode]) {
    let ids: Vec<_> = world
        .get_resource::<ComponentRegistry>()
        .map(|registry| {
            components
                .iter()
                .filter_map(|node| node.get("type").and_then(DataNode::as_str))
                .filter_map(|name| registry.get(name).map(|info| info.id))
                .collect()
        })
        .unwrap_or_default();
    for id in ids {
        world.remove_comp_id(entity, id);
    }
}

/// Добавить компоненты из узлов `- type: Имя` (`AddComponents`, с заменой).
pub fn add_components(world: &mut World, entity: Entity, components: &[DataNode]) {
    for node in components {
        let Some(name) = text(node, "type") else {
            continue;
        };
        let Some(info) = world
            .get_resource::<ComponentRegistry>()
            .and_then(|r| r.get(&name))
            .cloned()
        else {
            eprintln!("антагонист: неизвестный компонент {name}");
            continue;
        };
        let mut fields = node.as_map().cloned().unwrap_or_default();
        fields.0.retain(|(k, _)| k != "type");
        match info.parse(&DataNode::map(fields)) {
            Ok(parsed) => {
                if let Ok(mut target) = world.get_entity_mut(entity) {
                    target.remove_by_id(info.id);
                }
                parsed.component.insert_clone(world, entity);
                world.notify_comp_added(entity, info.id);
            }
            Err(error) => eprintln!("антагонист: компонент {name}: {error}"),
        }
    }
}

/// Снаряжение антагониста (`LoadoutSystem.Equip`).
fn equip(world: &mut World, entity: Entity, gear: &[String], loadouts: &[String]) {
    if !gear.is_empty() {
        let index = crate::random::random(world).range(0, gear.len() as i32) as usize;
        let parsed = world
            .get_resource::<Prototypes>()
            .and_then(|p| crate::station_spawning::starting_gear(p, &gear[index]));
        if let Some(parsed) = parsed {
            crate::station_spawning::equip_gear(world, entity, &parsed);
        }
    }
    if loadouts.is_empty() {
        return;
    }
    let index = crate::random::random(world).range(0, loadouts.len() as i32) as usize;
    let id = loadouts[index].clone();
    // Профиль по умолчанию для вида тела (`GetProfile`).
    let profile = match world.get::<crate::body::HumanoidProfile>(entity) {
        Some(p) => crate::profiles::HumanoidCharacterProfile {
            species: p.species.clone(),
            sex: p.sex,
            ..crate::profiles::HumanoidCharacterProfile::default()
        },
        None => crate::profiles::random_profile(world, &BTreeSet::new()),
    };
    let Some(prototypes) = world.get_resource::<Prototypes>() else {
        return;
    };
    let Some(role) = crate::station_spawning::role_loadout(prototypes, &id) else {
        return;
    };
    let mut loadout = crate::profiles::RoleLoadout {
        role: id.clone(),
        entity_name: None,
        selected: Default::default(),
    };
    crate::station_spawning::set_default_loadout(prototypes, &mut loadout, &profile);
    crate::station_spawning::equip_role_loadout(world, entity, &loadout, &role);
}

/// Сделать антагонистом (`InitializeAntag`).
fn initialize_antag(
    world: &mut World,
    rule: Entity,
    def: &Arc<AntagSpecifier>,
    entity: Entity,
    session: Entity,
) {
    add_components(world, entity, &def.components);
    let gear: Vec<String> = def.starting_gear.iter().cloned().collect();
    equip(world, entity, &gear, &def.role_loadout);
    let mind = match session_mind(world, session) {
        Some(m) if world.get::<Mind>(m).and_then(|s| s.owned_entity) == Some(entity) => m,
        _ => {
            let name = world.entity_name(entity);
            crate::mind::create_mind(world, session_user(world, session), Some(&name))
        }
    };
    crate::mind::transfer_to(world, mind, Some(entity), true, true);
    roles::mind_add_roles(world, mind, &def.mind_roles, true);
    assign_mind(world, rule, &def.id, mind, entity);
    let text = format!(
        "Assigned {}, mind {mind:?} as antagonist: {}",
        world.entity_name(entity),
        world.entity_name(rule)
    );
    log_selection(world, &text);
    send_briefing_data(world, session, def.briefing.as_ref());
    world.raise_and_broadcast(
        rule,
        &mut AfterAntagEntitySelected {
            session: Some(session),
            entity,
            rule,
            def: def.clone(),
        },
    );
}

/// Запомнить разум антагониста (`AssignMind`).
fn assign_mind(world: &mut World, rule: Entity, proto: &str, mind: Entity, entity: Entity) {
    let name = world.entity_name(entity);
    with_selection(world, rule, |c| {
        match c.assigned_minds.iter_mut().find(|(p, _)| p == proto) {
            Some((_, minds)) => {
                if !minds.contains(&(mind, name.clone())) {
                    minds.push((mind, name));
                }
            }
            None => c
                .assigned_minds
                .push((proto.to_owned(), vec![(mind, name)])),
        }
    });
}

fn pick_and_take(world: &mut World, pool: &mut Vec<Entity>) -> Option<Entity> {
    if pool.is_empty() {
        return None;
    }
    let index = crate::random::random(world).range(0, pool.len() as i32) as usize;
    Some(pool.remove(index))
}

/// Подходит ли игрок месту (общие проверки `PreAssignAntag` и `AssignAntag`).
fn eligible(world: &mut World, session: Entity, prefs: &[String], antag: &AntagRule) -> bool {
    antag.def.pick_player
        && prefs_contain(prefs, &antag.def.pref_roles)
        && can_be_antag(world, session, antag.rule, &antag.def, false)
}

/// Занять место: убрать обменом с последним, когда кончились (`RemoveSwap`).
fn take_slot(antags: &mut Vec<AntagRule>, i: usize) {
    antags[i].count -= 1;
    if antags[i].count == 0 {
        antags.swap_remove(i);
    }
}

/// Предвыбор до появления (`PreAssignAntag`); `true` — игрок уже антагонист.
fn pre_assign_antag(world: &mut World, session: Entity, antags: &mut Vec<AntagRule>) -> bool {
    let prefs = valid_antag_preferences(world, session, None);
    if prefs.is_empty() {
        return false;
    }
    for i in (0..antags.len()).rev() {
        let antag = antags[i].clone();
        if !eligible(world, session, &prefs, &antag) {
            continue;
        }
        pre_select_session(world, antag.rule, &antag.def.id, session);
        take_slot(antags, i);
        if !antag.active {
            return false;
        }
        if let Some(entity) = antag_entity(world, antag.rule, &antag.def, session) {
            initialize_antag(world, antag.rule, &antag.def, entity, session);
            return true;
        }
        // Сущности ещё нет — после появления игрока.
        world.resource_mut::<SelectionState>().delayed.push((
            antag.rule,
            antag.def.clone(),
            session,
        ));
        return false;
    }
    false
}

/// Назначить сразу (`AssignAntag`): и после раздачи должностей, и для одного правила.
fn assign_antag(world: &mut World, session: Entity, antags: &mut Vec<AntagRule>) -> bool {
    let prefs = valid_antag_preferences(world, session, None);
    if prefs.is_empty() {
        return false;
    }
    for i in (0..antags.len()).rev() {
        let antag = antags[i].clone();
        if !eligible(world, session, &prefs, &antag) {
            continue;
        }
        let Some(entity) = antag_entity(world, antag.rule, &antag.def, session) else {
            continue;
        };
        pre_select_session(world, antag.rule, &antag.def.id, session);
        initialize_antag(world, antag.rule, &antag.def, entity, session);
        take_slot(antags, i);
        return true;
    }
    false
}

/// Места правила по описаниям (`GetAntags` как `AntagRule`).
fn rule_slots(world: &World, rule: Entity, player_count: i32, active: bool) -> Vec<AntagRule> {
    get_antags(world, rule, player_count)
        .into_iter()
        .map(|(def, count)| AntagRule {
            rule,
            def,
            active,
            count,
        })
        .collect()
}

/// Выбрать антагонистов правила из игроков (`AssignAntags`).
fn assign_antags(world: &mut World, rule: Entity, players: Vec<Entity>) {
    let mut antags = rule_slots(world, rule, players.len() as i32, true);
    let mut pool = players;
    while let Some(session) = pick_and_take(world, &mut pool) {
        assign_antag(world, session, &mut antags);
        if antags.is_empty() {
            break;
        }
    }
    spawn_ghost_roles_rules(world, &antags);
    with_selection(world, rule, |c| c.pre_selections_complete = true);
}

/// Назначить предвыбранных при запуске правила (`AssignPreSelectedSessions`).
fn assign_pre_selected_sessions(world: &mut World, rule: Entity) {
    let pre_selected = selection(world, rule)
        .map(|c| c.pre_selected)
        .unwrap_or_default();
    for (proto, sessions) in pre_selected {
        let Some(def) = antag_specifier(world, &proto) else {
            continue;
        };
        for session in sessions {
            let text = format!(
                "Start trying to make {} become the antagonist: {}, {proto}",
                session_name(world, session),
                world.entity_name(rule)
            );
            log_selection(world, &text);
            if !is_session_valid(world, session, rule, &def) {
                de_select_session(world, rule, &proto, session);
                spawn_ghost_role(world, rule, &def);
                continue;
            }
            try_initialize_antag(world, rule, &def, session);
        }
    }
    with_selection(world, rule, |c| c.assignment_handled = true);
}

// Роли призраков (`SpawnGhostRoles`).

/// Спавнер роли призрака для места (`SpawnGhostRole`).
pub fn spawn_ghost_role(world: &mut World, rule: Entity, def: &Arc<AntagSpecifier>) {
    let Some(prototype) = def.spawner_prototype.clone() else {
        return;
    };
    let Some(coords) = valid_spawn_position(world, rule, def, None) else {
        eprintln!("антагонист {}: нет места для спавнера", def.id);
        return;
    };
    let Some(at) = world.snap_to_grid_or_map(coords) else {
        return;
    };
    let Ok(spawner) = world.spawn_attached(&prototype, at) else {
        return;
    };
    match world.get_mut::<GhostRoleAntagSpawner>(spawner) {
        Some(mut comp) => {
            comp.rule = Some(rule);
            comp.definition = Some(def.id.clone());
        }
        None => {
            eprintln!("спавнер {prototype} без GhostRoleAntagSpawner");
            let text = format!(
                "Antag spawner {spawner:?} in game rule {} failed due to not having GhostRoleAntagSpawnerComponent.",
                world.entity_name(rule)
            );
            log_selection(world, &text);
            world.delete_entity(spawner);
        }
    }
}

fn spawn_ghost_roles_rules(world: &mut World, rules: &[AntagRule]) {
    for rule in rules {
        for _ in 0..rule.count {
            spawn_ghost_role(world, rule.rule, &rule.def);
        }
    }
}

/// Спавнеры ролей призраков на всех антагонистов правила (`SpawnGhostRoles(rule, players)`).
pub fn spawn_ghost_roles(world: &mut World, rule: Entity, player_count: i32) {
    let antags = rule_slots(world, rule, player_count, true);
    spawn_ghost_roles_rules(world, &antags);
}

// Назначение извне (`TryMakeAntag` и др.).

/// Сделать игрока антагонистом правила (`TryMakeAntag`).
pub fn try_make_antag(
    world: &mut World,
    rule: Entity,
    proto: &str,
    session: Entity,
    check_pref: bool,
) -> bool {
    let Some(def) = antag_specifier(world, proto) else {
        return false;
    };
    let text = format!(
        "Start trying to make {} become the antagonist: {}, {proto}",
        session_name(world, session),
        world.entity_name(rule)
    );
    log_selection(world, &text);
    if !can_be_antag(world, session, rule, &def, check_pref) {
        return false;
    }
    pre_select_session(world, rule, proto, session);
    try_initialize_antag(world, rule, &def, session)
}

/// Первое незанятое место правила (`TryAssignNextAvailableAntag`).
pub fn try_assign_next_available_antag(
    world: &mut World,
    rule: Entity,
    session: Entity,
    players: i32,
) -> bool {
    let selectors = selection(world, rule)
        .map(|c| c.selectors())
        .unwrap_or_default();
    for selector in selectors {
        if antag_specifier(world, &selector.proto).is_none() {
            continue;
        }
        if all_antags_assigned(world, rule, &selector.proto, players) {
            continue;
        }
        if try_make_antag(world, rule, &selector.proto, session, true) {
            return true;
        }
    }
    false
}

/// Антагонист при позднем входе (`TryMakeLateJoinAntag`).
pub fn try_make_late_join_antag(world: &mut World, session: Entity) -> bool {
    if !crate::random::random(world).prob(LATE_JOIN_RANDOM_CHANCE) {
        return false;
    }
    let mut rules: Vec<Entity> = all_rules(world)
        .into_iter()
        .filter(|r| {
            is_active(world, *r)
                && world.get::<AntagSelection>(*r).is_some_and(|c| {
                    c.selection_time != AntagSelectionTime::Never && c.late_join_additional
                })
        })
        .collect();
    crate::random::random(world).shuffle(&mut rules);
    let players = active_player_count(world);
    rules
        .into_iter()
        .any(|rule| try_assign_next_available_antag(world, rule, session, players))
}

/// Ограничения должностей предвыбранных (`GetAntagJobs`): пользователь → (белый, чёрный).
pub fn antag_jobs(world: &mut World) -> crate::stations::AntagJobs {
    let mut result = crate::stations::AntagJobs::new();
    for rule in all_rules(world) {
        let Some(comp) = selection(world, rule) else {
            continue;
        };
        for selector in comp.selectors() {
            let Some(set) = comp.pre_selected_set(&selector.proto) else {
                continue;
            };
            let Some(def) = antag_specifier(world, &selector.proto) else {
                continue;
            };
            if def.job_blacklist.is_none() && def.job_whitelist.is_none() {
                continue;
            }
            for session in set {
                let Some(user) = session_user(world, *session) else {
                    continue;
                };
                let entry = result.entry(user).or_insert((None, None));
                if let Some(w) = &def.job_whitelist {
                    entry
                        .0
                        .get_or_insert_with(BTreeSet::new)
                        .extend(w.iter().cloned());
                }
                if let Some(b) = &def.job_blacklist {
                    entry
                        .1
                        .get_or_insert_with(BTreeSet::new)
                        .extend(b.iter().cloned());
                }
            }
        }
    }
    result
}

/// Компоненты описания на сущность (`AssignAntagComponents`).
pub fn assign_antag_components(world: &mut World, entity: Entity, proto: &str) {
    if let Some(def) = antag_specifier(world, proto) {
        add_components(world, entity, &def.components);
    }
}

// События раунда.

/// Правило запущено (`Started`).
fn on_rule_started(world: &mut World, rule: Entity) {
    if crate::game_ticker::run_level(world) != GameRunLevel::InRound {
        return;
    }
    let Some(comp) = selection(world, rule) else {
        return;
    };
    if comp.assignment_handled {
        return;
    }
    if comp.pre_selections_complete {
        assign_pre_selected_sessions(world, rule);
        return;
    }
    let players = active_players(world);
    if comp.selection_time == AntagSelectionTime::RuleStarted {
        assign_antags(world, rule, players);
    } else {
        spawn_ghost_roles(world, rule, players.len() as i32);
    }
}

/// Перед раздачей должностей (`OnPlayerSpawning`).
fn on_player_spawning(world: &mut World, event: &mut RulePlayerSpawning) {
    let mut pre_spawn: Vec<AntagRule> = Vec::new();
    let mut post_spawn: Vec<AntagRule> = Vec::new();
    let count = event.players.len() as i32;
    for rule in all_rules(world) {
        let active = is_active(world, rule);
        let Some(comp) = selection(world, rule) else {
            continue;
        };
        let rules = rule_slots(world, rule, count, active);
        match comp.selection_time {
            AntagSelectionTime::PrePlayerSpawn => pre_spawn.extend(rules),
            AntagSelectionTime::JobsAssigned => post_spawn.extend(rules),
            AntagSelectionTime::RuleStarted => {
                if active {
                    post_spawn.extend(rules);
                }
            }
            AntagSelectionTime::Never => spawn_ghost_roles(world, rule, count),
        }
        with_selection(world, rule, |c| c.pre_selections_complete = true);
    }
    let mut pool = event.players.clone();
    while let Some(session) = pick_and_take(world, &mut pool) {
        if !pre_assign_antag(world, session, &mut pre_spawn) {
            continue;
        }
        event.players.retain(|p| *p != session);
        crate::game_ticker::player_join_game(world, session);
    }
    spawn_ghost_roles_rules(world, &pre_spawn);
    world.resource_mut::<SelectionState>().post_spawn = Some(post_spawn);
}

/// После раздачи должностей (`OnJobsAssigned`).
fn on_jobs_assigned(world: &mut World, event: &mut RulePlayerJobsAssigned) {
    let Some(mut post_spawn) = world.resource_mut::<SelectionState>().post_spawn.take() else {
        eprintln!("выбор антагонистов: должности розданы без подготовки");
        return;
    };
    let mut pool = event.players.clone();
    while let Some(session) = pick_and_take(world, &mut pool) {
        assign_antag(world, session, &mut post_spawn);
    }
    spawn_ghost_roles_rules(world, &post_spawn);
    let delayed = std::mem::take(&mut world.resource_mut::<SelectionState>().delayed);
    for (rule, def, session) in delayed {
        if !try_initialize_antag(world, rule, &def, session) {
            eprintln!(
                "правило {rule:?} не смогло сделать {} антагонистом {}",
                session_name(world, session),
                def.id
            );
        }
    }
}

/// Игроку не досталось должности: снять предвыбор (`OnJobNotAssigned`).
fn on_no_jobs(world: &mut World, event: &mut NoJobsAvailableSpawning) {
    let rules: Vec<Entity> = world
        .query_filtered::<Entity, (
            bevy_ecs::query::With<DelayedStartRule>,
            bevy_ecs::query::With<AntagSelection>,
            bevy_ecs::query::With<GameRule>,
        )>()
        .iter(world)
        .collect();
    for rule in rules {
        let Some(comp) = selection(world, rule) else {
            continue;
        };
        if comp.selection_time == AntagSelectionTime::RuleStarted || !comp.remove_upon_failed_spawn
        {
            continue;
        }
        let player = event.player;
        with_selection(world, rule, |c| {
            for selector in c.selectors() {
                let Some((_, set)) = c
                    .pre_selected
                    .iter_mut()
                    .find(|(p, _)| *p == selector.proto)
                else {
                    break;
                };
                set.retain(|s| *s != player);
            }
        });
    }
}

/// Игрок занимает спавнер роли призрака антагониста (`OnTakeGhostRole`).
fn on_take_ghost_role(
    world: &mut World,
    spawner: Entity,
    event: &mut crate::ghost_roles::TakeGhostRole,
) {
    if event.took_role {
        return;
    }
    let Some(comp) = world.get::<GhostRoleAntagSpawner>(spawner).cloned() else {
        return;
    };
    let (Some(rule), Some(proto)) = (comp.rule, comp.definition) else {
        return;
    };
    let Some(def) = antag_specifier(world, &proto) else {
        return;
    };
    if world.get::<AntagSelection>(rule).is_none() {
        return;
    }
    if is_antag_banned(world, event.player, &def) {
        return;
    }
    let Some(coords) = world.map_coordinates(spawner) else {
        return;
    };
    let Some(entity) = try_spawn_antagonist(world, rule, &def, Some(event.player), coords) else {
        eprintln!("правило {rule:?} не создало сущность антагониста {proto}");
        return;
    };
    pre_select_session(world, rule, &proto, event.player);
    initialize_antag(world, rule, &def, entity, event.player);
    event.took_role = true;
    crate::ghost_roles::unregister_ghost_role(world, spawner);
}

fn session_of_selected(world: &World, session: Option<Entity>) -> Option<Entity> {
    session_mind(world, session?)
}

fn install_objectives(world: &mut World) {
    world.subscribe::<AntagObjectives, AfterAntagEntitySelected>(|world, rule, event| {
        let Some(mind) = session_of_selected(world, event.session) else {
            eprintln!("антагонист {:?} без разума", event.entity);
            return;
        };
        let objectives = world
            .get::<AntagObjectives>(rule)
            .map(|o| o.objectives.clone())
            .unwrap_or_default();
        for id in objectives {
            crate::objectives::try_add_objective(world, mind, &id);
        }
    });
    world.subscribe::<AntagRandomObjectives, AfterAntagEntitySelected>(|world, rule, event| {
        let Some(mind) = session_of_selected(world, event.session) else {
            eprintln!("антагонист {:?} без разума", event.entity);
            return;
        };
        let Some(comp) = world.get::<AntagRandomObjectives>(rule).cloned() else {
            return;
        };
        let mut difficulty = 0.0;
        for set in &comp.sets {
            if !crate::random::random(world).prob(set.prob) {
                continue;
            }
            let mut pick = 0;
            while pick < set.max_picks && comp.max_difficulty > difficulty {
                pick += 1;
                let remaining = comp.max_difficulty - difficulty;
                let Some(objective) = get_random_objective(world, mind, &set.groups, remaining)
                else {
                    continue;
                };
                add_objective(world, mind, objective);
                difficulty += world
                    .get::<crate::objectives::Objective>(objective)
                    .map_or(0.0, |o| o.difficulty);
            }
        }
    });
    world.subscribe::<AntagSelection, ObjectivesTextGetInfo>(|world, rule, event| {
        let Some(name) = world
            .get::<AntagSelection>(rule)
            .and_then(|c| c.agent_name.clone())
        else {
            return;
        };
        event.minds = antag_identities(world, rule);
        event.agent_name = loc(world, &name, &[]);
    });
}

fn install_spawners(world: &mut World) {
    world.subscribe::<AntagSpawner, AntagSelectEntity>(|world, rule, event| {
        let Some(prototype) = world.get::<AntagSpawner>(rule).map(|s| s.prototype.clone()) else {
            return;
        };
        let Some(at) = world.snap_to_grid_or_map(event.coords) else {
            return;
        };
        event.entity = world.spawn_attached(&prototype, at).ok();
    });
    world.subscribe::<AntagMultipleRoleSpawner, AntagSelectEntity>(|world, rule, event| {
        let Some(mut comp) = world.get::<AntagMultipleRoleSpawner>(rule).cloned() else {
            return;
        };
        let Some(list) = comp.antag_role_to_prototypes.get_mut(&event.antag.id) else {
            return;
        };
        if list.is_empty() {
            return;
        }
        let index = crate::random::random(world).range(0, list.len() as i32) as usize;
        let prototype = if comp.pick_and_take {
            list.remove(index)
        } else {
            list[index].clone()
        };
        if comp.pick_and_take
            && let Some(mut stored) = world.get_mut::<AntagMultipleRoleSpawner>(rule)
        {
            stored.antag_role_to_prototypes = comp.antag_role_to_prototypes.clone();
        }
        let Some(at) = world.snap_to_grid_or_map(event.coords) else {
            return;
        };
        event.entity = world.spawn_attached(&prototype, at).ok();
    });
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<AntagSelection>();
    world.register_data_component::<GhostRoleAntagSpawner>();
    world.register_data_component::<AntagImmune>();
    world.register_data_component::<AntagObjectives>();
    world.register_data_component::<AntagRandomObjectives>();
    world.register_data_component::<AntagSpawner>();
    world.register_data_component::<AntagMultipleRoleSpawner>();
    if !side.is_server() {
        return;
    }
    world.init_resource::<SelectionState>();
    world.subscribe_broadcast::<GameRuleEvent>(|world, event| {
        if let GameRuleEvent::Started(rule) = *event
            && world.get::<AntagSelection>(rule).is_some()
        {
            on_rule_started(world, rule);
        }
    });
    world.subscribe_broadcast::<RulePlayerSpawning>(on_player_spawning);
    world.subscribe_broadcast::<RulePlayerJobsAssigned>(on_jobs_assigned);
    world.subscribe_broadcast::<PlayerSpawnComplete>(|world, event| {
        if event.late_join {
            try_make_late_join_antag(world, event.session);
        }
    });
    world.subscribe_broadcast::<NoJobsAvailableSpawning>(on_no_jobs);
    world.subscribe::<GhostRoleAntagSpawner, crate::ghost_roles::TakeGhostRole>(on_take_ghost_role);
    install_objectives(world);
    install_spawners(world);
}

#[cfg(test)]
mod tests;
