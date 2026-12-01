//! Ближний бой, кроме лёгкого удара: широкий взмах (дуга лучей, до 5 целей, урон без
//! множителя прицельного удара), обезоруживание (шанс неудачи, вещь из рук летит в сторону,
//! иначе — толчок по выносливости), выпад к цели (событие клиентам), счёт ударов без урона,
//! бонусы урона и темпа, смена урона и звуков у переключаемого оружия, броня одежды.
//! Образец — `SharedMeleeWeaponSystem` (`DoHeavyAttack`, `ArcRayCast`, `DoDisarm`,
//! `CalculateDisarmChance`, `DoLungeAnimation`, `OnItemToggle`), `MeleeWeaponSystem`
//! сервера и клиента (`UndamagedAttack`), `HandsSystem.OnDisarmed`,
//! `SharedStaminaSystem.OnDisarmed`, `BonusMeleeDamageComponent`,
//! `BonusMeleeAttackRateComponent`, `ItemToggleMeleeWeaponComponent`, `DisarmMalusComponent`,
//! `DisarmProneComponent`, `SharedArmorSystem`, `ArmorComponent` SS14 @ 2f4a2aad.
//!
//! Цели широкого взмаха ищет сервер (в SS14 их присылает клиент, сервер проверяет
//! досягаемость; итог тот же, без опоры на клиента). Выпад клиенты рисуют сами
//! (`melee_view.rs`). Нет пока: следа оружия при взмахе, красной вспышки попадания
//! (`ColorFlashEffect`), боевого клича (`MeleeSpeech`), удержания кнопки для серии ударов.

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{EventWorldExt, LifecycleWorldExt, RegistryWorldExt};
use astrocore_loc::EntityNameWorldExt;
use astrocore_map::{MapCoordinates, MapId, TransformWorldExt};
use astrocore_math::{Angle, Vec2};
use astrocore_net::{
    NetEntities, NetEntity, NetEvent, NetEventWorldExt, NetRegistryWorldExt, NetTarget, Session,
};
use astrocore_physics::{CollisionGroups, Ray, RayWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::combat::{
    AttackKind, Attacked, CombatMode, CombatWorldExt, GetHeavyDamageModifier, GetMeleeAttackRate,
    GetMeleeDamage, MeleeHit, MeleeWeapon, blunt_stamina, log_melee,
};
use crate::content::groups;
use crate::damage::DamageableWorldExt;
use crate::damage::{DamageModifierSet, DamageModify, DamageSpecifier, Damageable};
use crate::examine::{Examined, loc};
use crate::fixed_point::FixedPoint2;
use crate::hands::HandsWorldExt;
use crate::interaction::InteractionWorldExt;
use crate::item_toggle::ItemToggled;
use crate::mobs::MobStateWorldExt;
use crate::popups::{PopupType, PopupWorldExt};
use crate::verbs::{GetVerbs, Verb, VerbKind};

/// Наибольшее число целей широкого взмаха (`MaxTargets`).
pub const MAX_TARGETS: usize = 5;
/// Маска лучей взмаха (`AttackMask`: `MobMask | Opaque`).
const ATTACK_MASK: i32 =
    groups::IMPASSABLE | groups::HIGH | groups::MID | groups::LOW | groups::OPAQUE;

/// Широкий взмах от клиента (`HeavyAttackEvent`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeavyAttack {
    pub weapon: NetEntity,
    pub coordinates: (MapId, Vec2, i16),
}

/// Обезоруживание от клиента (`DisarmAttackEvent`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DisarmAttack {
    pub target: Option<NetEntity>,
    pub coordinates: (MapId, Vec2, i16),
}

/// Клиент отпустил кнопку удара (`StopAttackEvent`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StopAttack {
    pub weapon: NetEntity,
}

/// Выпад: клиенты рисуют движение к точке удара (`MeleeLungeEvent`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeleeLunge {
    pub entity: NetEntity,
    pub weapon: NetEntity,
    pub angle: Angle,
    pub local_pos: Vec2,
    pub animation: String,
}

/// Можно ли обезоружить (`DisarmAttemptEvent`). На вещи в руке цели и на цели.
#[derive(Debug, Clone, Copy)]
pub struct DisarmAttempt {
    pub target: Entity,
    pub disarmer: Entity,
    pub item_in_hand: Option<Entity>,
    pub cancelled: bool,
}

/// Цель обезоруживают (`DisarmedEvent`). На цели: руки роняют вещь, иначе — толчок.
#[derive(Debug, Clone)]
pub struct Disarmed {
    pub target: Entity,
    pub source: Entity,
    pub push_probability: f32,
    pub popup_prefix: String,
    pub is_stunned: bool,
    pub handled: bool,
}

/// Вещь мешает себя выбить: прибавка к шансу неудачи (`DisarmMalusComponent`).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DisarmMalus {
    #[serde(default = "malus")]
    pub malus: f32,
}

fn malus() -> f32 {
    0.3
}

/// Всегда обезоруживает и всегда обезоруживается (`DisarmProneComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct DisarmProne {}

fn one() -> f32 {
    1.0
}

/// Прибавка к урону оружия (`BonusMeleeDamageComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BonusMeleeDamage {
    #[serde(default)]
    pub bonus_damage: Option<DamageSpecifier>,
    #[serde(default)]
    pub damage_modifier_set: Option<DamageModifierSet>,
    #[serde(default)]
    pub heavy_damage_flat_modifier: FixedPoint2,
    #[serde(default = "one")]
    pub heavy_damage_multiplier: f32,
}

/// Прибавка к темпу ударов (`BonusMeleeAttackRateComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BonusMeleeAttackRate {
    #[serde(default)]
    pub flat_modifier: f32,
    #[serde(default = "one")]
    pub multiplier: f32,
    #[serde(default)]
    pub heavy_windup_flat_modifier: f32,
    #[serde(default = "one")]
    pub heavy_windup_multiplier: f32,
}

/// Включённое оружие бьёт иначе (`ItemToggleMeleeWeaponComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemToggleMeleeWeapon {
    #[serde(default)]
    pub activated_sound_on_hit: Option<SoundSpecifier>,
    #[serde(default)]
    pub deactivated_sound_on_hit: Option<SoundSpecifier>,
    #[serde(default)]
    pub activated_sound_on_hit_no_damage: Option<SoundSpecifier>,
    #[serde(default)]
    pub deactivated_sound_on_hit_no_damage: Option<SoundSpecifier>,
    #[serde(default)]
    pub activated_sound_on_swing: Option<SoundSpecifier>,
    #[serde(default)]
    pub deactivated_sound_on_swing: Option<SoundSpecifier>,
    #[serde(default)]
    pub activated_damage: Option<DamageSpecifier>,
    #[serde(default)]
    pub deactivated_damage: Option<DamageSpecifier>,
    #[serde(default)]
    pub deactivated_secret: bool,
}

fn yes() -> bool {
    true
}

fn hits_left_text() -> String {
    "examine-battery-hits-left".into()
}
fn yellow() -> astrocore_math::Color {
    astrocore_math::Color::rgba(1.0, 1.0, 0.0, 1.0)
}

/// Сколько ударов осталось по заряду (`MeleeBatteryHitsLeftComponent`). Цена удара — от
/// требования заряда (`ModifyHitPowerCostEvent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeleeBatteryHitsLeft {
    #[serde(default)]
    pub hit_power_cost: f32,
    #[serde(default = "hits_left_text")]
    pub examine_text: String,
    #[serde(default = "yellow")]
    pub color: astrocore_math::Color,
}

/// Цена удара в заряде (`UpdateHitPowerCost`).
pub fn update_hit_power_cost(world: &mut World, uid: Entity) {
    let cost = world
        .get::<crate::stamina::StaminaDamageOnHitRequiresCharge>(uid)
        .map_or(0.0, |c| c.required_charge);
    if let Some(mut component) = world.get_mut::<MeleeBatteryHitsLeft>(uid) {
        component.hit_power_cost = cost;
    }
}

/// Броня: множители урона надетой вещи (`ArmorComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Armor {
    pub modifiers: DamageModifierSet,
    #[serde(default = "one")]
    pub price_multiplier: f32,
    #[serde(default = "yes")]
    pub show_armor_on_examine: bool,
}

/// Множители брони надетых вещей по типам урона (`CoefficientQueryEvent`): перемножаются.
pub fn armor_coefficients(
    world: &World,
    items: &[Entity],
) -> std::collections::BTreeMap<String, f32> {
    let mut coefficients = std::collections::BTreeMap::new();
    for armor in items.iter().filter_map(|i| world.get::<Armor>(*i)) {
        for (kind, value) in &armor.modifiers.coefficients {
            *coefficients.entry(kind.clone()).or_insert(1.0) *= *value;
        }
    }
    coefficients
}

/// Строки брони при осмотре (`ArmorExamineEvent`): системы дописывают свои.
#[derive(Debug, Clone)]
pub struct ArmorExamine {
    pub lines: Vec<String>,
}

/// Лучи дуги (`ArcRayCast`): `1 + 35 · ⌈ширина/2π⌉` лучей от точки атакующего; у каждого —
/// ближайшие попадания на равном расстоянии, если до них можно дотянуться.
pub fn arc_ray_cast(
    world: &mut World,
    origin: MapCoordinates,
    angle: Angle,
    arc_width: Angle,
    range: f32,
    ignore: Entity,
) -> Vec<Entity> {
    let width = arc_width.0;
    let increments = 1 + 35 * (width / std::f32::consts::TAU).ceil() as i32;
    let increment = width / increments as f32;
    let base = angle.0 - width / 2.0;
    let mut found: Vec<Entity> = Vec::new();
    for i in 0..increments {
        let cast = Angle(base + increment * i as f32);
        let ray = Ray {
            origin,
            direction: cast.to_world_vec(),
            max_distance: range,
            mask: CollisionGroups(ATTACK_MASK),
        };
        let hits = world.intersect_ray(ray, &|e| e == ignore, false);
        let Some(first) = hits.first().map(|h| h.distance) else {
            continue;
        };
        for hit in hits.iter().filter(|h| h.distance == first) {
            if !found.contains(&hit.entity)
                && world.in_range_unobstructed(ignore, hit.entity, range + 0.1)
            {
                found.push(hit.entity);
            }
        }
    }
    found
}

/// Широкий взмах (`DoHeavyAttack`).
pub fn do_heavy_attack(
    world: &mut World,
    user: Entity,
    weapon: Entity,
    entities: &[Entity],
    at: MapCoordinates,
) -> bool {
    let Some(user_at) = world.map_coordinates(user) else {
        return false;
    };
    if at.map != user_at.map {
        return false;
    }
    let Some(component) = world.get::<MeleeWeapon>(weapon).cloned() else {
        return false;
    };
    let direction = at.position - user_at.position;
    let (damage, resistance_bypass) = world.melee_damage(weapon, user);
    let mut entities: Vec<Entity> = if entities.is_empty() {
        arc_ray_cast(
            world,
            user_at,
            Angle::from_world_vec(direction),
            component.angle,
            component.range,
            user,
        )
    } else {
        entities.to_vec()
    };
    if entities.is_empty() {
        log_melee(world, user, weapon, "heavy", None);
        let mut miss = MeleeHit {
            hit_entities: Vec::new(),
            user,
            weapon,
            base_damage: damage,
            bonus_damage: DamageSpecifier::default(),
            modifiers_list: Vec::new(),
            direction: Some(direction),
            hit_sound_override: None,
            handled: false,
        };
        world.raise(weapon, &mut miss);
        world.play_entity(&component.swing_sound, weapon, None);
        return true;
    }
    entities.truncate(MAX_TARGETS);
    entities.retain(|e| {
        world.is_alive(*e) && world.in_range_unobstructed(user, *e, component.range + 0.1)
    });
    let targets: Vec<Entity> = entities
        .iter()
        .copied()
        .filter(|e| *e != user && world.get::<Damageable>(*e).is_some())
        .collect();
    let mut hit = MeleeHit {
        hit_entities: targets.clone(),
        user,
        weapon,
        base_damage: damage.clone(),
        bonus_damage: DamageSpecifier::default(),
        modifiers_list: Vec::new(),
        direction: Some(direction),
        hit_sound_override: None,
        handled: false,
    };
    world.raise(weapon, &mut hit);
    if hit.handled {
        return true;
    }
    // Касание с оружием и со всеми целями (оружие с целью — нет, см. криминалистику).
    crate::interaction::contact(world, user, weapon);
    for target in &targets {
        crate::interaction::contact(world, user, *target);
    }
    let mut applied = DamageSpecifier::default();
    let mut hit_targets = Vec::new();
    for target in &targets {
        // Каждая цель проверяется отдельно: умиротворение и т. п.
        if !crate::action_blocker::can_attack(world, user, Some(*target), Some(weapon), false) {
            continue;
        }
        let mut attacked = Attacked {
            used: weapon,
            user,
            bonus_damage: DamageSpecifier::default(),
        };
        world.raise(*target, &mut attacked);
        let mut modified = &(&damage + &hit.bonus_damage) + &attacked.bonus_damage;
        for set in &hit.modifiers_list {
            modified = modified.apply_modifier_set(set);
        }
        let dealt = world.change_damage(*target, &modified, resistance_bypass, true, Some(user));
        if dealt.total() > FixedPoint2::ZERO {
            blunt_stamina(
                world,
                *target,
                &dealt,
                component.blunt_stamina_damage_factor,
                user,
                weapon,
            );
            applied = &applied + &dealt;
            log_melee(world, user, weapon, "heavy", Some((*target, dealt.total())));
        }
        if world.is_alive(*target) {
            hit_targets.push(*target);
        }
    }
    if let Some(first) = entities.first().copied() {
        let kind = crate::damage_other_on_hit::highest_damage_sound(world, &applied);
        crate::combat::play_hit_sound(
            world,
            first,
            kind.as_deref(),
            hit.hit_sound_override.as_ref(),
            &component,
        );
    }
    if !hit_targets.is_empty() {
        after_hit(world, weapon, user, &hit_targets, applied.total());
    }
    true
}

/// После попадания: счёт ударов без урона (`UndamagedAttack`, `ResetUndamagedSwingsCount`).
pub fn after_hit(
    world: &mut World,
    weapon: Entity,
    user: Entity,
    targets: &[Entity],
    total: FixedPoint2,
) {
    let Some(target) = targets.first().copied() else {
        return;
    };
    let Some(mut component) = world.get_mut::<MeleeWeapon>(weapon) else {
        return;
    };
    if total > FixedPoint2::ZERO {
        component.undamaged_swings = 0;
        return;
    }
    if component.undamaged_alert_threshold == 0 {
        return;
    }
    if component.last_undamaged_hit_entity != Some(target) {
        component.undamaged_swings = 0;
        component.last_undamaged_hit_entity = Some(target);
    }
    component.undamaged_swings += 1;
    if component.undamaged_swings < component.undamaged_alert_threshold {
        return;
    }
    component.undamaged_swings = 0;
    let target_arg = world.entity_arg(target);
    let text = if weapon == user {
        loc(
            world,
            "melee-self-weapon-dealt-no-damage",
            &[("target", target_arg.into())],
        )
    } else {
        let weapon_arg = world.entity_arg(weapon);
        loc(
            world,
            "melee-weapon-dealt-no-damage",
            &[("weapon", weapon_arg.into()), ("target", target_arg.into())],
        )
    };
    world.popup_entity_for(&text, target, user, PopupType::Small);
}

/// Шанс неудачи обезоруживания (`CalculateDisarmChance`).
fn disarm_fail_chance(
    world: &World,
    disarmer: Entity,
    disarmed: Entity,
    item: Option<Entity>,
) -> f32 {
    if world.get::<DisarmProne>(disarmer).is_some() {
        return 1.0;
    }
    if world.get::<DisarmProne>(disarmed).is_some() {
        return 0.0;
    }
    let mut chance = world
        .get::<CombatMode>(disarmer)
        .map_or(0.75, |c| c.base_disarm_fail_chance);
    if let Some(malus) = item.and_then(|i| world.get::<DisarmMalus>(i)) {
        chance += malus.malus;
    }
    chance.clamp(0.0, 1.0)
}

/// Обезоружить (`DoDisarm`).
pub fn do_disarm(world: &mut World, user: Entity, weapon: Entity, target: Option<Entity>) -> bool {
    let Some(target) = target.filter(|t| world.is_alive(*t) && *t != user) else {
        return false;
    };
    if world.is_incapacitated(target) {
        return false;
    }
    let Some(combat) = world.get::<CombatMode>(user).cloned() else {
        return false;
    };
    if combat.can_disarm != Some(true) {
        return false;
    }
    // Нужны руки или возможность упасть от толчка.
    if world.get::<crate::hands::Hands>(target).is_none() {
        let knockable = world
            .get::<crate::status_effects::StatusEffects>(target)
            .is_some_and(|s| s.allowed.iter().any(|a| a == "KnockedDown"));
        if !knockable {
            if world
                .get::<crate::mobs::MobStateComponent>(target)
                .is_some()
            {
                let name = world.entity_arg(target);
                let text = loc(
                    world,
                    "disarm-action-disarmable",
                    &[("targetName", name.into())],
                );
                world.popup_entity_for(&text, target, target, PopupType::Small);
            }
            return false;
        }
    }
    let range = world.get::<MeleeWeapon>(weapon).map_or(1.5, |w| w.range);
    if !world.in_range_unobstructed(user, target, range) {
        return false;
    }
    let item = world.active_item(target);
    let mut attempt = DisarmAttempt {
        target,
        disarmer: user,
        item_in_hand: item,
        cancelled: false,
    };
    if let Some(item) = item {
        world.raise(item, &mut attempt);
    }
    world.raise(target, &mut attempt);
    if attempt.cancelled {
        return false;
    }
    let chance = disarm_fail_chance(world, user, target, item);
    if crate::random::random(world).prob(chance) {
        return false;
    }
    let mut disarmed = Disarmed {
        target,
        source: user,
        push_probability: 1.0 - chance,
        popup_prefix: String::new(),
        is_stunned: false,
        handled: false,
    };
    world.raise(target, &mut disarmed);
    if !disarmed.handled {
        return false;
    }
    crate::interaction::contact(world, user, target);
    let text = format!(
        "{} used disarm on {}",
        world.entity_name(user),
        world.entity_name(target)
    );
    // Как в SS14: запись в журнал дважды.
    add_admin_log(
        world,
        LogType::DisarmedAction,
        LogImpact::Low,
        &text,
        &[],
        &[],
    );
    add_admin_log(
        world,
        LogType::DisarmedAction,
        LogImpact::Low,
        &text,
        &[],
        &[],
    );
    world.play_entity(&combat.disarm_success_sound, target, None);
    let target_arg = world.entity_arg(target);
    let user_arg = world.entity_arg(user);
    let others = loc(
        world,
        &format!("{}popup-message-other-clients", disarmed.popup_prefix),
        &[
            ("performerName", user_arg.clone().into()),
            ("targetName", target_arg.clone().into()),
        ],
    );
    let mine = loc(
        world,
        &format!("{}popup-message-cursor", disarmed.popup_prefix),
        &[("targetName", target_arg.clone().into())],
    );
    world.popup_entity_split(&mine, &others, user, user, PopupType::Small);
    if disarmed.is_stunned {
        let text = loc(
            world,
            "stunned-component-disarm-success",
            &[("target", target_arg.into())],
        );
        world.popup_cursor(&text, user, PopupType::Large);
        let log = format!(
            "{} knocked down {}",
            world.entity_name(user),
            world.entity_name(target)
        );
        add_admin_log(
            world,
            LogType::DisarmedKnockdown,
            LogImpact::Medium,
            &log,
            &[],
            &[],
        );
    }
    true
}

/// Выпад к точке удара: клиентам, кроме атакующего (`DoLungeAnimation`, `DoLunge`).
pub fn do_lunge_animation(
    world: &mut World,
    user: Entity,
    weapon: Entity,
    angle: Angle,
    at: MapCoordinates,
    length: f32,
    animation: &str,
) {
    let Some(transform) = world.world_transform(user) else {
        return;
    };
    let mut local = transform.to_local(at.position);
    if local.length_squared() <= 0.0 {
        return;
    }
    // Чуть короче досягаемости: не казалось бы, что достал, когда нет.
    let visual = length - 0.2;
    if local.length() > visual {
        local = local.normalize() * visual;
    }
    let (Some(entity), Some(weapon_net)) = (
        world.get::<NetEntity>(user).copied(),
        world.get::<NetEntity>(weapon).copied(),
    ) else {
        return;
    };
    let lunge = MeleeLunge {
        entity,
        weapon: weapon_net,
        angle,
        local_pos: local,
        animation: animation.to_owned(),
    };
    let attacker_session = world.get::<astrocore_net::Actor>(user).map(|a| a.session);
    let sessions: Vec<Entity> = world
        .query::<(Entity, &Session)>()
        .iter(world)
        .map(|(e, _)| e)
        .filter(|s| Some(*s) != attacker_session)
        .collect();
    for session in sessions {
        world.send_net_event(NetTarget::Session(session), &lunge);
    }
}

/// Смена урона и звуков переключаемого оружия (`OnItemToggle`).
fn on_item_toggle(world: &mut World, uid: Entity, event: &mut ItemToggled) {
    let (Some(mut toggle), Some(mut weapon)) = (
        world.get::<ItemToggleMeleeWeapon>(uid).cloned(),
        world.get::<MeleeWeapon>(uid).cloned(),
    ) else {
        return;
    };
    if event.activated {
        if let Some(damage) = toggle.activated_damage.clone() {
            toggle
                .deactivated_damage
                .get_or_insert_with(|| weapon.damage.clone());
            weapon.damage = damage;
        }
        weapon.hit_sound = toggle.activated_sound_on_hit.clone();
        if let Some(sound) = toggle.activated_sound_on_hit_no_damage.clone() {
            toggle
                .deactivated_sound_on_hit_no_damage
                .get_or_insert_with(|| weapon.no_damage_sound.clone());
            weapon.no_damage_sound = sound;
        }
        if let Some(sound) = toggle.activated_sound_on_swing.clone() {
            toggle
                .deactivated_sound_on_swing
                .get_or_insert_with(|| weapon.swing_sound.clone());
            weapon.swing_sound = sound;
        }
        if toggle.deactivated_secret {
            weapon.hidden = false;
        }
    } else {
        if let Some(damage) = toggle.deactivated_damage.clone() {
            weapon.damage = damage;
        }
        weapon.hit_sound = toggle.deactivated_sound_on_hit.clone();
        if let Some(sound) = toggle.deactivated_sound_on_hit_no_damage.clone() {
            weapon.no_damage_sound = sound;
        }
        if let Some(sound) = toggle.deactivated_sound_on_swing.clone() {
            weapon.swing_sound = sound;
        }
        if toggle.deactivated_secret {
            weapon.hidden = true;
        }
    }
    world.entity_mut(uid).insert((toggle, weapon));
}

/// Строки брони (`GetArmorExamine`): проценты защиты и вычет по типам.
fn armor_lines(world: &World, modifiers: &DamageModifierSet) -> Vec<String> {
    let mut lines = vec![loc(world, "armor-examine", &[])];
    for (kind, coefficient) in &modifiers.coefficients {
        let name = loc(
            world,
            &format!("armor-damage-type-{}", kind.to_lowercase()),
            &[],
        );
        let value = ((1.0 - coefficient) * 100.0 * 10.0).round() / 10.0;
        lines.push(loc(
            world,
            "armor-coefficient-value",
            &[("type", name.into()), ("value", value.into())],
        ));
    }
    for (kind, reduction) in &modifiers.flat_reductions {
        let name = loc(
            world,
            &format!("armor-damage-type-{}", kind.to_lowercase()),
            &[],
        );
        lines.push(loc(
            world,
            "armor-reduction-value",
            &[("type", name.into()), ("value", (*reduction).into())],
        ));
    }
    lines
}

fn resolve(world: &World, net: Option<NetEntity>) -> Option<Entity> {
    world.get_resource::<NetEntities>()?.entity(net?)
}

fn coordinates((map, position, z): (MapId, Vec2, i16)) -> MapCoordinates {
    MapCoordinates { map, position, z }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<MeleeBatteryHitsLeft>();
    world.register_net_serde::<MeleeBatteryHitsLeft>();
    world.subscribe::<MeleeBatteryHitsLeft, Examined>(|world, uid, event| {
        let Some(component) = world.get::<MeleeBatteryHitsLeft>(uid).cloned() else {
            return;
        };
        // Как в SS14 (`GetRemainingUses`): цена 0 — ноль ударов; заряд только своей батареи.
        let count = if component.hit_power_cost <= 0.0
            || world.get::<crate::power::Battery>(uid).is_none()
        {
            0
        } else {
            (crate::battery::charge(world, uid) / component.hit_power_cost) as i64
        };
        let text = loc(
            world,
            &component.examine_text,
            &[
                ("color", component.color.to_hex().into()),
                ("count", count.into()),
            ],
        );
        event.push_markup(text, 0);
    });
    world.subscribe::<MeleeBatteryHitsLeft, astrocore_ecs::MapInit>(|world, uid, _| {
        update_hit_power_cost(world, uid);
    });
    world.register_data_component::<DisarmMalus>();
    world.register_data_component::<DisarmProne>();
    world.register_data_component::<BonusMeleeDamage>();
    world.register_data_component::<BonusMeleeAttackRate>();
    world.register_data_component::<ItemToggleMeleeWeapon>();
    world.register_data_component::<Armor>();
    world.register_net_serde::<Armor>();
    world.register_net_event::<HeavyAttack>();
    world.register_net_event::<DisarmAttack>();
    world.register_net_event::<StopAttack>();
    world.register_net_event::<MeleeLunge>();
    if !side.is_server() {
        return;
    }
    world.subscribe_net_event::<HeavyAttack>(|world, event: &mut NetEvent<HeavyAttack>| {
        let Some(user) = crate::hands::player(world, event.session) else {
            return;
        };
        let Some(weapon) = world.melee_weapon_of(user) else {
            return;
        };
        if resolve(world, Some(event.event.weapon)) != Some(weapon) {
            return;
        }
        let at = coordinates(event.event.coordinates);
        world.attempt_attack(
            user,
            weapon,
            AttackKind::Heavy {
                entities: Vec::new(),
            },
            at,
        );
    });
    world.subscribe_net_event::<DisarmAttack>(|world, event: &mut NetEvent<DisarmAttack>| {
        let Some(user) = crate::hands::player(world, event.session) else {
            return;
        };
        let Some(weapon) = world.melee_weapon_of(user) else {
            return;
        };
        let target = resolve(world, event.event.target);
        let at = coordinates(event.event.coordinates);
        world.attempt_attack(user, weapon, AttackKind::Disarm { target }, at);
    });
    world.subscribe_net_event::<StopAttack>(|world, event: &mut NetEvent<StopAttack>| {
        let Some(user) = crate::hands::player(world, event.session) else {
            return;
        };
        let Some(weapon) = world.melee_weapon_of(user) else {
            return;
        };
        if resolve(world, Some(event.event.weapon)) != Some(weapon) {
            return;
        }
        if let Some(mut component) = world.get_mut::<MeleeWeapon>(weapon)
            && component.attacking
        {
            component.attacking = false;
        }
    });
    // Руки выбрасывают вещь, тогда толчка нет (`HandsSystem.OnDisarmed`, раньше выносливости).
    world.subscribe_ordered::<crate::hands::Hands, Disarmed>(
        astrocore_ecs::Order {
            label: "HandsDisarmed",
            before: &["StaminaDisarmed"],
            after: &[],
        },
        |world, uid, event| {
            if event.handled {
                return;
            }
            if let Some(pulling) = world
                .get::<crate::pulling::Puller>(uid)
                .and_then(|p| p.pulling)
            {
                crate::pulling::PullingWorldExt::try_stop_pull(world, pulling, None);
            }
            let Some(at) = world.map_coordinates(event.target) else {
                return;
            };
            let mut random = crate::random::random(world);
            let distance = 1.0 + 0.5 * random.next_f32();
            let angle = std::f32::consts::TAU * random.next_f32();
            let offset = Angle(angle).to_world_vec() * distance;
            let throw_at = MapCoordinates {
                position: at.position + offset,
                ..at
            };
            if !world.throw_held_item(event.target, throw_at) {
                return;
            }
            event.popup_prefix = "disarm-action-".to_owned();
            event.handled = true;
        },
    );
    // Толчок по выносливости (`SharedStaminaSystem.OnDisarmed`).
    world.subscribe_ordered::<crate::stamina::Stamina, Disarmed>(
        astrocore_ecs::Order {
            label: "StaminaDisarmed",
            before: &[],
            after: &["HandsDisarmed"],
        },
        |world, uid, event| {
            if event.handled {
                return;
            }
            let Some(stamina) = world.get::<crate::stamina::Stamina>(uid).cloned() else {
                return;
            };
            if stamina.critical {
                return;
            }
            let damage = event.push_probability * stamina.crit_threshold;
            crate::stamina::take_stamina_damage(
                world,
                uid,
                damage,
                Some(event.source),
                None,
                true,
                None,
                false,
            );
            event.popup_prefix = "disarm-action-shove-".to_owned();
            event.is_stunned = world
                .get::<crate::stamina::Stamina>(uid)
                .is_some_and(|s| s.critical);
            event.handled = true;
        },
    );
    // Бонусы оружия.
    world.subscribe::<BonusMeleeDamage, GetMeleeDamage>(|world, uid, event| {
        let Some(bonus) = world.get::<BonusMeleeDamage>(uid).cloned() else {
            return;
        };
        if let Some(damage) = &bonus.bonus_damage {
            event.damage = &event.damage + damage;
        }
        if let Some(set) = bonus.damage_modifier_set {
            event.modifiers.push(set);
        }
    });
    world.subscribe::<BonusMeleeDamage, GetHeavyDamageModifier>(|world, uid, event| {
        if let Some(bonus) = world.get::<BonusMeleeDamage>(uid) {
            event.damage_modifier += bonus.heavy_damage_flat_modifier;
            event.multipliers *= bonus.heavy_damage_multiplier;
        }
    });
    world.subscribe::<BonusMeleeAttackRate, GetMeleeAttackRate>(|world, uid, event| {
        if let Some(bonus) = world.get::<BonusMeleeAttackRate>(uid) {
            event.rate += bonus.flat_modifier;
            event.multipliers *= bonus.multiplier;
        }
    });
    world.subscribe::<ItemToggleMeleeWeapon, ItemToggled>(on_item_toggle);
    // Броня надетых вещей (`OnDamageModify` через инвентарь, кроме карманов).
    world.subscribe::<crate::inventory::Inventory, DamageModify>(|world, uid, event| {
        for item in crate::temperature::worn_items(world, uid) {
            if let Some(armor) = world.get::<Armor>(item) {
                event.damage = event.damage.apply_modifier_set(&armor.modifiers);
            }
        }
    });
    // Осмотр брони (`OnArmorVerbExamine`).
    world.subscribe::<Armor, GetVerbs>(|world, uid, event| {
        if event.kind != VerbKind::Examine || !event.can_interact || !event.can_access {
            return;
        }
        let Some(armor) = world.get::<Armor>(uid).cloned() else {
            return;
        };
        if !armor.show_armor_on_examine {
            return;
        }
        let mut examine = ArmorExamine {
            lines: armor_lines(world, &armor.modifiers),
        };
        world.raise(uid, &mut examine);
        let lines = examine.lines;
        let user = event.user;
        let mut verb = Verb::new(
            VerbKind::Examine,
            loc(world, "armor-examinable-verb-text", &[]),
            move |world| {
                crate::health_examinable::send_tooltip(world, user, uid, lines.clone());
            },
        );
        verb.message = Some(loc(world, "armor-examinable-verb-message", &[]));
        verb.icon = Some("Interface/VerbIcons/dot.svg.192dpi.png".into());
        event.verbs.push(verb);
    });
}

#[cfg(test)]
mod tests;
