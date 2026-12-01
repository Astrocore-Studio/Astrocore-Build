//! Объявление войны: декларатор открывается только с доступом; нажатие спрашивает правила
//! (оперативников не меньше четырёх, шаттл не улетал, время не вышло): первое нажатие
//! делает войну возможной, второе — объявляет её всем с текстом из окна и звуком. После
//! объявления шаттл оперативников ждёт, а аплинки на аванпосте получают телекристаллы.
//! Образец — `WarDeclaratorSystem`, `WarDeclaratorComponent`, `WarDeclaratorEvents`,
//! `ServerNukeopsRuleSystem.OnWarDeclared`, `GetWarCondition`, `DistributeExtraTc`
//! SS14 @ 2f4a2aad.
//!
//! Как в SS14: время вышло — проверяется уже после правил, поэтому объявленная в тот же
//! миг война остаётся объявленной в правиле; закрытое окно хранит прошлый ответ.
//! Отличие: попытка открыть без доступа всегда пишет сообщение (у нас нет «тихих»
//! попыток открыть окно).

use astrocore_audio::SoundSpecifier;
use astrocore_console::ConfigWorldExt;
use astrocore_ecs::{EventWorldExt, MapInit, RegistryWorldExt};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::Transform;
use astrocore_ui::{BoundUiMessage, UiWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use super::components::NukeopsRule;
use super::rule::{active_rules, get_outpost, now};
use crate::activatable_ui::ActivatableUiOpenAttempt;
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::examine::loc;
use crate::popups::{PopupType, PopupWorldExt};
use crate::roles::NukeopsRole;
use crate::rule_grids::RuleGrids;
use crate::tag::TagWorldExt;

/// Окно декларатора (`WarDeclaratorUiKey.Key`).
pub const WAR_DECLARATOR_UI_KEY: &str = "enum.WarDeclaratorUiKey.Key";
/// Вид окна на клиенте.
pub const WAR_DECLARATOR_UI_KIND: &str = "WarDeclaratorBoundUserInterface";
/// Аплинки оперативников (`NukeOpsUplinkTagPrototype`).
const NUKEOPS_UPLINK_TAG: &str = "NukeOpsUplink";

/// Можно ли объявить войну (`WarConditionStatus`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WarConditionStatus {
    WarReady,
    YesWar,
    NoWarUnknown,
    NoWarTimeout,
    NoWarSmallCrew,
    NoWarShuttleDeparted,
}

fn yes() -> bool {
    true
}
fn red() -> String {
    "#FF0000".into()
}
fn war_sound() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Announcements/war.ogg")
}
fn sender_title() -> String {
    "comms-console-announcement-title-nukie".into()
}
fn declaration_delay() -> f32 {
    6.0
}

/// Декларатор войны (`WarDeclaratorComponent`). Времена — секунды по часам сервера.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WarDeclarator {
    #[serde(default)]
    pub message: String,
    #[serde(default = "yes")]
    pub allow_editing_message: bool,
    #[serde(default = "red")]
    pub color: String,
    #[serde(default = "war_sound")]
    pub sound: SoundSpecifier,
    #[serde(default = "sender_title")]
    pub sender_title: String,
    /// Минуты после появления, пока войну можно объявить.
    #[serde(default = "declaration_delay")]
    pub war_declaration_delay: f32,
    #[serde(default)]
    pub disable_at: f64,
    #[serde(default)]
    pub shuttle_disabled_time: f64,
    #[serde(default)]
    pub current_status: Option<WarConditionStatus>,
}

/// Состояние окна (`WarDeclaratorBoundUserInterfaceState`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WarDeclaratorUiState {
    pub status: Option<WarConditionStatus>,
    pub end_time: f64,
    pub shuttle_disabled_time: f64,
}

/// Объявить войну с текстом (`WarDeclaratorActivateMessage`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WarDeclaratorActivate(pub String);

/// Попытка объявить войну (`WarDeclaredEvent`). Широковещательно; правила меняют ответ.
#[derive(Debug, Clone)]
pub struct WarDeclared {
    pub status: Option<WarConditionStatus>,
    pub declarator: Entity,
}

fn update_ui(world: &mut World, declarator: Entity, status: Option<WarConditionStatus>) {
    let Some(comp) = world.get::<WarDeclarator>(declarator) else {
        return;
    };
    let state = WarDeclaratorUiState {
        status,
        end_time: comp.disable_at,
        shuttle_disabled_time: comp.shuttle_disabled_time,
    };
    world.set_ui_state(declarator, WAR_DECLARATOR_UI_KEY, &state);
}

fn on_map_init(world: &mut World, declarator: Entity) {
    let message = loc(world, "war-declarator-default-message", &[]);
    let time = now(world);
    if let Some(mut comp) = world.get_mut::<WarDeclarator>(declarator) {
        comp.message = message;
        comp.disable_at = time + f64::from(comp.war_declaration_delay) * 60.0;
    }
}

/// Открыть можно только с доступом (`OnAttemptOpenUI`).
fn on_attempt_open(world: &mut World, declarator: Entity, event: &mut ActivatableUiOpenAttempt) {
    if !crate::access::is_allowed(world, event.user, declarator) {
        let text = loc(world, "war-declarator-not-working", &[]);
        world.popup_entity(&text, declarator, PopupType::Small);
        event.cancelled = true;
        return;
    }
    let status = world
        .get::<WarDeclarator>(declarator)
        .and_then(|c| c.current_status);
    update_ui(world, declarator, status);
}

/// Нажата кнопка войны (`OnActivated`).
pub(super) fn on_activated(world: &mut World, declarator: Entity, actor: Entity, text: &str) {
    let Some(comp) = world.get::<WarDeclarator>(declarator).cloned() else {
        return;
    };
    let mut event = WarDeclared {
        status: comp.current_status,
        declarator,
    };
    world.raise_broadcast(&mut event);
    if comp.disable_at < now(world) {
        event.status = Some(WarConditionStatus::NoWarTimeout);
    }
    let max = world
        .cvar(&crate::chat::CHAT_MAX_ANNOUNCEMENT_LENGTH)
        .max(0) as usize;
    let message = crate::chat::sanitize_announcement(text, max, 2);
    let comp = {
        let Some(mut stored) = world.get_mut::<WarDeclarator>(declarator) else {
            return;
        };
        stored.current_status = event.status;
        if stored.allow_editing_message && !message.is_empty() {
            stored.message = message;
        }
        stored.clone()
    };
    if event.status == Some(WarConditionStatus::WarReady) {
        let title = loc(world, &comp.sender_title, &[]);
        crate::chat::announce_global(
            world,
            &comp.message,
            &crate::chat::Announcement {
                sender: Some(&title),
                play_sound: true,
                sound: Some(comp.sound.clone()),
                color: Some(comp.color.clone()),
                ..Default::default()
            },
        );
        let log = format!(
            "{} has declared war with this text: {}",
            world.entity_name(actor),
            comp.message
        );
        add_admin_log(world, LogType::Chat, LogImpact::Low, &log, &[], &[]);
    }
    update_ui(world, declarator, event.status);
}

/// Можно ли объявить войну правилом (`GetWarCondition`).
pub fn war_condition(
    world: &mut World,
    rule: &NukeopsRule,
    old_status: Option<WarConditionStatus>,
) -> WarConditionStatus {
    if !rule.can_enable_war_ops {
        return WarConditionStatus::NoWarUnknown;
    }
    let operatives = world
        .query_filtered::<Entity, bevy_ecs::query::With<NukeopsRole>>()
        .iter(world)
        .count();
    if operatives < rule.war_declaration_min_ops {
        return WarConditionStatus::NoWarSmallCrew;
    }
    if rule.left_outpost {
        return WarConditionStatus::NoWarShuttleDeparted;
    }
    if old_status == Some(WarConditionStatus::YesWar) {
        return WarConditionStatus::WarReady;
    }
    WarConditionStatus::YesWar
}

/// Телекристаллы аплинкам оперативников на аванпосте (`DistributeExtraTc`).
fn distribute_extra_tc(world: &mut World, rule: Entity) {
    let Some(amount) = world
        .get::<NukeopsRule>(rule)
        .map(|c| c.war_tc_amount_per_nukie)
    else {
        return;
    };
    let mut stores: Vec<Entity> = world
        .query_filtered::<Entity, bevy_ecs::query::With<crate::store::components::Store>>()
        .iter(world)
        .collect();
    stores.sort();
    for store in stores {
        if !world.has_tag(store, NUKEOPS_UPLINK_TAG) {
            continue;
        }
        let Some(outpost) = get_outpost(world, rule) else {
            continue;
        };
        let map_of = |e: Entity| world.get::<Transform>(e).and_then(Transform::map);
        // Только на своём аванпосте.
        if map_of(store) != map_of(outpost) {
            continue;
        }
        let currency = [(
            crate::uplink::system::TELECRYSTAL.to_owned(),
            crate::fixed_point::FixedPoint2::new(amount),
        )]
        .into_iter()
        .collect();
        crate::store::balance::try_add_currency(world, &currency, store);
        let name = world.entity_arg(store);
        let text = loc(
            world,
            "store-currency-war-boost-given",
            &[("target", LocArg::Entity(name))],
        );
        world.popup_entity(&text, store, PopupType::Small);
    }
}

/// Правила отвечают на попытку войны (`OnWarDeclared`).
fn on_war_declared(world: &mut World, event: &mut WarDeclared) {
    let declarator_map = world
        .get::<Transform>(event.declarator)
        .and_then(Transform::map);
    for rule in active_rules(world) {
        let Some(comp) = world.get::<NukeopsRule>(rule).cloned() else {
            continue;
        };
        if comp.war_declared_time.is_some() {
            continue;
        }
        if let Some(grids) = world.get::<RuleGrids>(rule) {
            let rule_map = grids
                .map
                .and_then(|id| astrocore_map::MapWorldExt::map_entity(world, id));
            if declarator_map != rule_map {
                continue;
            }
        }
        let status = war_condition(world, &comp, event.status);
        event.status = Some(status);
        if status != WarConditionStatus::WarReady {
            continue;
        }
        let time = now(world);
        if let Some(mut c) = world.get_mut::<NukeopsRule>(rule) {
            c.war_declared_time = Some(time);
        }
        let arrive = comp.war_nukie_arrive_delay + time;
        if let Some(mut declarator) = world.get_mut::<WarDeclarator>(event.declarator) {
            declarator.shuttle_disabled_time = arrive;
        }
        distribute_extra_tc(world, rule);
    }
}

pub(super) fn install(world: &mut World, side: crate::Side) {
    world.register_data_component::<WarDeclarator>();
    if !side.is_server() {
        return;
    }
    world.register_ui_message::<WarDeclaratorActivate>();
    world.subscribe::<WarDeclarator, MapInit>(|world, declarator, _| {
        on_map_init(world, declarator);
    });
    world.subscribe::<WarDeclarator, ActivatableUiOpenAttempt>(on_attempt_open);
    world.subscribe::<WarDeclarator, BoundUiMessage<WarDeclaratorActivate>>(
        |world, declarator, event| {
            let actor = event.actor;
            let text = event.message.0.clone();
            on_activated(world, declarator, actor, &text);
        },
    );
    world.subscribe_broadcast::<WarDeclared>(on_war_declared);
}
