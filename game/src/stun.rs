//! Оглушение и сбивание с ног. Оглушение — статус-эффект `StatusEffectStunned`: на его время
//! у цели компонент `Stunned`, и она не ходит, не берёт, не бросает, не бьёт, не надевает
//! сама. Сбитый с ног (`KnockedDown`) лежит до срока и встаёт сам: ползающий (`Crawler`) —
//! за 2 с с прерыванием уроном, остальные — сразу, как смогут двигаться; места нет —
//! остаётся лежать. Встать рывком (значок «сбит с ног», клавиша ползания, правый щелчок по
//! себе в бою) стоит 10 выносливости. «Паралич» — оглушение и падение вместе. Образец —
//! `SharedStunSystem`, `SharedStunSystem.Knockdown`, `SharedStunSystem.Visualizer`,
//! компоненты и события `Content.Shared/Stunnable` SS14 @ 2f4a2aad.
//!
//! Трение сбитого и лежащего — в множителях движения (`RefreshFrictionModifiers`). Нет пока:
//! вставания без гравитации по её смене (`WeightlessnessChanged`),
//! пристёгивания (`BuckleAttempt`), сна (`SleepStateChanged`).

use std::time::Duration;

use astrocore_console::ConfigWorldExt;
use astrocore_ecs::{EventWorldExt, GameTime, GameWorldExt, RegistryWorldExt, Update};
use astrocore_input::{BoundKeyState, InputWorldExt};
use astrocore_math::Box2;
use astrocore_net::{AppearanceWorldExt, NetEvent, NetEventWorldExt, NetRegistryWorldExt};
use astrocore_physics::{Fixtures, StartCollide};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::action_blocker::{
    ActionBlockerWorldExt, AttackAttempt, DropAttempt, InteractionAttempt, PickupAttempt,
    ThrowAttempt, UpdateCanMove, UseAttempt, update_can_move,
};
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::damage::{DamageChanged, Rejuvenate};
use crate::do_after::{DoAfterArgs, DoAfterDone, DoAfterId, DoAfterStart, DoAfterWorldExt};
use crate::entity_effects::{EffectKind, EffectsWorldExt, flag};
use crate::examine::loc;
use crate::inventory::{EquipAttempt, UnequipAttempt};
use crate::mobs::{MobState, MobStateChanged};
use crate::movement_speed::{RefreshMovementSpeedModifiers, refresh_movement_speed_modifiers};
use crate::popups::{PopupType, PopupWorldExt};
use crate::standing::{
    DropHandItems, STANDING_COLLISION_LAYER, StandAttempt, StandingState, StandingWorldExt,
};
use crate::status_effect::{
    StatusEffectApplied, StatusEffectRelayed, StatusEffectRemoved, relay_event,
    try_add_status_effect_duration, try_remove_status_effect, try_update_status_effect_duration,
};
use crate::status_effects::{MetabolismType, optional_seconds};
use crate::whitelist::EntityWhitelist;

/// Прототип оглушения (`StunId`).
pub const STUN_ID: &str = "StatusEffectStunned";
/// Значок «сбит с ног» (`KnockdownAlert`).
pub const KNOCKDOWN_ALERT: &str = "Knockdown";
/// Ключ вида «звёздочки» (`StunVisuals.SeeingStars`).
pub const SEEING_STARS: &str = "enum.StunVisuals.SeeingStars";
/// Встать — функция ввода (`ContentKeyFunctions.ToggleKnockdown`).
pub const TOGGLE_KNOCKDOWN: &str = "ToggleKnockdown";

fn now(world: &World) -> Duration {
    world.resource::<GameTime>().cur_time()
}

fn secs(value: f64) -> Duration {
    Duration::from_secs_f64(value.max(0.0))
}

fn yes() -> bool {
    true
}

fn one() -> f32 {
    1.0
}

/// Оглушён (`StunnedComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Stunned {}

/// Сбит с ног (`KnockedDownComponent`). Время — от начала игры.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnockedDown {
    #[serde(skip)]
    pub next_update: Duration,
    #[serde(default = "yes")]
    pub auto_stand: bool,
    #[serde(skip)]
    pub do_after: Option<DoAfterId>,
    #[serde(default = "one")]
    pub friction_modifier: f32,
    #[serde(default = "one")]
    pub speed_modifier: f32,
}

impl Default for KnockedDown {
    fn default() -> Self {
        Self {
            next_update: Duration::ZERO,
            auto_stand: true,
            do_after: None,
            friction_modifier: 1.0,
            speed_modifier: 1.0,
        }
    }
}

fn half() -> f64 {
    0.5
}

fn five() -> f32 {
    5.0
}

fn two() -> f64 {
    2.0
}

fn crawl_speed() -> f32 {
    0.4
}

/// Может ползать (`CrawlerComponent`). Время — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Crawler {
    #[serde(default = "half")]
    pub default_knocked_duration: f64,
    #[serde(default = "five")]
    pub knockdown_damage_threshold: f32,
    #[serde(default = "two")]
    pub stand_time: f64,
    #[serde(default = "crawl_speed")]
    pub speed_modifier: f32,
    #[serde(default = "one")]
    pub friction_modifier: f32,
}

/// Эффект оглушения (`StunnedStatusEffectComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct StunnedStatusEffect {}

/// Эффект сбивания с ног (`KnockdownStatusEffectComponent`).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnockdownStatusEffect {
    #[serde(default)]
    pub crawl: bool,
    #[serde(default = "yes")]
    pub drop: bool,
}

fn fix() -> String {
    "fix".to_owned()
}

fn stun_seconds() -> f64 {
    5.0
}

/// Оглушает коснувшегося (`StunOnContactComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StunOnContact {
    #[serde(default = "fix")]
    pub fixture_id: String,
    #[serde(default = "stun_seconds")]
    pub duration: f64,
    #[serde(default = "yes")]
    pub refresh: bool,
    #[serde(default = "yes")]
    pub auto_stand: bool,
    #[serde(default)]
    pub blacklist: EntityWhitelist,
}

fn one_f32() -> f32 {
    1.0
}
fn projectile_fixture() -> String {
    "projectile".into()
}

/// Оглушает, сбивает и замедляет, во что попал (`StunOnCollideComponent`): снаряды
/// тазеров и брошенное. Времена — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StunOnCollide {
    #[serde(default)]
    pub stun_amount: f64,
    #[serde(default)]
    pub knockdown_amount: f64,
    #[serde(default)]
    pub slowdown_amount: f64,
    #[serde(default = "one_f32")]
    pub walk_speed_modifier: f32,
    #[serde(default = "one_f32")]
    pub sprint_speed_modifier: f32,
    #[serde(default = "yes")]
    pub refresh: bool,
    #[serde(default = "yes")]
    pub auto_stand: bool,
    #[serde(default = "yes")]
    pub drop: bool,
    #[serde(default = "projectile_fixture", rename = "fixture")]
    pub fixture_id: String,
    #[serde(default)]
    pub blacklist: EntityWhitelist,
}

/// Оглушить попавшего (`TryDoCollideStun`).
fn try_do_collide_stun(world: &mut World, component: &StunOnCollide, target: Entity) {
    if component.blacklist.is_valid(world, target) {
        return;
    }
    let secs = Duration::from_secs_f64;
    try_knockdown(
        world,
        target,
        Some(secs(component.knockdown_amount)),
        component.refresh,
        component.auto_stand,
        component.drop,
        true,
    );
    let slowdown = secs(component.slowdown_amount);
    let (walk, sprint) = (
        component.walk_speed_modifier,
        component.sprint_speed_modifier,
    );
    if component.refresh {
        try_update_stun_duration(world, target, Some(secs(component.stun_amount)), true);
        crate::movement_mod::try_update_movement_speed_mod_duration(
            world,
            target,
            crate::movement_mod::TASER_SLOWDOWN,
            Some(slowdown),
            walk,
            sprint,
        );
    } else {
        try_add_stun_duration(world, target, secs(component.stun_amount), true);
        crate::movement_mod::try_add_movement_speed_mod_duration(
            world,
            target,
            crate::movement_mod::TASER_SLOWDOWN,
            slowdown,
            walk,
            sprint,
            None,
        );
    }
}

fn stars_path() -> String {
    "Mobs/Effects/stunned.rsi".to_owned()
}

fn stars_state() -> String {
    "stunned".to_owned()
}

/// «Звёздочки» над оглушённым (`StunVisualsComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StunVisuals {
    #[serde(default = "stars_path")]
    pub stars_path: String,
    #[serde(default = "stars_state")]
    pub state: String,
}

/// Оглушение наложено или продлено (`StunnedEvent`). На цели.
#[derive(Debug, Clone, Copy, Default)]
pub struct StunnedEvent;

/// Можно ли снять оглушение (`StunEndAttemptEvent`). На цели.
#[derive(Debug, Clone, Copy, Default)]
pub struct StunEndAttempt {
    pub cancelled: bool,
}

/// Можно ли сбить с ног (`KnockDownAttemptEvent`). На цели.
#[derive(Debug, Clone, Copy)]
pub struct KnockDownAttempt {
    pub auto_stand: bool,
    pub drop: bool,
    pub time: Option<Duration>,
    pub cancelled: bool,
}

/// Сбит с ног (`KnockedDownEvent`). На цели.
#[derive(Debug, Clone, Copy, Default)]
pub struct KnockedDownEvent;

/// Сбор множителей сбитого (`KnockedDownRefreshEvent`). На цели.
#[derive(Debug, Clone, Copy)]
pub struct KnockedDownRefresh {
    pub speed_modifier: f32,
    pub friction_modifier: f32,
}

/// Можно ли встать (`StandUpAttemptEvent`). На цели.
#[derive(Debug, Clone, Default)]
pub struct StandUpAttempt {
    pub autostand: bool,
    pub cancelled: bool,
    /// Сообщение игроку.
    pub message: Option<(String, PopupType)>,
}

/// Сколько вставать (`GetStandUpTimeEvent`). На цели.
#[derive(Debug, Clone, Copy)]
pub struct GetStandUpTime {
    pub do_after_time: Duration,
}

/// Сколько выносливости стоит рывок (`TryForceStandEvent`). На цели.
#[derive(Debug, Clone, Copy)]
pub struct TryForceStand {
    pub stamina: f32,
}

/// Встал после задержки (`TryStandDoAfterEvent`).
#[derive(Debug, Clone, Copy)]
pub struct TryStandDoAfter;

/// Клиент просит встать рывком (`ForceStandUpEvent`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ForceStandUp;

fn log(world: &mut World, impact: LogImpact, text: String) {
    add_admin_log(world, LogType::Stamina, impact, &text, &[], &[]);
}

fn name(world: &World, entity: Entity) -> String {
    astrocore_loc::EntityNameWorldExt::entity_name(world, entity)
}

// ----- Оглушение -----

/// Добавить время оглушения (`TryAddStunDuration`).
pub fn try_add_stun_duration(
    world: &mut World,
    uid: Entity,
    duration: Duration,
    visualized: bool,
) -> bool {
    if try_add_status_effect_duration(world, uid, STUN_ID, duration, None).is_none() {
        return false;
    }
    on_stunned_successfully(world, uid, Some(duration), visualized);
    true
}

/// Продлить оглушение (`TryUpdateStunDuration`); `None` — бессрочно.
pub fn try_update_stun_duration(
    world: &mut World,
    uid: Entity,
    duration: Option<Duration>,
    visualized: bool,
) -> bool {
    if try_update_status_effect_duration(world, uid, STUN_ID, duration, None).is_none() {
        return false;
    }
    on_stunned_successfully(world, uid, duration, visualized);
    true
}

/// После оглушения (`OnStunnedSuccessfully`): событие, вещи из рук, «звёздочки», журнал.
fn on_stunned_successfully(
    world: &mut World,
    uid: Entity,
    duration: Option<Duration>,
    visualized: bool,
) {
    world.raise(uid, &mut StunnedEvent);
    world.raise(uid, &mut DropHandItems);
    if visualized {
        try_seeing_stars(world, uid);
    }
    let time = duration.map_or_else(|| "Infinite".to_owned(), |d| d.as_secs_f64().to_string());
    let text = format!("{} stunned for {time} seconds", name(world, uid));
    log(world, LogImpact::Medium, text);
}

/// Оглушение и падение вместе: добавить время (`TryAddParalyzeDuration`).
pub fn try_add_paralyze_duration(
    world: &mut World,
    uid: Entity,
    duration: Option<Duration>,
    visualized: bool,
) -> bool {
    let Some(duration) = duration else {
        return try_update_paralyze_duration(world, uid, None, visualized);
    };
    if try_add_status_effect_duration(world, uid, STUN_ID, duration, None).is_none() {
        return false;
    }
    // Пока оглушён, не встать: падение без своего срока.
    knockdown(world, uid, None, false, true, true);
    on_stunned_successfully(world, uid, Some(duration), visualized);
    true
}

/// Оглушение и падение вместе: продлить (`TryUpdateParalyzeDuration`).
pub fn try_update_paralyze_duration(
    world: &mut World,
    uid: Entity,
    duration: Option<Duration>,
    visualized: bool,
) -> bool {
    if try_update_status_effect_duration(world, uid, STUN_ID, duration, None).is_none() {
        return false;
    }
    knockdown(world, uid, None, false, true, true);
    on_stunned_successfully(world, uid, duration, visualized);
    true
}

/// Снять оглушение (`TryUnstun`): эффект оглушения не даёт.
pub fn try_unstun(world: &mut World, uid: Entity) -> bool {
    if world.get::<Stunned>(uid).is_none() {
        return true;
    }
    let mut attempt = StunEndAttempt::default();
    world.raise(uid, &mut attempt);
    if attempt.cancelled {
        return false;
    }
    world.entity_mut(uid).remove::<Stunned>();
    // `OnStunShutdown`: снова может двигаться, «звёздочки» гаснут.
    update_can_move(world, uid);
    world.remove_appearance(uid, SEEING_STARS);
    true
}

fn ensure_stunned(world: &mut World, uid: Entity) {
    if world.get::<Stunned>(uid).is_some() {
        return;
    }
    world.entity_mut(uid).insert(Stunned {});
    update_can_move(world, uid);
}

/// «Звёздочки» над оглушённым в сознании (`TrySeeingStars`).
pub fn try_seeing_stars(world: &mut World, uid: Entity) {
    if matches!(
        world.appearance(uid, SEEING_STARS),
        Some(astrocore_net::AppearanceValue::Bool(true))
    ) {
        return;
    }
    if !world.can_consciously_perform_action(uid) {
        return;
    }
    world.set_appearance(uid, SEEING_STARS, true);
}

fn stars_data(world: &mut World, uid: Entity) -> bool {
    world.get::<Stunned>(uid).is_some() && world.can_consciously_perform_action(uid)
}

// ----- Сбивание с ног -----

/// Можно ли сбить с ног (`CanKnockdown`): нужен `StandingState`, событие может поменять
/// вставание и роняние.
pub fn can_knockdown(
    world: &mut World,
    uid: Entity,
    time: Option<Duration>,
    auto_stand: &mut bool,
    drop: &mut bool,
    force: bool,
) -> bool {
    if time.is_some_and(|t| t.is_zero()) || world.get::<StandingState>(uid).is_none() {
        return false;
    }
    let mut attempt = KnockDownAttempt {
        auto_stand: *auto_stand,
        drop: *drop,
        time,
        cancelled: false,
    };
    world.raise(uid, &mut attempt);
    *auto_stand = attempt.auto_stand;
    *drop = attempt.drop;
    force || !attempt.cancelled
}

/// Сбить с ног (`TryKnockdown`): не ползающего — парализовать.
pub fn try_knockdown(
    world: &mut World,
    uid: Entity,
    time: Option<Duration>,
    refresh: bool,
    auto_stand: bool,
    drop: bool,
    force: bool,
) -> bool {
    let (mut auto_stand, mut drop) = (auto_stand, drop);
    if !can_knockdown(world, uid, time, &mut auto_stand, &mut drop, force) {
        return false;
    }
    if world.get::<Crawler>(uid).is_none() {
        return match time {
            Some(time) if !refresh => try_add_paralyze_duration(world, uid, Some(time), false),
            _ => try_update_paralyze_duration(world, uid, time, false),
        };
    }
    knockdown(world, uid, time, refresh, auto_stand, drop);
    true
}

/// Уложить (`Knockdown`): впервые — вещи из рук и режим вставания.
fn knockdown(
    world: &mut World,
    uid: Entity,
    time: Option<Duration>,
    refresh: bool,
    auto_stand: bool,
    drop: bool,
) {
    if world.get::<KnockedDown>(uid).is_some() {
        refresh_knocked_movement(world, uid);
        cancel_knockdown_do_after(world, uid);
    } else {
        world.entity_mut(uid).insert(KnockedDown::default());
        // `OnKnockInit`: ложится; вещи роняет не падение, а событие ниже.
        world.down(uid, true, false);
        refresh_knocked_movement(world, uid);
        if drop {
            world.raise(uid, &mut DropHandItems);
        }
        set_auto_stand(world, uid, auto_stand);
    }
    world.raise(uid, &mut KnockedDownEvent);
    match time {
        Some(time) => {
            update_knockdown_time(world, uid, time, refresh);
            let text = format!(
                "{} was knocked down for {} seconds",
                name(world, uid),
                time.as_secs_f64()
            );
            log(world, LogImpact::Medium, text);
        }
        None => {
            crate::alerts::show_alert(world, uid, KNOCKDOWN_ALERT, None);
            let text = format!("{} was knocked down", name(world, uid));
            log(world, LogImpact::Medium, text);
        }
    }
}

/// Поползти: только ползающий (`Crawl`).
fn crawl(world: &mut World, uid: Entity, time: Option<Duration>, refresh: bool, drop: bool) {
    if world.get::<Crawler>(uid).is_some() {
        knockdown(world, uid, time, refresh, true, drop);
    }
}

pub fn set_auto_stand(world: &mut World, uid: Entity, auto_stand: bool) {
    if let Some(mut knocked) = world.get_mut::<KnockedDown>(uid)
        && knocked.auto_stand != auto_stand
    {
        knocked.auto_stand = auto_stand;
    }
}

/// Прервать вставание (`CancelKnockdownDoAfter`).
pub fn cancel_knockdown_do_after(world: &mut World, uid: Entity) {
    let Some(id) = world
        .get_mut::<KnockedDown>(uid)
        .and_then(|mut k| k.do_after.take())
    else {
        return;
    };
    world.cancel_do_after(id);
}

fn set_next_update(world: &mut World, uid: Entity, time: Duration) {
    let time = time.max(now(world));
    if let Some(mut knocked) = world.get_mut::<KnockedDown>(uid) {
        knocked.next_update = time;
    } else {
        return;
    }
    crate::alerts::update_alert(world, uid, KNOCKDOWN_ALERT, None, Some(time), false);
}

/// Срок лежания (`UpdateKnockdownTime`): обновить или прибавить.
pub fn update_knockdown_time(world: &mut World, uid: Entity, time: Duration, refresh: bool) {
    let Some(next) = world.get::<KnockedDown>(uid).map(|k| k.next_update) else {
        return;
    };
    let current = now(world);
    if refresh {
        // `RefreshKnockdownTime`: не раньше прежнего.
        if next < current + time {
            set_next_update(world, uid, current + time);
        }
    } else if next < current {
        // `AddKnockdownTime`.
        set_next_update(world, uid, current + time);
    } else {
        set_next_update(world, uid, next + time);
    }
}

/// Задать срок (`SetKnockdownTime`).
pub fn set_knockdown_time(world: &mut World, uid: Entity, time: Duration) {
    if world.get::<KnockedDown>(uid).is_some() {
        let at = now(world) + time;
        set_next_update(world, uid, at);
    }
}

/// Срок вышел и может двигаться (`KnockdownOver`).
pub fn knockdown_over(world: &mut World, uid: Entity) -> bool {
    let Some(next) = world.get::<KnockedDown>(uid).map(|k| k.next_update) else {
        return true;
    };
    if next > now(world) {
        return false;
    }
    world
        .get::<astrocore_movement::InputMover>(uid)
        .is_none_or(|m| m.can_move)
}

/// Попытаться встать (`TryStand`): событие может запретить и поменять вставание.
pub fn try_stand(world: &mut World, uid: Entity) -> bool {
    if !knockdown_over(world, uid) {
        return false;
    }
    let auto_stand = world.get::<KnockedDown>(uid).is_some_and(|k| k.auto_stand);
    let mut attempt = StandUpAttempt {
        autostand: auto_stand,
        ..Default::default()
    };
    world.raise(uid, &mut attempt);
    if attempt.autostand != auto_stand {
        set_auto_stand(world, uid, attempt.autostand);
    }
    if let Some((text, kind)) = &attempt.message {
        world.popup_entity_for(text, uid, uid, *kind);
    }
    !attempt.cancelled
}

/// Можно ли встать (`CanStand`).
pub fn can_stand(world: &mut World, uid: Entity) -> bool {
    if !knockdown_over(world, uid) {
        return false;
    }
    let mut attempt = StandUpAttempt::default();
    world.raise(uid, &mut attempt);
    !attempt.cancelled
}

/// Перестать лежать (`RemComp<KnockedDownComponent>` и `OnKnockShutdown`).
pub fn remove_knocked_down(world: &mut World, uid: Entity) {
    if world.entity_mut(uid).take::<KnockedDown>().is_none() {
        return;
    }
    world.stand(uid, false);
    crate::alerts::clear_alert(world, uid, KNOCKDOWN_ALERT);
}

/// Встать (`TryStanding`): не ползающий — сразу, ползающий — после задержки.
pub fn try_standing(world: &mut World, uid: Entity) -> bool {
    if world.get::<KnockedDown>(uid).is_none() {
        return true;
    }
    if !knockdown_over(world, uid) {
        return false;
    }
    let crawling = world.cvar(&MOVEMENT_CRAWLING);
    let Some(crawler) = world.get::<Crawler>(uid).cloned().filter(|_| crawling) else {
        remove_knocked_down(world, uid);
        let text = format!("{} has stood up from knockdown.", name(world, uid));
        log(world, LogImpact::Medium, text);
        return true;
    };
    if !try_stand(world, uid) {
        return false;
    }
    let mut time = GetStandUpTime {
        do_after_time: secs(crawler.stand_time),
    };
    world.raise(uid, &mut time);
    let mut args = DoAfterArgs::new(
        uid,
        time.do_after_time.as_secs_f64(),
        Some(uid),
        None,
        Some(uid),
    );
    args.break_on_damage = true;
    args.damage_threshold = 5.0;
    args.cancel_duplicate = true;
    args.require_can_interact = false;
    args.break_on_hand_change = true;
    match world.try_start_do_after(args, TryStandDoAfter) {
        DoAfterStart::Started(id) => {
            if let Some(mut knocked) = world.get_mut::<KnockedDown>(uid) {
                knocked.do_after = Some(id);
            }
            true
        }
        DoAfterStart::Instant => true,
        DoAfterStart::Refused => false,
    }
}

/// Своя площадь, перекрытая другим прямоугольником (`IntersectPercentage`).
fn intersect_percentage(own: &Box2, other: &Box2) -> f32 {
    let Box2(left, bottom, right, top) = *own;
    let width = (right.min(other.2) - left.max(other.0)).max(0.0);
    let height = (top.min(other.3) - bottom.max(other.1)).max(0.0);
    let area = (right - left) * (top - bottom);
    if area <= 0.0 {
        return 0.0;
    }
    width * height / area
}

/// Прямоугольник фикстур сущности в координатах грида или карты.
fn bounds_in_root(
    world: &World,
    entity: Entity,
    hard_mid_only: bool,
) -> Option<(Entity, i16, Box2)> {
    use astrocore_map::TransformWorldExt;
    let fixtures = world.get::<Fixtures>(entity)?;
    let transform = world.world_transform(entity)?;
    let root = world
        .get::<astrocore_map::Transform>(entity)
        .and_then(|t| t.grid().or(t.map()))?;
    let root_transform = world.world_transform(root)?;
    let local = root_transform.to_local(transform.position);
    let mut result: Option<Box2> = None;
    for fixture in fixtures.fixtures.values() {
        if hard_mid_only
            && (!fixture.hard
                || fixture.mask.0 & STANDING_COLLISION_LAYER != STANDING_COLLISION_LAYER)
        {
            continue;
        }
        let pose = astrocore_physics::Pose {
            position: local,
            rotation: astrocore_math::Angle::ZERO,
        };
        let aabb = fixture.shape.at(&pose).aabb();
        result = Some(result.map_or(aabb, |r| r.union(&aabb)));
    }
    Some((root, transform.level, result?))
}

/// Мешает ли встать что-то выше пояса (`IntersectingStandingColliders`).
fn intersecting_standing_colliders(world: &World, uid: Entity) -> bool {
    let Some((root, z, own)) = bounds_in_root(world, uid, false) else {
        return false;
    };
    use astrocore_physics::PhysicsWorldExt;
    for other in world.entities_intersecting(root, z, own) {
        if other == uid {
            continue;
        }
        let Some((_, _, bounds)) = bounds_in_root(world, other, true) else {
            continue;
        };
        if intersect_percentage(&bounds, &own) > 0.1 {
            return true;
        }
    }
    false
}

/// Встать нельзя (`StandingBlocked`): запрет или нет места.
fn standing_blocked(world: &mut World, uid: Entity) -> bool {
    if !try_stand(world, uid) {
        return true;
    }
    if !intersecting_standing_colliders(world, uid) {
        return false;
    }
    let text = loc(world, "knockdown-component-stand-no-room", &[]);
    world.popup_entity_for(&text, uid, uid, PopupType::SmallCaution);
    set_auto_stand(world, uid, false);
    true
}

/// Встать рывком (`ForceStandUp`): нужна свободная рука и выносливость.
pub fn force_stand_up(world: &mut World, uid: Entity, popup: bool) {
    if world.get::<KnockedDown>(uid).is_none() {
        return;
    }
    // Не вышло — встанет сам, когда сможет.
    set_auto_stand(world, uid, true);
    if standing_blocked(world, uid) {
        return;
    }
    if crate::hands::HandsWorldExt::empty_hand(world, uid).is_none() {
        return;
    }
    if !try_force_stand(world, uid, popup) {
        return;
    }
    cancel_knockdown_do_after(world, uid);
    remove_knocked_down(world, uid);
    let text = format!("{} has force stood up from knockdown.", name(world, uid));
    log(world, LogImpact::Medium, text);
}

/// Рывок за выносливость (`TryForceStand`).
fn try_force_stand(world: &mut World, uid: Entity, popup: bool) -> bool {
    let Some(cost) = world
        .get::<crate::stamina::Stamina>(uid)
        .map(|s| s.force_stand_stamina)
    else {
        return false;
    };
    let mut event = TryForceStand { stamina: cost };
    world.raise(uid, &mut event);
    if !crate::stamina::try_take_stamina(world, uid, event.stamina, None, None, true) {
        if popup {
            let text = loc(world, "knockdown-component-pushup-failure", &[]);
            world.popup_entity_for(&text, uid, uid, PopupType::MediumCaution);
        }
        return false;
    }
    let text = loc(world, "knockdown-component-pushup-success", &[]);
    world.popup_entity_for(&text, uid, uid, PopupType::Small);
    if let Some(sound) = world
        .get::<crate::stamina::Stamina>(uid)
        .and_then(|s| s.force_stand_success_sound.clone())
    {
        astrocore_audio::AudioWorldExt::play_entity(world, &sound, uid, None);
    }
    true
}

/// Клавиша ползания (`ToggleKnockdown`): лечь или встать.
pub fn toggle_knockdown(world: &mut World, uid: Entity) {
    let Some(crawler) = world.get::<Crawler>(uid).cloned() else {
        return;
    };
    if !world.cvar(&MOVEMENT_CRAWLING) {
        return;
    }
    let Some(doing) = world.get::<KnockedDown>(uid).map(|k| k.do_after.is_some()) else {
        try_knockdown(
            world,
            uid,
            Some(secs(crawler.default_knocked_duration)),
            true,
            false,
            false,
            false,
        );
        return;
    };
    let stand = !doing;
    set_auto_stand(world, uid, stand);
    if !stand || !try_standing(world, uid) {
        cancel_knockdown_do_after(world, uid);
    }
}

/// Множители сбитого (`RefreshKnockedMovement`).
fn refresh_knocked_movement(world: &mut World, uid: Entity) {
    let mut event = KnockedDownRefresh {
        speed_modifier: 1.0,
        friction_modifier: 1.0,
    };
    world.raise(uid, &mut event);
    if let Some(mut knocked) = world.get_mut::<KnockedDown>(uid) {
        knocked.speed_modifier = event.speed_modifier;
        knocked.friction_modifier = event.friction_modifier;
    }
    refresh_movement_speed_modifiers(world, uid);
    crate::movement_speed::refresh_friction_modifiers(world, uid);
}

/// Каждый такт: сбитые с ног встают в срок (`Update`).
pub fn update(world: &mut World) {
    let time = now(world);
    let ready: Vec<Entity> = world
        .query::<(Entity, &KnockedDown)>()
        .iter(world)
        .filter(|(_, k)| k.auto_stand && k.do_after.is_none() && k.next_update <= time)
        .map(|(e, _)| e)
        .collect();
    for uid in ready {
        try_standing(world, uid);
    }
}

/// Ползание включено (`movement.crawling`).
pub const MOVEMENT_CRAWLING: astrocore_console::CVarDef<bool> = astrocore_console::CVarDef::new(
    "movement.crawling",
    true,
    astrocore_console::CVarFlags::SERVER.union(astrocore_console::CVarFlags::REPLICATED),
    "Сбитые с ног ползают и встают сами за время.",
);

fn install_attempts(world: &mut World) {
    world.subscribe::<Stunned, UpdateCanMove>(|_, _, e| e.cancelled = true);
    world.subscribe::<Stunned, InteractionAttempt>(|_, _, e| e.cancelled = true);
    world.subscribe::<Stunned, UseAttempt>(|_, _, e| e.cancelled = true);
    world.subscribe::<Stunned, ThrowAttempt>(|_, _, e| e.cancelled = true);
    world.subscribe::<Stunned, DropAttempt>(|_, _, e| e.cancelled = true);
    world.subscribe::<Stunned, AttackAttempt>(|_, _, e| e.cancelled = true);
    world.subscribe::<Stunned, PickupAttempt>(|_, _, e| e.cancelled = true);
    // Сам не надевает и не снимает; раздевать его можно.
    world.subscribe::<Stunned, EquipAttempt>(|_, uid, e| {
        if e.user == uid {
            e.cancelled = true;
        }
    });
    world.subscribe::<Stunned, UnequipAttempt>(|_, uid, e| {
        if e.user == uid {
            e.cancelled = true;
        }
    });
    // Лежит, пока сбит (`OnStandAttempt`).
    world.subscribe::<KnockedDown, StandAttempt>(|_, _, e| e.cancelled = true);
}

/// Эффект реагента: сбить с ног (`ModifyKnockdown`).
#[derive(Debug)]
struct ModifyKnockdown {
    crawling: bool,
    drop: bool,
    time: Option<Duration>,
    kind: MetabolismType,
}

impl EffectKind for ModifyKnockdown {
    fn apply(&self, world: &mut World, target: Entity, scale: f32, _: Option<Entity>) {
        if world.get::<StandingState>(target).is_none() {
            return;
        }
        let time = self.time.map(|t| t.mul_f32(scale.max(0.0)));
        let crawler = world.get::<Crawler>(target).cloned();
        let is_crawler = crawler.is_some();
        // `TryCrawling` — только ползающему.
        let knock = |world: &mut World, time: Option<Duration>, refresh: bool| {
            if self.crawling {
                if is_crawler {
                    try_knockdown(world, target, time, refresh, true, self.drop, false);
                }
            } else {
                try_knockdown(world, target, time, refresh, true, self.drop, false);
            }
        };
        match self.kind {
            MetabolismType::Update => knock(world, time, true),
            MetabolismType::Add => knock(world, time, false),
            MetabolismType::Remove => {
                // Как в SS14: `AddKnockdownTime` с отрицательным временем — срок не
                // убавляется ниже текущего момента.
                if let Some(next) = world.get::<KnockedDown>(target).map(|k| k.next_update) {
                    let delta = time.unwrap_or_default();
                    let current = now(world);
                    if next < current {
                        set_next_update(world, target, current.saturating_sub(delta));
                    } else {
                        set_next_update(world, target, next.saturating_sub(delta));
                    }
                }
            }
            MetabolismType::Set => {
                if self.crawling {
                    let default = crawler.map(|c| secs(c.default_knocked_duration));
                    knock(world, default, true);
                } else {
                    knock(world, time, true);
                }
                set_knockdown_time(world, target, time.unwrap_or_default());
            }
        }
    }
}

/// Эффект реагента: паралич (`ModifyParalysis`).
#[derive(Debug)]
struct ModifyParalysis {
    time: Option<Duration>,
    kind: MetabolismType,
}

impl EffectKind for ModifyParalysis {
    fn apply(&self, world: &mut World, target: Entity, scale: f32, _: Option<Entity>) {
        let time = self.time.map(|t| t.mul_f32(scale.max(0.0)));
        match self.kind {
            MetabolismType::Update => {
                try_update_paralyze_duration(world, target, time, false);
            }
            MetabolismType::Add => {
                try_add_paralyze_duration(world, target, time, false);
            }
            MetabolismType::Remove => {
                crate::status_effect::try_remove_time(world, target, STUN_ID, time);
            }
            MetabolismType::Set => {
                crate::status_effect::try_set_status_effect_duration(
                    world, target, STUN_ID, time, None,
                );
            }
        }
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_effect("ModifyKnockdown", |node| {
        Some(std::sync::Arc::new(ModifyKnockdown {
            crawling: flag(node, "crawling").unwrap_or(false),
            drop: flag(node, "drop").unwrap_or(false),
            time: optional_seconds(node, "time", Some(2.0)),
            kind: MetabolismType::parse(node),
        }))
    });
    world.register_effect("ModifyParalysis", |node| {
        Some(std::sync::Arc::new(ModifyParalysis {
            time: optional_seconds(node, "time", Some(2.0)),
            kind: MetabolismType::parse(node),
        }))
    });
    world.register_data_component::<Stunned>();
    world.register_data_component::<KnockedDown>();
    world.register_data_component::<Crawler>();
    world.register_data_component::<StunnedStatusEffect>();
    world.register_data_component::<KnockdownStatusEffect>();
    world.register_data_component::<StunOnContact>();
    world.register_data_component::<StunOnCollide>();
    world.register_data_component::<StunVisuals>();
    world.register_net_serde::<Stunned>();
    world.register_net_serde::<KnockedDown>();
    world.register_net_serde::<StunVisuals>();
    world.register_net_event::<ForceStandUp>();
    world.register_cvar(&MOVEMENT_CRAWLING);
    if !side.is_server() {
        return;
    }
    install_attempts(world);
    relay_event::<StandUpAttempt>(world);
    relay_event::<StunEndAttempt>(world);
    // Крит и смерть снимают оглушение; «звёздочки» — по сознанию.
    world.subscribe::<crate::mobs::MobStateComponent, MobStateChanged>(|world, uid, event| {
        if matches!(event.new_state, MobState::Critical | MobState::Dead) {
            try_remove_status_effect(world, uid, STUN_ID);
        }
    });
    world.subscribe::<StunVisuals, MobStateChanged>(|world, uid, _| {
        let stars = stars_data(world, uid);
        world.set_appearance(uid, SEEING_STARS, stars);
    });
    // Касание оглушает и сбивает (`OnStunOnContactCollide`).
    world.subscribe::<StunOnCollide, StartCollide>(|world, uid, event| {
        let Some(component) = world.get::<StunOnCollide>(uid).cloned() else {
            return;
        };
        if event.our_fixture == component.fixture_id {
            let target = event.other_entity;
            try_do_collide_stun(world, &component, target);
        }
    });
    world.subscribe::<StunOnCollide, crate::throwing::ThrowDoHit>(|world, uid, event| {
        let Some(component) = world.get::<StunOnCollide>(uid).cloned() else {
            return;
        };
        let target = event.target;
        try_do_collide_stun(world, &component, target);
    });
    world.subscribe::<StunOnContact, StartCollide>(|world, uid, event| {
        let Some(component) = world.get::<StunOnContact>(uid).cloned() else {
            return;
        };
        if event.our_fixture != component.fixture_id
            || component.blacklist.is_valid(world, event.other_entity)
        {
            return;
        }
        let time = secs(component.duration);
        try_update_stun_duration(world, event.other_entity, Some(time), false);
        try_knockdown(
            world,
            event.other_entity,
            Some(time),
            true,
            true,
            true,
            true,
        );
    });
    // Эффекты-сущности.
    world.subscribe::<StunnedStatusEffect, StatusEffectApplied>(|world, _, event| {
        ensure_stunned(world, event.target);
    });
    world.subscribe::<StunnedStatusEffect, StatusEffectRemoved>(|world, _, event| {
        try_unstun(world, event.target);
    });
    world.subscribe::<StunnedStatusEffect, StatusEffectRelayed<StunEndAttempt>>(|_, _, e| {
        e.args.cancelled = true;
    });
    world.subscribe::<KnockdownStatusEffect, StatusEffectApplied>(|world, effect, event| {
        let Some(component) = world.get::<KnockdownStatusEffect>(effect).copied() else {
            return;
        };
        if component.crawl {
            crawl(world, event.target, None, true, component.drop);
        } else {
            knockdown(world, event.target, None, true, true, component.drop);
        }
    });
    world.subscribe::<KnockdownStatusEffect, StatusEffectRelayed<StandUpAttempt>>(|_, _, e| {
        e.args.cancelled = true;
    });
    // Сбитый с ног.
    world.subscribe::<KnockedDown, Rejuvenate>(|world, uid, _| {
        let time = now(world);
        set_next_update(world, uid, time);
        if world.get::<KnockedDown>(uid).is_some_and(|k| k.auto_stand) {
            remove_knocked_down(world, uid);
        }
    });
    // Трение сбитого о пол (`OnKnockedTileFriction`).
    world.subscribe::<KnockedDown, crate::friction::TileFriction>(|world, uid, event| {
        if let Some(knocked) = world.get::<KnockedDown>(uid) {
            event.modifier *= knocked.friction_modifier;
        }
    });
    // Трение и разгон сбитого (`OnRefreshFriction`).
    world.subscribe::<KnockedDown, crate::movement_speed::RefreshFrictionModifiers>(
        |world, uid, event| {
            if let Some(knocked) = world.get::<KnockedDown>(uid) {
                let modifier = knocked.friction_modifier;
                event.modify_friction(modifier, modifier);
                event.modify_acceleration(modifier);
            }
        },
    );
    world.subscribe::<KnockedDown, RefreshMovementSpeedModifiers>(|world, uid, event| {
        if let Some(knocked) = world.get::<KnockedDown>(uid) {
            event.modify_speed(knocked.speed_modifier, knocked.speed_modifier);
        }
    });
    world.subscribe::<KnockedDown, DoAfterDone<TryStandDoAfter>>(|world, uid, event| {
        if let Some(mut knocked) = world.get_mut::<KnockedDown>(uid) {
            knocked.do_after = None;
        }
        if event.cancelled || standing_blocked(world, uid) {
            return;
        }
        remove_knocked_down(world, uid);
        let text = format!("{} has stood up from knockdown.", name(world, uid));
        log(world, LogImpact::Medium, text);
    });
    world.subscribe::<Crawler, KnockedDownRefresh>(|world, uid, event| {
        if let Some(crawler) = world.get::<Crawler>(uid) {
            event.friction_modifier *= crawler.friction_modifier;
            event.speed_modifier *= crawler.speed_modifier;
        }
    });
    // Урон продлевает лежание ползающего (`OnDamaged`).
    world.subscribe::<Crawler, DamageChanged>(|world, uid, event| {
        if !event.interrupts_do_afters || !event.damage_increased {
            return;
        }
        let Some(delta) = event.delta.as_ref() else {
            return;
        };
        let Some(crawler) = world.get::<Crawler>(uid).cloned() else {
            return;
        };
        if delta.total().float() >= crawler.knockdown_damage_threshold {
            update_knockdown_time(world, uid, secs(crawler.default_knocked_duration), true);
        }
    });
    world.subscribe::<KnockedDown, crate::hands::DidEquipHand>(|world, uid, _| {
        refresh_knocked_movement(world, uid);
    });
    world.subscribe::<KnockedDown, crate::hands::DidUnequipHand>(|world, uid, _| {
        refresh_knocked_movement(world, uid);
    });
    world.subscribe::<KnockedDown, crate::hands::HandCountChanged>(|world, uid, _| {
        refresh_knocked_movement(world, uid);
    });
    // Без гравитации не падают и встают сразу (`OnKnockdownAttempt`, `OnGetStandUpTime`).
    world.subscribe::<StandingState, KnockDownAttempt>(|world, uid, event| {
        if crate::gravity::is_weightless(world, uid) {
            event.cancelled = true;
        }
    });
    world.subscribe::<StandingState, GetStandUpTime>(|world, uid, event| {
        if crate::gravity::is_weightless(world, uid) {
            event.do_after_time = Duration::ZERO;
        }
    });
    // Скорость пересчитывается при падении и вставании (`MovementSpeedModifierSystem.OnDowned`).
    world.subscribe::<astrocore_movement::MovementSpeedModifier, crate::standing::Downed>(
        |world, uid, _| {
            crate::movement_speed::refresh_friction_modifiers(world, uid);
            refresh_movement_speed_modifiers(world, uid);
        },
    );
    world.subscribe::<astrocore_movement::MovementSpeedModifier, crate::standing::Stood>(
        |world, uid, _| {
            crate::movement_speed::refresh_friction_modifiers(world, uid);
            refresh_movement_speed_modifiers(world, uid);
        },
    );
    // Лежащий скользит хуже (`StandingStateSystem.OnRefreshFrictionModifiers`).
    world.subscribe::<crate::standing::StandingState, crate::movement_speed::RefreshFrictionModifiers>(
        |world, uid, event| {
            if let Some(state) = world.get::<crate::standing::StandingState>(uid)
                && !state.standing
            {
                let modifier = state.down_friction_mod;
                event.modify_friction(modifier, modifier);
                event.modify_acceleration(modifier);
            }
        },
    );
    // Значок «сбит с ног» (`OnKnockedDownAlert`).
    world.subscribe::<KnockedDown, crate::alerts::AlertClicked>(|world, uid, event| {
        if event.handled || event.event != "KnockedDownAlertEvent" {
            return;
        }
        if !try_standing(world, uid) {
            force_stand_up(world, uid, true);
        }
        event.handled = true;
    });
    // Клавиша ползания и просьба клиента встать рывком.
    world.bind_input(TOGGLE_KNOCKDOWN, |world, args| {
        if args.state != BoundKeyState::Down {
            return false;
        }
        if let Some(player) = args.player.filter(|p| world.get_entity(*p).is_ok()) {
            toggle_knockdown(world, player);
        }
        false
    });
    world.subscribe_net_event::<ForceStandUp>(|world, event: &mut NetEvent<ForceStandUp>| {
        if let Some(user) = crate::hands::player(world, event.session) {
            force_stand_up(world, user, true);
        }
    });
    world.add_game_systems(Update, update);
}

#[cfg(test)]
pub(crate) mod tests;
