//! Лучевое оружие (хитскан): луч от стрелка до первой преграды по маске, урон, урон
//! выносливости и поджог попавшему, звук попадания, след луча клиентам (вспышка у ствола,
//! луч, вспышка попадания). Образец — `HitscanBasicRaycastSystem`, `HitscanBasicDamageSystem`,
//! `HitscanBasicEffectsSystem`, `HitscanStunSystem`, `HitscanIgniteSystem`, `HitscanEvents`,
//! компоненты `Hitscan*` SS14 @ 2f4a2aad. След рисует клиент (`guns_view.rs`, ADR-0020).
//!
//! Отражение — `HitscanReflectSystem` (сам отражатель — `reflect.rs`). Нет пока красной
//! вспышки попадания.

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{EventWorldExt, LifecycleWorldExt, RegistryWorldExt};
use astrocore_map::{ContainerWorldExt, MapWorldExt, TransformWorldExt};
use astrocore_math::{Angle, Color, Vec2};
use astrocore_net::{NetEntity, NetEventWorldExt, NetTarget};
use astrocore_physics::{CollisionGroups, Ray, RayWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::damage::{DamageSpecifier, DamageableWorldExt};
use crate::guns::HitscanTrace;

/// Боеприпас-луч (`HitscanAmmoComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct HitscanAmmo {}

fn twenty() -> f32 {
    20.0
}
fn opaque() -> CollisionGroups {
    CollisionGroups(astrocore_physics::group_bits("Opaque").unwrap_or(0))
}

/// Луч до первой преграды (`HitscanBasicRaycastComponent`).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HitscanBasicRaycast {
    #[serde(default = "twenty")]
    pub max_distance: f32,
    #[serde(default = "opaque")]
    pub collision_mask: CollisionGroups,
}

/// Урон луча (`HitscanBasicDamageComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HitscanBasicDamage {
    pub damage: DamageSpecifier,
}

fn ten() -> f32 {
    10.0
}

/// Урон выносливости луча (`HitscanStaminaDamageComponent`).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HitscanStaminaDamage {
    #[serde(default = "ten")]
    pub stamina_damage: f32,
}

fn red() -> Option<Color> {
    Some(Color::rgba(1.0, 0.0, 0.0, 1.0))
}

/// Звук и вспышка попадания (`HitscanBasicEffectsComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HitscanBasicEffects {
    #[serde(default = "red")]
    pub hit_color: Option<Color>,
    #[serde(default)]
    pub sound: Option<SoundSpecifier>,
    #[serde(default)]
    pub force_sound: bool,
}

/// Спрайт следа (`SpriteSpecifier.Rsi`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RsiState {
    pub sprite: String,
    pub state: String,
}

/// След луча (`HitscanBasicVisualsComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HitscanBasicVisuals {
    #[serde(default)]
    pub muzzle_flash: Option<RsiState>,
    #[serde(default)]
    pub travel_flash: Option<RsiState>,
    #[serde(default)]
    pub impact_flash: Option<RsiState>,
}

fn quarter() -> f32 {
    0.25
}
fn one() -> f32 {
    1.0
}

/// Поджог лучом (`HitscanIgniteComponent`).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HitscanIgnite {
    #[serde(default = "quarter")]
    pub ignite_chance: f32,
    #[serde(default = "one")]
    pub fire_stacks: f32,
}

fn energy() -> crate::reflect::ReflectType {
    crate::reflect::ReflectType::ENERGY
}
fn three() -> u32 {
    3
}

/// Луч отражается (`HitscanReflectComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HitscanReflect {
    #[serde(default = "energy")]
    pub reflective_type: crate::reflect::ReflectType,
    #[serde(default = "three")]
    pub max_reflections: u32,
    #[serde(default)]
    pub current_reflections: u32,
}

/// Что известно о выстреле (`HitscanRaycastFiredData`).
#[derive(Debug, Clone, Copy)]
pub struct HitscanRaycastFiredData {
    pub shot_direction: Vec2,
    pub hit_entity: Option<Entity>,
    pub gun: Entity,
    pub hitscan: Entity,
    pub shooter: Option<Entity>,
}

/// Перед попаданием (`AttemptHitscanRaycastFiredEvent`). На луче.
#[derive(Debug, Clone, Copy)]
pub struct AttemptHitscanRaycastFired {
    pub data: HitscanRaycastFiredData,
    pub cancelled: bool,
}

/// Луч выпущен (`HitscanRaycastFiredEvent`). На луче.
#[derive(Debug, Clone, Copy)]
pub struct HitscanRaycastFired {
    pub data: HitscanRaycastFiredData,
}

/// Луч попал (`HitscanRaycastStrikeEvent`). На цели.
#[derive(Debug, Clone, Copy)]
pub struct HitscanRaycastStrike {
    pub data: HitscanRaycastFiredData,
}

/// Луч нанёс урон (`HitscanDamageDealtEvent`). На луче.
#[derive(Debug, Clone)]
pub struct HitscanDamageDealt {
    pub target: Entity,
    pub damage_dealt: DamageSpecifier,
}

/// Кусок следа: точка, угол, спрайт, длина.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HitscanSprite {
    /// Гриду или карте — относительно сетевой сущности.
    pub parent: NetEntity,
    pub position: Vec2,
    pub angle: Angle,
    pub sprite: RsiState,
    pub distance: f32,
}

/// След луча (`SharedGunSystem.HitscanEvent`). Сервер → клиенты.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HitscanEffect {
    pub sprites: Vec<HitscanSprite>,
}

/// Угол вектора по оси X (`Vector2.ToAngle` Robust).
fn to_angle(vec: Vec2) -> f32 {
    vec.y.atan2(vec.x)
}

fn on_hitscan_fired(world: &mut World, hitscan: Entity, event: &mut HitscanTrace) {
    let Some(component) = world.get::<HitscanBasicRaycast>(hitscan).copied() else {
        return;
    };
    let shooter = event.shooter.unwrap_or(event.gun);
    let Some(from) = world.to_map_coordinates(event.from) else {
        return;
    };
    let ray = Ray {
        origin: from,
        direction: event.shot_direction,
        max_distance: component.max_distance,
        mask: component.collision_mask,
    };
    let hits = world.intersect_ray(ray, &|e| e == shooter, false);
    // Из контейнера — первое на пути; иначе первое пущенное в цель или не требующее
    // прицела (лежачих луч пролетает).
    let result = if world.is_in_container_or_nested(shooter) {
        hits.first().cloned()
    } else {
        hits.iter()
            .find(|hit| {
                Some(hit.entity) == event.target
                    || !world
                        .get::<crate::projectiles::RequireProjectileTarget>(hit.entity)
                        .is_some_and(|r| r.active)
            })
            .cloned()
    };
    let distance = result
        .as_ref()
        .map_or(component.max_distance, |h| h.distance);
    fire_effects(
        world,
        event.from,
        distance,
        to_angle(event.shot_direction),
        hitscan,
    );
    if let Some(hit) = &result {
        let shooter_name = astrocore_loc::EntityNameWorldExt::entity_name(world, shooter);
        let target_name = astrocore_loc::EntityNameWorldExt::entity_name(world, hit.entity);
        let gun_name = astrocore_loc::EntityNameWorldExt::entity_name(world, event.gun);
        add_admin_log(
            world,
            LogType::HitScanHit,
            LogImpact::Medium,
            &format!("{shooter_name} hit {target_name} using {gun_name}."),
            &[],
            &[],
        );
    }
    let data = HitscanRaycastFiredData {
        shot_direction: event.shot_direction,
        gun: event.gun,
        hitscan,
        shooter: event.shooter,
        hit_entity: result.map(|h| h.entity),
    };
    let mut attempt = AttemptHitscanRaycastFired {
        data,
        cancelled: false,
    };
    world.raise(hitscan, &mut attempt);
    if attempt.cancelled {
        return;
    }
    world.raise(hitscan, &mut HitscanRaycastFired { data });
    if let Some(hit) = data.hit_entity {
        world.raise(hit, &mut HitscanRaycastStrike { data });
    }
}

/// След луча клиентам (`FireEffects`).
fn fire_effects(
    world: &mut World,
    from: astrocore_map::EntityCoordinates,
    distance: f32,
    shot_angle: f32,
    hitscan: Entity,
) {
    if distance == 0.0 {
        return;
    }
    let Some(visuals) = world.get::<HitscanBasicVisuals>(hitscan).cloned() else {
        return;
    };
    let Some(map_from) = world.to_map_coordinates(from) else {
        return;
    };
    // Относительно грида или карты стрелка.
    let Some(base) = world.snap_to_grid_or_map(map_from) else {
        return;
    };
    let parent_rotation = world
        .world_transform(base.parent)
        .map_or(0.0, |t| t.rotation.0);
    let Some(parent) = world.get::<NetEntity>(base.parent).copied() else {
        return;
    };
    let angle = shot_angle - parent_rotation;
    let direction = Vec2::new(angle.cos(), angle.sin());
    let mut sprites = Vec::new();
    if distance >= 1.0 {
        if let Some(sprite) = visuals.muzzle_flash {
            sprites.push(HitscanSprite {
                parent,
                position: base.position + direction / 2.0,
                angle: Angle(angle),
                sprite,
                distance: 1.0,
            });
        }
        if let Some(sprite) = visuals.travel_flash {
            sprites.push(HitscanSprite {
                parent,
                position: base.position + direction * (distance + 0.5) / 2.0,
                angle: Angle(angle),
                sprite,
                distance: distance - 1.5,
            });
        }
    }
    if let Some(sprite) = visuals.impact_flash {
        // Как в SS14: угол вспышки попадания — `FlipPositive` (развёрнут на π и в [0, 2π)).
        let flipped = (angle + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU);
        sprites.push(HitscanSprite {
            parent,
            position: base.position + direction * distance,
            angle: Angle(flipped),
            sprite,
            distance: 1.0,
        });
    }
    if sprites.is_empty() {
        return;
    }
    let event = HitscanEffect { sprites };
    for session in crate::popups::sessions_seeing(world, map_from) {
        world.send_net_event(NetTarget::Session(session), &event);
    }
}

fn on_basic_damage(world: &mut World, hitscan: Entity, event: &mut HitscanRaycastFired) {
    let Some(target) = event.data.hit_entity else {
        return;
    };
    let Some(damage) = world
        .get::<HitscanBasicDamage>(hitscan)
        .map(|d| d.damage.clone())
    else {
        return;
    };
    let dealt = world.change_damage(target, &damage, false, true, Some(event.data.gun));
    if dealt.is_empty() {
        return;
    }
    world.raise(
        hitscan,
        &mut HitscanDamageDealt {
            target,
            damage_dealt: dealt,
        },
    );
}

/// Звук попадания: по типу урона цели, иначе оружия (`PlayImpactSound`).
fn on_damage_dealt(world: &mut World, hitscan: Entity, event: &mut HitscanDamageDealt) {
    let Some(effects) = world.get::<HitscanBasicEffects>(hitscan).cloned() else {
        return;
    };
    if !world.is_alive(event.target) {
        return;
    }
    play_impact_sound(
        world,
        event.target,
        Some(&event.damage_dealt),
        effects.sound.as_ref(),
        effects.force_sound,
    );
}

/// Звук попадания (`GunSystem.PlayImpactSound`).
pub fn play_impact_sound(
    world: &mut World,
    target: Entity,
    damage: Option<&DamageSpecifier>,
    weapon_sound: Option<&SoundSpecifier>,
    force_weapon_sound: bool,
) {
    let mut played = false;
    if !force_weapon_sound
        && let Some(damage) = damage.filter(|d| d.total().float() > 0.0)
        && let Some(sounds) = world
            .get::<crate::damage_other_on_hit::RangedDamageSound>(target)
            .cloned()
        && let Some(kind) = crate::damage_other_on_hit::highest_damage_sound(world, damage)
    {
        let sound = sounds
            .sound_types
            .as_ref()
            .and_then(|s| s.get(&kind))
            .or_else(|| sounds.sound_groups.as_ref().and_then(|s| s.get(&kind)))
            .cloned();
        if let Some(sound) = sound {
            let base = sound.params();
            let params = astrocore_audio::AudioParams {
                variation: Some(0.05),
                ..base
            };
            world.play_entity(&sound.with_params(params), target, None);
            played = true;
        }
    }
    if !played && let Some(sound) = weapon_sound {
        world.play_entity(sound, target, None);
    }
}

/// Отразиться от цели (`HitscanReflectSystem.OnHitscanHit`): новый луч от неё.
fn on_reflect_attempt(world: &mut World, hitscan: Entity, event: &mut AttemptHitscanRaycastFired) {
    let Some(reflect) = world.get::<HitscanReflect>(hitscan).cloned() else {
        return;
    };
    let data = event.data;
    let Some(hit) = data.hit_entity else {
        return;
    };
    if reflect.reflective_type.0 == 0 || reflect.current_reflections >= reflect.max_reflections {
        return;
    }
    let Some(direction) = crate::reflect::hitscan_reflect_attempt(
        world,
        hit,
        data.shooter.unwrap_or(data.gun),
        data.gun,
        reflect.reflective_type,
        data.shot_direction,
    ) else {
        return;
    };
    if let Some(mut reflect) = world.get_mut::<HitscanReflect>(hitscan) {
        reflect.current_reflections += 1;
    }
    event.cancelled = true;
    let Some(from) = world.coordinates(hit) else {
        return;
    };
    world.raise(
        hitscan,
        &mut HitscanTrace {
            from,
            shot_direction: direction,
            gun: data.gun,
            shooter: Some(hit),
            target: None,
        },
    );
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<HitscanAmmo>();
    world.register_data_component::<HitscanBasicRaycast>();
    world.register_data_component::<HitscanBasicDamage>();
    world.register_data_component::<HitscanStaminaDamage>();
    world.register_data_component::<HitscanBasicEffects>();
    world.register_data_component::<HitscanBasicVisuals>();
    world.register_data_component::<HitscanIgnite>();
    world.register_data_component::<HitscanReflect>();
    world.register_net_event::<HitscanEffect>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<HitscanBasicRaycast, HitscanTrace>(on_hitscan_fired);
    world.subscribe::<HitscanReflect, AttemptHitscanRaycastFired>(on_reflect_attempt);
    world.subscribe::<HitscanBasicDamage, HitscanRaycastFired>(on_basic_damage);
    world.subscribe::<HitscanBasicEffects, HitscanDamageDealt>(on_damage_dealt);
    world.subscribe::<HitscanStaminaDamage, HitscanRaycastFired>(|world, hitscan, event| {
        let Some(target) = event.data.hit_entity else {
            return;
        };
        let Some(amount) = world
            .get::<HitscanStaminaDamage>(hitscan)
            .map(|s| s.stamina_damage)
        else {
            return;
        };
        let source = event.data.shooter.unwrap_or(event.data.gun);
        crate::stamina::take_stamina_damage(
            world,
            target,
            amount,
            Some(source),
            None,
            true,
            None,
            false,
        );
    });
    world.subscribe::<HitscanIgnite, HitscanRaycastFired>(|world, hitscan, event| {
        let Some(target) = event.data.hit_entity else {
            return;
        };
        let Some(ignite) = world.get::<HitscanIgnite>(hitscan).copied() else {
            return;
        };
        if !crate::random::random(world).prob(ignite.ignite_chance) {
            return;
        }
        if world.get::<crate::flammable::Flammable>(target).is_some() {
            crate::flammable::adjust_fire_stacks(world, target, ignite.fire_stacks, true);
        }
    });
}

#[cfg(test)]
mod tests;
