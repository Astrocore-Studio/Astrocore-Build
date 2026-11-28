//! Огнестрел на клиенте: пока в режиме боя зажата кнопка стрельбы, серверу уходят просьбы
//! выстрелить в точку под курсором; кнопку отпустили — «перестал стрелять». Вспышка у
//! ствола — сущность мира клиента из прототипа (ADR-0020): идёт за оружием и гаснет.
//! Образец — `GunSystem` клиента (`Update`, `CreateEffect`), `TrackUserComponent`,
//! `TimedDespawnSystem` SS14 @ 2f4a2aad.
//!
//! Клиент не знает времени сервера, поэтому просьбы идут с темпом оружия, а лишние сервер
//! отклоняет (в SS14 клиент сверяется с предсказанным `NextFire`). Удержание стреляет и в
//! одиночном режиме, если включено `control.hold_to_attack_ranged`. Цель под курсором не
//! выбирается (`GetBestTarget`), подсветки света вспышки нет. Вид магазина на спрайте оружия
//! и стреляных гильз — `GunSystem.MagazineVisuals`, `GunSystem.SpentAmmo`. След луча — сущности
//! `HitscanEffect` (`OnHitscan`): кусок виден, пока идёт анимация (0.48 с), потом скрыт до
//! исчезновения сущности.

use astrocore_client::{Cursor, Game, Sprite};
use astrocore_console::{CVarDef, CVarFlags, ConfigWorldExt};
use astrocore_ecs::{ComponentInit, EventWorldExt, LifecycleWorldExt};
use astrocore_input::{BoundKeyState, InputWorldExt, functions};
use astrocore_map::{MapWorldExt, SpawnWorldExt, TransformWorldExt};
use astrocore_math::{Angle, Vec2};
use astrocore_net::{
    AppearanceChange, AppearanceValue, AppearanceWorldExt, ClientNet, NetEntities, NetEntity,
    NetEvent, NetEventWorldExt,
};
use bevy::prelude::*;
use bevy_ecs::entity::Entity as GameEntity;
use bevy_ecs::world::World as GameWorld;

use crate::combat::CombatWorldExt;
use crate::gun_ammo::{AMMO_COUNT, AMMO_MAX, AMMO_SPENT, MagazineVisuals, SpentAmmoVisuals};
use crate::gun_magazine::AMMO_MAG_LOADED;
use crate::guns::{Gun, MuzzleFlash, RequestShoot, RequestStopShoot, try_get_gun};
use crate::hitscan::HitscanEffect;
use crate::projectiles::{ImpactEffect, TimedDespawn};

/// Удержание кнопки стреляет и одиночным (`ControlHoldToAttackRanged`).
pub const HOLD_TO_ATTACK_RANGED: CVarDef<bool> = CVarDef::new(
    "control.hold_to_attack_ranged",
    false,
    CVarFlags::CLIENTONLY.union(CVarFlags::ARCHIVE),
    "Удержание кнопки стреляет и в одиночном режиме",
);

/// Зажаты ли кнопки стрельбы. Ресурс мира клиента.
#[derive(bevy_ecs::resource::Resource, Debug, Default)]
struct GunInput {
    use_down: bool,
    secondary_down: bool,
    /// Когда ушла прошлая просьба, с часов клиента.
    last_request: f64,
}

/// Эффект идёт за сущностью (`TrackUserComponent`). Компонент мира клиента.
#[derive(bevy_ecs::component::Component, Debug, Clone, Copy)]
struct TrackUser {
    user: GameEntity,
    offset: Vec2,
}

/// Вспышка гаснет за время жизни. Компонент мира клиента.
#[derive(bevy_ecs::component::Component, Debug, Clone, Copy)]
struct Fade {
    lifetime: f32,
    elapsed: f32,
}

fn request_shots(time: Res<Time>, cursor: Res<Cursor>, mut game: ResMut<Game>) {
    let world = &mut game.0;
    let Some(player) = world.get_resource::<ClientNet>().and_then(|n| n.attached) else {
        return;
    };
    if !world.is_in_combat_mode(player) {
        return;
    }
    let Some(gun) = try_get_gun(world, player) else {
        return;
    };
    let (Some(component), Some(gun_net)) = (
        world.get::<Gun>(gun).cloned(),
        world.get::<NetEntity>(gun).copied(),
    ) else {
        return;
    };
    let (use_down, secondary_down, last) = world
        .get_resource::<GunInput>()
        .map_or((false, false, 0.0), |i| {
            (i.use_down, i.secondary_down, i.last_request)
        });
    let down = if component.use_key {
        use_down
    } else {
        secondary_down
    };
    if !down && !component.burst_activated {
        if component.shot_counter != 0 {
            world.send_net_event_to_server(&RequestStopShoot { gun: gun_net });
        }
        return;
    }
    let (Some(mouse), Some(at)) = (cursor.world, world.map_coordinates(player)) else {
        return;
    };
    // Не чаще темпа оружия (очередь — своим темпом).
    let rate = if component.burst_activated {
        component.burst_fire_rate
    } else {
        component.fire_rate_modified
    };
    let clock = time.elapsed_secs_f64();
    if rate > 0.0 && clock - last < 1.0 / f64::from(rate) {
        return;
    }
    if let Some(mut input) = world.get_resource_mut::<GunInput>() {
        input.last_request = clock;
    }
    let continuous = world.cvar(&HOLD_TO_ATTACK_RANGED);
    world.send_net_event_to_server(&RequestShoot {
        gun: gun_net,
        coordinates: (at.map, mouse, at.z),
        target: None,
        continuous,
    });
}

/// Вспышка у ствола (`CreateEffect`).
fn on_muzzle_flash(world: &mut GameWorld, event: &mut NetEvent<MuzzleFlash>) {
    let Some(gun) = world
        .get_resource::<NetEntities>()
        .and_then(|all| all.entity(event.event.uid))
    else {
        return;
    };
    let Some(at) = world.map_coordinates(gun) else {
        return;
    };
    let Some(place) = world.snap_to_grid_or_map(at) else {
        return;
    };
    let Ok(effect) = world.spawn_attached(&event.event.prototype, place) else {
        return;
    };
    let parent_rotation = world
        .parent(effect)
        .and_then(|p| world.world_transform(p))
        .map_or(0.0, |t| t.rotation.0);
    let _ = world.set_local_rotation(effect, Angle(event.event.angle.0 - parent_rotation));
    let lifetime = world
        .get::<TimedDespawn>(effect)
        .map_or(0.4, |d| d.lifetime);
    world.entity_mut(effect).insert((
        TrackUser {
            user: gun,
            offset: Vec2::new(0.5, 0.0),
        },
        Fade {
            lifetime,
            elapsed: 0.0,
        },
    ));
}

/// Прототип следа луча (`GunSystem.HitscanProto`).
const HITSCAN_PROTO: &str = "HitscanEffect";
/// Длина анимации следа, с (`hitscan-effect`).
const HITSCAN_FLICK: f32 = 0.48;
const EFFECT_LAYER: &str = "enum.EffectLayers.Unshaded";

/// След луча виден до конца анимации. Компонент мира клиента.
#[derive(bevy_ecs::component::Component, Debug, Clone, Copy)]
struct Flick {
    left: f32,
}

/// След луча (`OnHitscan`): по сущности на кусок, растянутой на длину.
fn on_hitscan(world: &mut GameWorld, event: &mut NetEvent<HitscanEffect>) {
    for piece in event.event.sprites.clone() {
        let Some(parent) = world
            .get_resource::<NetEntities>()
            .and_then(|all| all.entity(piece.parent))
        else {
            continue;
        };
        let coordinates = astrocore_map::EntityCoordinates::new(parent, piece.position);
        let Ok(effect) = world.spawn_attached(HITSCAN_PROTO, coordinates) else {
            continue;
        };
        let _ = world.set_local_rotation(effect, piece.angle);
        if let Some(mut sprite) = world.get_mut::<Sprite>(effect)
            && let Some(index) = sprite.layer_index(EFFECT_LAYER)
        {
            let layer = &mut sprite.layers[index];
            layer.sprite = Some(piece.sprite.sprite.clone());
            layer.state = Some(piece.sprite.state.clone());
            layer.scale = Vec2::new(piece.distance, 1.0);
            layer.visible = true;
        }
        world.entity_mut(effect).insert(Flick {
            left: HITSCAN_FLICK,
        });
    }
}

/// Эффект попадания снаряда (`ImpactEffectEvent`).
fn on_impact(world: &mut GameWorld, event: &mut NetEvent<ImpactEffect>) {
    let Some(parent) = world
        .get_resource::<NetEntities>()
        .and_then(|all| all.entity(event.event.parent))
    else {
        return;
    };
    let coordinates = astrocore_map::EntityCoordinates::new(parent, event.event.position);
    let _ = world.spawn_attached(&event.event.prototype, coordinates);
}

/// Эффекты идут за оружием, гаснут и исчезают (`UpdateEffects`, `TimedDespawn`).
fn update_effects(time: Res<Time>, mut game: ResMut<Game>) {
    let world = &mut game.0;
    let dt = time.delta_secs();
    let tracked: Vec<(GameEntity, TrackUser)> = world
        .query::<(GameEntity, &TrackUser)>()
        .iter(world)
        .map(|(e, t)| (e, *t))
        .collect();
    for (effect, track) in tracked {
        if !world.is_alive(track.user) {
            continue;
        }
        let Some(user) = world.world_transform(track.user) else {
            continue;
        };
        let mut position = user.position;
        if track.offset != Vec2::ZERO
            && let Some(own) = world.world_transform(effect)
        {
            position += own.rotation.rotate(track.offset);
        }
        let _ = world.set_world_position(effect, position);
    }
    let fading: Vec<(GameEntity, Fade)> = world
        .query::<(GameEntity, &Fade)>()
        .iter(world)
        .map(|(e, f)| (e, *f))
        .collect();
    for (effect, mut fade) in fading {
        fade.elapsed += dt;
        world.entity_mut(effect).insert(fade);
        if let Some(mut sprite) = world.get_mut::<Sprite>(effect) {
            sprite.color.a = (1.0 - fade.elapsed / fade.lifetime.max(f32::EPSILON)).max(0.0);
        }
    }
    let flicks: Vec<(GameEntity, Flick)> = world
        .query::<(GameEntity, &Flick)>()
        .iter(world)
        .map(|(e, f)| (e, *f))
        .collect();
    for (effect, mut flick) in flicks {
        flick.left -= dt;
        if flick.left > 0.0 {
            world.entity_mut(effect).insert(flick);
            continue;
        }
        world.entity_mut(effect).remove::<Flick>();
        if let Some(mut sprite) = world.get_mut::<Sprite>(effect)
            && let Some(index) = sprite.layer_index(EFFECT_LAYER)
        {
            sprite.layers[index].visible = false;
        }
    }
    // Время жизни — только у своих сущностей: сетевые удаляет сервер.
    let expired: Vec<GameEntity> = world
        .query_filtered::<(GameEntity, &mut TimedDespawn), bevy_ecs::query::Without<NetEntity>>()
        .iter_mut(world)
        .filter_map(|(e, mut d)| {
            d.lifetime -= dt;
            (d.lifetime <= 0.0).then_some(e)
        })
        .collect();
    for effect in expired {
        world.delete_entity(effect);
    }
}

// Вид магазина и гильз.

fn int(world: &GameWorld, entity: GameEntity, key: &str) -> Option<i64> {
    match world.appearance(entity, key)? {
        AppearanceValue::Int(value) => Some(*value),
        _ => None,
    }
}

const MAG_LAYER: &str = "enum.GunVisualLayers.Mag";
const MAG_UNSHADED_LAYER: &str = "enum.GunVisualLayers.MagUnshaded";

fn set_layer(sprite: &mut Sprite, key: &str, visible: bool, state: Option<String>) {
    if let Some(index) = sprite.layer_index(key) {
        sprite.layers[index].visible = visible;
        if let Some(state) = state {
            sprite.layers[index].state = Some(state);
        }
    }
}

/// Магазин на спрайте (`OnMagazineVisualsInit`, `OnMagazineVisualsChange`).
fn update_magazine(world: &mut GameWorld, entity: GameEntity, init: bool) {
    let Some(visuals) = world.get::<MagazineVisuals>(entity).cloned() else {
        return;
    };
    let Some(mut sprite) = world.get::<Sprite>(entity).cloned() else {
        return;
    };
    let state = visuals.mag_state.clone().unwrap_or_default();
    if init {
        let last = visuals.mag_steps - 1;
        set_layer(
            &mut sprite,
            MAG_LAYER,
            false,
            Some(format!("{state}-{last}")),
        );
        set_layer(
            &mut sprite,
            MAG_UNSHADED_LAYER,
            false,
            Some(format!("{state}-unshaded-{last}")),
        );
    } else {
        let loaded = !matches!(
            world.appearance(entity, AMMO_MAG_LOADED),
            Some(AppearanceValue::Bool(false))
        );
        if loaded {
            let capacity = int(world, entity, AMMO_MAX).unwrap_or(i64::from(visuals.mag_steps));
            let current = int(world, entity, AMMO_COUNT).unwrap_or(i64::from(visuals.mag_steps));
            let step = crate::temperature::round_to_levels(
                current as f64,
                capacity as f64,
                visuals.mag_steps,
            );
            if step == 0 && !visuals.zero_visible {
                set_layer(&mut sprite, MAG_LAYER, false, None);
                set_layer(&mut sprite, MAG_UNSHADED_LAYER, false, None);
            } else {
                set_layer(
                    &mut sprite,
                    MAG_LAYER,
                    true,
                    Some(format!("{state}-{step}")),
                );
                set_layer(
                    &mut sprite,
                    MAG_UNSHADED_LAYER,
                    true,
                    Some(format!("{state}-unshaded-{step}")),
                );
            }
        } else {
            set_layer(&mut sprite, MAG_LAYER, false, None);
            set_layer(&mut sprite, MAG_UNSHADED_LAYER, false, None);
        }
    }
    if let Some(mut current) = world.get_mut::<Sprite>(entity)
        && *current != sprite
    {
        *current = sprite;
    }
}

/// Стреляная гильза (`OnSpentAmmoAppearance`): слой `Tip` убирается.
fn update_spent(world: &mut GameWorld, entity: GameEntity) {
    let Some(visuals) = world.get::<SpentAmmoVisuals>(entity).cloned() else {
        return;
    };
    let Some(AppearanceValue::Bool(spent)) = world.appearance(entity, AMMO_SPENT).cloned() else {
        return;
    };
    let state = if spent {
        if visuals.suffix {
            format!("{}-spent", visuals.state)
        } else {
            "spent".to_owned()
        }
    } else {
        visuals.state.clone()
    };
    let Some(mut sprite) = world.get::<Sprite>(entity).cloned() else {
        return;
    };
    set_layer(&mut sprite, "enum.AmmoVisualLayers.Base", true, Some(state));
    // Как в SS14: кончик снимается и у целого патрона.
    if let Some(index) = sprite.layer_index("enum.AmmoVisualLayers.Tip") {
        sprite.layers.remove(index);
    }
    if let Some(mut current) = world.get_mut::<Sprite>(entity)
        && *current != sprite
    {
        *current = sprite;
    }
}

/// Кнопки стрельбы и вспышки в мире клиента.
pub(crate) fn install(world: &mut GameWorld) {
    world.init_resource::<GunInput>();
    world.register_cvar(&HOLD_TO_ATTACK_RANGED);
    world.bind_input(crate::interaction::functions::USE, |world, args| {
        if let Some(mut input) = world.get_resource_mut::<GunInput>() {
            input.use_down = args.state == BoundKeyState::Down;
        }
        false
    });
    world.bind_input(functions::USE_SECONDARY, |world, args| {
        if let Some(mut input) = world.get_resource_mut::<GunInput>() {
            input.secondary_down = args.state == BoundKeyState::Down;
        }
        false
    });
    world.subscribe_net_event::<MuzzleFlash>(on_muzzle_flash);
    world.subscribe_net_event::<HitscanEffect>(on_hitscan);
    world.subscribe_net_event::<ImpactEffect>(on_impact);
    world.subscribe::<MagazineVisuals, ComponentInit>(|world, entity, _| {
        update_magazine(world, entity, true);
    });
    world.subscribe::<MagazineVisuals, AppearanceChange>(|world, entity, _| {
        update_magazine(world, entity, false);
    });
    world.subscribe::<SpentAmmoVisuals, AppearanceChange>(|world, entity, _| {
        update_spent(world, entity);
    });
}

/// Стрельба удержанием и эффекты.
pub struct GunsViewPlugin;

impl Plugin for GunsViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (request_shots, update_effects));
    }
}

#[cfg(test)]
mod tests {
    use astrocore_client::SpriteLayer;
    use astrocore_net::Appearance;

    use super::*;

    fn layer(key: &str) -> SpriteLayer {
        SpriteLayer {
            map: vec![key.to_owned()],
            ..Default::default()
        }
    }

    #[test]
    fn casing_turns_spent_and_magazine_follows_ammo() {
        let mut world = GameWorld::new();
        let casing = world
            .spawn((
                Sprite {
                    layers: vec![
                        layer("enum.AmmoVisualLayers.Base"),
                        layer("enum.AmmoVisualLayers.Tip"),
                    ],
                    ..Default::default()
                },
                Appearance::default(),
                SpentAmmoVisuals {
                    suffix: true,
                    state: "base".into(),
                },
            ))
            .id();
        world.set_appearance(casing, AMMO_SPENT, true);
        update_spent(&mut world, casing);
        let sprite = world.get::<Sprite>(casing).unwrap();
        assert_eq!(sprite.layers.len(), 1);
        assert_eq!(sprite.layers[0].state.as_deref(), Some("base-spent"));

        let rifle = world
            .spawn((
                Sprite {
                    layers: vec![layer(MAG_LAYER)],
                    ..Default::default()
                },
                Appearance::default(),
                MagazineVisuals {
                    mag_state: Some("mag".into()),
                    mag_steps: 3,
                    zero_visible: false,
                },
            ))
            .id();
        update_magazine(&mut world, rifle, true);
        assert!(!world.get::<Sprite>(rifle).unwrap().layers[0].visible);
        world.set_appearance(rifle, AMMO_MAG_LOADED, true);
        world.set_appearance(rifle, AMMO_COUNT, 10_i64);
        world.set_appearance(rifle, AMMO_MAX, 30_i64);
        update_magazine(&mut world, rifle, false);
        let mag = &world.get::<Sprite>(rifle).unwrap().layers[0];
        assert!(mag.visible);
        assert_eq!(mag.state.as_deref(), Some("mag-1"));
        // Пустой магазин не виден.
        world.set_appearance(rifle, AMMO_COUNT, 0_i64);
        update_magazine(&mut world, rifle, false);
        assert!(!world.get::<Sprite>(rifle).unwrap().layers[0].visible);
    }
}
