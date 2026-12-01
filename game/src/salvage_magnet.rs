//! Магнит утиля: у станции пять предложений (зёрна: первая половина — круглые, вторая — на
//! единицу больше, «чтобы перемешать крушения и астероиды»), обновляются раз в 3 минуты;
//! по зерну — астероид (вид и руды), космический мусор или крушение (`salvageMap`). Взятое
//! предложение притягивается: файл крушения грузится на временную карту, обломки встают в
//! стороне от грида магнита (по направлению магнита, со сдвигом вбок, дальше — если место
//! занято), держатся 6 минут (за 30 с — объявление), потом удаляются — живые существа с
//! обломков (не сами обломочные и не сидящие в других) остаются в космосе. Объявления — по
//! каналу снабжения. Образец — `SalvageSystem.Magnet`, `SharedSalvageSystem.Magnet`
//! (`GetSalvageOffering`), `SalvageMagnetComponent`, `SalvageMagnetDataComponent`,
//! `SalvageMobRestrictionsComponent`, `SalvageMapPrototype`, `MagnetClaimOfferEvent`,
//! `SalvageMagnetBoundUserInterfaceState`, `SalvageMagnetActivatedEvent` SS14 @ 2f4a2aad.
//!
//! Зерно разворачивается нашим генератором (`GameRandom`), а не `System.Random`: те же зёрна
//! дают другие предложения, чем в SS14, но сервер и клиент видят одно и то же. Место для
//! обломков проверяется по описанному прямоугольнику повёрнутой рамки. Окно отвечает и при
//! открытии (в SS14 — только при появлении магнита и смене предложений).
//!
//! Астероиды и мусор строит генератор подземелий (`procedural`).
//!
//! Как в SS14: осколки обломков не добавляются к ним (`OnMagnetTargetSplit` слушает
//! `SalvageMagnetTargetComponent`, который никто не ставит).

use std::collections::BTreeMap;

use astrocore_data::DataNode;
use astrocore_ecs::{
    ComponentStartup, EventWorldExt, GameTime, GameWorldExt, LifecycleWorldExt, MapInit, MetaData,
    RegistryWorldExt, Update,
};
use astrocore_map::{
    AnchorStateChanged, EntityCoordinates, Map, MapWorldExt, Transform, TransformWorldExt,
};
use astrocore_math::{Angle, Box2, Vec2};
use astrocore_prototypes::Prototypes;
use astrocore_ui::{BoundUiMessage, BoundUiOpened, UiWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::docking::Placement;
use crate::examine::loc;
use crate::mobs::{MobState, MobStateComponent};
use crate::random::GameRandom;

/// Окно магнита (`SalvageMagnetUiKey.Key`).
pub const UI_KEY: &str = "enum.SalvageMagnetUiKey.Key";
/// Канал объявлений (`MagnetChannel`).
const MAGNET_CHANNEL: &str = "Supply";

/// Виды астероидов (`_asteroidConfigs`).
pub const ASTEROID_CONFIGS: [&str; 4] = [
    "BlobAsteroid",
    "ClusterAsteroid",
    "SpindlyAsteroid",
    "SwissCheeseAsteroid",
];
/// Виды мусора (`_debrisConfigs`).
pub const DEBRIS_CONFIGS: [&str; 1] = ["ChunkDebris"];
/// Веса руд астероида (`_asteroidOreWeights`).
const ASTEROID_ORE_WEIGHTS: &str = "AsteroidOre";

fn sixty_four() -> f32 {
    64.0
}
fn sixteen() -> f32 {
    16.0
}

/// Магнит (`SalvageMagnetComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SalvageMagnet {
    #[serde(default = "sixty_four")]
    pub magnet_spawn_distance: f32,
    #[serde(default = "sixteen")]
    pub lateral_offset: f32,
}

fn six_minutes() -> f64 {
    360.0
}
fn three_minutes() -> f64 {
    180.0
}
fn five() -> usize {
    5
}

/// Магнит станции (`SalvageMagnetDataComponent`). Времена — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SalvageMagnetData {
    /// Притянутые гриды.
    #[serde(skip)]
    pub active_entities: Option<Vec<Entity>>,
    #[serde(default)]
    pub end_time: Option<f64>,
    #[serde(default)]
    pub next_offer: f64,
    #[serde(
        default = "six_minutes",
        deserialize_with = "crate::signal_timer::seconds"
    )]
    pub active_time: f64,
    #[serde(
        default = "three_minutes",
        deserialize_with = "crate::signal_timer::seconds"
    )]
    pub offer_cooldown: f64,
    #[serde(default)]
    pub offered: Vec<i32>,
    #[serde(default = "five")]
    pub offer_count: usize,
    #[serde(default)]
    pub active_seed: i32,
    #[serde(default)]
    pub announced: bool,
}

/// Существо обломков: исчезает с ними (`SalvageMobRestrictionsComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SalvageMobRestrictions {
    #[serde(skip)]
    pub linked_entity: Option<Entity>,
}

/// Предложение магнита (`ISalvageMagnetOffering`).
#[derive(Debug, Clone, PartialEq)]
pub enum SalvageMagnetOffering {
    /// Астероид (`AsteroidOffering`): вид, руды по порядку выбора и их число по видам.
    Asteroid {
        id: String,
        ores: Vec<String>,
        marker_layers: BTreeMap<String, i32>,
    },
    /// Мусор (`DebrisOffering`).
    Debris { id: String },
    /// Крушение (`SalvageOffering`): прототип `salvageMap`.
    Salvage {
        id: String,
        map_path: String,
        size_string: String,
    },
}

/// Взять предложение (`MagnetClaimOfferEvent`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MagnetClaimOffer {
    pub index: i32,
}

/// Состояние окна (`SalvageMagnetBoundUserInterfaceState`). Времена — секунды игры.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SalvageMagnetUiState {
    pub end_time: Option<f64>,
    pub next_offer: f64,
    pub cooldown: f64,
    pub duration: f64,
    pub active_seed: i32,
    pub offers: Vec<i32>,
}

/// Обломки притянуты (`SalvageMagnetActivatedEvent`). Широковещательно.
#[derive(Debug, Clone, Copy)]
pub struct SalvageMagnetActivated {
    pub magnet: Entity,
}

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

/// Веса `weightedRandom` по порядку записи.
pub(crate) fn weighted_random(world: &World, id: &str) -> Vec<(String, f32)> {
    world
        .get_resource::<Prototypes>()
        .and_then(|p| p.resolved_node("weightedRandom", id))
        .and_then(|n| n.get("weights"))
        .and_then(DataNode::as_map)
        .map(|map| {
            map.iter()
                .filter_map(|(k, v)| Some((k.to_owned(), v.as_str()?.parse().ok()?)))
                .collect()
        })
        .unwrap_or_default()
}

/// Предложение по зерну (`GetSalvageOffering`): астероид 4,5, мусор 3,5, крушение 2.
pub fn get_salvage_offering(world: &World, seed: i32) -> Option<SalvageMagnetOffering> {
    let mut rand = GameRandom::seeded(seed as u32 as u64);
    match rand.pick_weighted(&[4.5, 3.5, 2.0])? {
        0 => {
            let id = ASTEROID_CONFIGS[rand.range(0, ASTEROID_CONFIGS.len() as i32) as usize];
            // `MinMax(5, 7).Next` — включительно.
            let count = rand.range(5, 8);
            let weights = weighted_random(world, ASTEROID_ORE_WEIGHTS);
            let values: Vec<f32> = weights.iter().map(|(_, w)| *w).collect();
            let mut ores = Vec::new();
            let mut marker_layers = BTreeMap::new();
            for _ in 0..count {
                let Some(index) = rand.pick_weighted(&values) else {
                    break;
                };
                let ore = weights[index].0.clone();
                *marker_layers.entry(ore.clone()).or_insert(0) += 1;
                ores.push(ore);
            }
            Some(SalvageMagnetOffering::Asteroid {
                id: id.to_owned(),
                ores,
                marker_layers,
            })
        }
        1 => {
            let id = DEBRIS_CONFIGS[rand.range(0, DEBRIS_CONFIGS.len() as i32) as usize];
            Some(SalvageMagnetOffering::Debris { id: id.to_owned() })
        }
        _ => {
            let prototypes = world.get_resource::<Prototypes>()?;
            let mut ids: Vec<&str> = prototypes.ids("salvageMap").collect();
            ids.sort();
            if ids.is_empty() {
                return None;
            }
            let id = ids[rand.range(0, ids.len() as i32) as usize];
            let node = prototypes.resolved_node("salvageMap", id)?;
            let text = |key: &str| {
                node.get(key)
                    .and_then(DataNode::as_str)
                    .unwrap_or_default()
                    .to_owned()
            };
            Some(SalvageMagnetOffering::Salvage {
                id: id.to_owned(),
                map_path: text("mapPath"),
                size_string: text("sizeString"),
            })
        }
    }
}

/// Объявление по каналу (`Report`).
fn report(world: &mut World, source: Entity, key: &str, args: &[(&str, astrocore_loc::LocArg)]) {
    let message = loc(world, key, args);
    crate::radio::send_radio_message(world, source, &message, MAGNET_CHANNEL, source, true);
}

fn ui_state(data: &SalvageMagnetData) -> SalvageMagnetUiState {
    SalvageMagnetUiState {
        end_time: data.end_time,
        next_offer: data.next_offer,
        cooldown: data.offer_cooldown,
        duration: data.active_time,
        active_seed: data.active_seed,
        offers: data.offered.clone(),
    }
}

fn magnets(world: &mut World) -> Vec<Entity> {
    world
        .query_filtered::<Entity, bevy_ecs::query::With<SalvageMagnet>>()
        .iter(world)
        .collect()
}

/// Окно одного магнита (`UpdateMagnetUI`).
fn update_magnet_ui(world: &mut World, magnet: Entity) {
    let Some(state) = crate::stations::owning_station(world, magnet)
        .and_then(|s| world.get::<SalvageMagnetData>(s))
        .map(ui_state)
    else {
        return;
    };
    world.set_ui_state(magnet, UI_KEY, &state);
}

/// Окна магнитов станции (`UpdateMagnetUIs`).
fn update_magnet_uis(world: &mut World, station: Entity) {
    for magnet in magnets(world) {
        if crate::stations::owning_station(world, magnet) == Some(station) {
            update_magnet_ui(world, magnet);
        }
    }
}

/// Магнит станции — для объявлений (`GetMagnet`).
fn magnet_of(world: &mut World, station: Entity) -> Option<Entity> {
    magnets(world)
        .into_iter()
        .find(|m| crate::stations::owning_station(world, *m) == Some(station))
}

/// Новые предложения (`CreateMagnetOffers`).
pub fn create_magnet_offers(world: &mut World, station: Entity) {
    let Some(count) = world
        .get::<SalvageMagnetData>(station)
        .map(|d| d.offer_count)
    else {
        return;
    };
    let mut offered = Vec::with_capacity(count);
    for i in 0..count {
        // `Next()` — [0, int.MaxValue).
        let seed = crate::random::random(world).range(0, i32::MAX);
        // Как в SS14: деление через float и обратно (точность теряется), переполнение — по кругу.
        let mut seed = ((seed as f32 / 10.0) as i32).wrapping_mul(10);
        if i >= count / 2 {
            seed = seed.wrapping_add(1);
        }
        offered.push(seed);
    }
    let time = now(world);
    if let Some(mut data) = world.get_mut::<SalvageMagnetData>(station) {
        data.offered = offered;
        data.next_offer = time + data.offer_cooldown;
    }
    update_magnet_uis(world, station);
}

fn is_alive(world: &World, entity: Entity) -> bool {
    world
        .get::<MobStateComponent>(entity)
        .is_some_and(|m| m.current_state == MobState::Alive)
}

/// Отпустить обломки (`EndMagnet`).
pub fn end_magnet(world: &mut World, station: Entity) {
    let active = world
        .get::<SalvageMagnetData>(station)
        .and_then(|d| d.active_entities.clone());
    if let Some(active) = active {
        // Живые существа обломков исчезают с ними.
        let restricted: Vec<Entity> = world
            .query::<(Entity, &SalvageMobRestrictions)>()
            .iter(world)
            .filter(|(_, r)| r.linked_entity.is_some_and(|l| active.contains(&l)))
            .map(|(e, _)| e)
            .collect();
        for mob in restricted {
            if is_alive(world, mob) {
                world.queue_delete(mob);
            }
        }
        // Прочие существа на обломках остаются в космосе.
        let mobs: Vec<Entity> = world
            .query_filtered::<Entity, bevy_ecs::query::With<MobStateComponent>>()
            .iter(world)
            .collect();
        let mut detached = Vec::new();
        for mob in mobs {
            let Some(transform) = world.get::<Transform>(mob) else {
                continue;
            };
            let (Some(grid), Some(map)) = (transform.grid(), transform.map()) else {
                continue;
            };
            if !active.contains(&grid) || world.get::<SalvageMobRestrictions>(mob).is_some() {
                continue;
            }
            // Сидит в другом существе — уходит вместе с ним.
            let mut parent = world.parent(mob);
            let mut inside_mob = false;
            while let Some(p) = parent {
                if world.get::<MobStateComponent>(p).is_some() {
                    inside_mob = true;
                    break;
                }
                if p == grid {
                    break;
                }
                parent = world.parent(p);
            }
            if inside_mob {
                continue;
            }
            let Some(position) = world.world_transform(mob).map(|t| t.position) else {
                continue;
            };
            detached.push((mob, map, position));
            world.detach_to_null(mob);
        }
        for grid in active {
            world.delete_entity(grid);
        }
        for (mob, map, position) in detached {
            let _ = world.set_coordinates(mob, EntityCoordinates::new(map, position), None);
        }
    }
    if let Some(mut data) = world.get_mut::<SalvageMagnetData>(station) {
        data.active_entities = None;
        data.end_time = None;
    }
    update_magnet_uis(world, station);
}

fn world_box(world: &mut World, grid: Entity) -> Option<Box2> {
    let local = crate::docking::grid_local_aabb(world, grid)?;
    let transform = world.world_transform(grid)?;
    Some(
        Placement {
            position: transform.position,
            rotation: transform.rotation,
        }
        .transform_box(local),
    )
}

fn direction(angle: f32) -> Vec2 {
    Vec2::new(angle.cos(), angle.sin())
}

/// Ближайшая к точке точка прямоугольника (`ClosestPoint`).
fn closest_point(area: &Box2, point: Vec2) -> Vec2 {
    Vec2::new(
        point.x.clamp(area.left(), area.right()),
        point.y.clamp(area.bottom(), area.top()),
    )
}

/// Место для обломков (`TryGetSalvagePlacementLocation`): 20 попыток, всё дальше.
#[allow(clippy::too_many_arguments)]
fn placement_location(
    world: &mut World,
    magnet: Entity,
    map: Entity,
    attached: Box2,
    bounds: Box2,
    world_angle: f32,
) -> Option<(Vec2, Angle)> {
    let component = world.get::<SalvageMagnet>(magnet)?.clone();
    let magnet_position = world.world_transform(magnet)?.position;
    let max_dimension = bounds.size().x.max(bounds.size().y);
    let magnet_pos = magnet_position + direction(world_angle) * max_dimension;
    let origin = closest_point(&attached, magnet_pos);
    let mut fraction = 0.5f32;
    let grids: Vec<Entity> = world
        .get::<Map>(map)
        .map(|m| m.grids().to_vec())
        .unwrap_or_default();
    let existing: Vec<Box2> = grids.iter().filter_map(|g| world_box(world, *g)).collect();
    for _ in 0..20 {
        let (lateral, angle) = {
            let mut random = crate::random::random(world);
            let lateral = (random.next_f32() * 2.0 - 1.0) * component.lateral_offset;
            let angle = Angle(random.next_f32() * std::f32::consts::TAU);
            (lateral, angle)
        };
        let position = origin
            + direction(world_angle) * (component.magnet_spawn_distance * fraction)
            + direction(world_angle + std::f32::consts::FRAC_PI_2) * lateral;
        let area = Placement {
            position,
            rotation: angle,
        }
        .transform_box(Box2::centered(Vec2::ZERO, bounds.size()));
        if existing.iter().any(|b| b.intersects(&area)) {
            // Подальше на всякий случай.
            fraction += 0.1;
            continue;
        }
        return Some((position, angle));
    }
    None
}

/// Взять предложение (`TakeMagnetOffer`).
pub fn take_magnet_offer(world: &mut World, station: Entity, index: usize, magnet: Entity) {
    let Some(seed) = world
        .get::<SalvageMagnetData>(station)
        .and_then(|d| d.offered.get(index).copied())
    else {
        return;
    };
    let offering = get_salvage_offering(world, seed);
    let (salvage_map, salvage_map_id) = world.create_map(true);
    let time = now(world);
    // До загрузки — чтобы не взять дважды.
    if let Some(mut data) = world.get_mut::<SalvageMagnetData>(station) {
        data.active_seed = seed;
        let end = time + data.active_time;
        data.end_time = Some(end);
        data.next_offer = end;
    }
    update_magnet_uis(world, station);
    let generated = match &offering {
        Some(SalvageMagnetOffering::Salvage { map_path, .. }) => {
            let path = crate::stations::resource_path(map_path);
            if let Err(error) = crate::map_commands::load_grid_file(
                world,
                salvage_map_id,
                &path,
                Vec2::ZERO,
                Angle::ZERO,
            ) {
                eprintln!("крушение {map_path}: {error}");
                report(
                    world,
                    magnet,
                    "salvage-system-announcement-spawn-debris-disintegrated",
                    &[],
                );
                world.delete_entity(salvage_map);
                return;
            }
            false
        }
        Some(SalvageMagnetOffering::Asteroid { id, ores, .. }) => {
            // Настройка вида и выбранные руды поверх (`AsteroidOffering.DungeonConfig`).
            if let Some(mut config) = crate::procedural::dungeon_config(world, id) {
                config.layers.extend(
                    ores.iter()
                        .filter_map(|ore| crate::procedural::ore_prototype(world, ore))
                        .map(crate::procedural::DunGenLayer::Ore),
                );
                let grid = world.create_grid(salvage_map);
                crate::procedural::generate_dungeon(world, &config, grid, (0, 0), seed);
            }
            true
        }
        Some(SalvageMagnetOffering::Debris { id }) => {
            if let Some(config) = crate::procedural::dungeon_config(world, id) {
                let grid = world.create_grid(salvage_map);
                crate::procedural::generate_dungeon(world, &config, grid, (0, 0), seed);
            }
            true
        }
        None => false,
    };
    let children: Vec<Entity> = world
        .get::<Map>(salvage_map)
        .map(|m| m.grids().to_vec())
        .unwrap_or_default();
    if children.is_empty() {
        report(
            world,
            magnet,
            "salvage-system-announcement-spawn-no-debris-available",
            &[],
        );
        // В SS14 пустая карта остаётся; здесь — удаляется.
        world.delete_entity(salvage_map);
        return;
    }
    let mut bounds: Option<Box2> = None;
    for &grid in &children {
        let Some(area) = world_box(world, grid) else {
            continue;
        };
        bounds = Some(bounds.map_or(area, |b| b.union(&area)));
        if generated {
            let name = loc(world, "salvage-asteroid-name", &[]);
            if let Some(mut meta) = world.get_mut::<MetaData>(grid) {
                meta.name = Some(name);
            }
            crate::gravity::enable_gravity(world, grid);
        }
    }
    let magnet_transform = world.get::<Transform>(magnet).cloned();
    let magnet_grid = magnet_transform.as_ref().and_then(Transform::grid);
    let (attached, world_angle, map) = match magnet_grid {
        Some(grid) => {
            let grid_world = world.world_transform(grid);
            let attached = world_box(world, grid).unwrap_or(Box2::centered(Vec2::ZERO, Vec2::ZERO));
            let grid_rotation = grid_world.map_or(0.0, |t| t.rotation.0);
            let local = magnet_transform
                .as_ref()
                .map_or(0.0, |t| t.local_rotation().0);
            let map = world.get::<Transform>(grid).and_then(Transform::map);
            (
                attached,
                grid_rotation + local - std::f32::consts::FRAC_PI_2,
                map,
            )
        }
        None => {
            let angle = crate::random::random(world).next_f32() * std::f32::consts::TAU;
            (Box2::centered(Vec2::ZERO, Vec2::ZERO), angle, None)
        }
    };
    let Some(bounds) = bounds else {
        world.delete_entity(salvage_map);
        return;
    };
    // Магнит вне грида: в SS14 место ищется в нуль-пространстве и карта не находится.
    let Some(map) = map else {
        world.delete_entity(salvage_map);
        return;
    };
    let Some((spawn, spawn_angle)) =
        placement_location(world, magnet, map, attached, bounds, world_angle)
    else {
        report(
            world,
            magnet,
            "salvage-system-announcement-spawn-no-debris-available",
            &[],
        );
        world.delete_entity(salvage_map);
        return;
    };
    let mut active = Vec::new();
    for grid in children {
        let local = world
            .get::<Transform>(grid)
            .map_or(Vec2::ZERO, Transform::local_position);
        // Как в SS14: начало грида — в найденную точку плюс его сдвиг на временной карте.
        let _ = world.set_coordinates(
            grid,
            EntityCoordinates::new(map, spawn + local),
            Some(spawn_angle),
        );
        active.push(grid);
        let restricted: Vec<Entity> = world
            .get::<bevy_ecs::hierarchy::Children>(grid)
            .map(|c| c.iter().copied().collect())
            .unwrap_or_default();
        for child in restricted {
            if let Some(mut mob) = world.get_mut::<SalvageMobRestrictions>(child) {
                mob.linked_entity = Some(grid);
            }
        }
    }
    let active_time = world
        .get::<SalvageMagnetData>(station)
        .map_or(0.0, |d| d.active_time);
    if let Some(mut data) = world.get_mut::<SalvageMagnetData>(station) {
        data.active_entities = Some(active);
        data.announced = false;
    }
    report(
        world,
        magnet,
        "salvage-system-announcement-arrived",
        &[("timeLeft", astrocore_loc::LocArg::from(active_time))],
    );
    world.delete_entity(salvage_map);
    world.raise_broadcast(&mut SalvageMagnetActivated { magnet });
}

fn on_claim(world: &mut World, magnet: Entity, index: i32) {
    let Some(station) = crate::stations::owning_station(world, magnet) else {
        return;
    };
    if world
        .get::<SalvageMagnetData>(station)
        .is_none_or(|d| d.end_time.is_some())
    {
        return;
    }
    let Ok(index) = usize::try_from(index) else {
        return;
    };
    take_magnet_offer(world, station, index, magnet);
}

/// Таймеры магнитов (`UpdateMagnet`).
fn update(world: &mut World) {
    let time = now(world);
    let stations: Vec<(Entity, SalvageMagnetData)> = world
        .query::<(Entity, &SalvageMagnetData)>()
        .iter(world)
        .map(|(e, d)| (e, d.clone()))
        .collect();
    for (station, data) in stations {
        if let Some(end) = data.end_time {
            if end < time {
                end_magnet(world, station);
            } else if !data.announced && end - time < 31.0 {
                if let Some(magnet) = magnet_of(world, station) {
                    // `TimeSpan.Seconds` — секунды без минут.
                    let left = ((end - time) as i64) % 60;
                    report(
                        world,
                        magnet,
                        "salvage-system-announcement-losing",
                        &[("timeLeft", astrocore_loc::LocArg::from(left))],
                    );
                }
                if let Some(mut stored) = world.get_mut::<SalvageMagnetData>(station) {
                    stored.announced = true;
                }
            }
        }
        let next_offer = world
            .get::<SalvageMagnetData>(station)
            .map_or(f64::MAX, |d| d.next_offer);
        if next_offer < time {
            create_magnet_offers(world, station);
        }
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<SalvageMagnet>();
    world.register_data_component::<SalvageMagnetData>();
    world.register_data_component::<SalvageMobRestrictions>();
    world.register_ui_message::<MagnetClaimOffer>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<SalvageMagnetData, MapInit>(|world, station, _| {
        create_magnet_offers(world, station);
    });
    world.subscribe::<SalvageMagnet, BoundUiMessage<MagnetClaimOffer>>(|world, magnet, event| {
        on_claim(world, magnet, event.message.index);
    });
    world.subscribe::<SalvageMagnet, ComponentStartup>(|world, magnet, _| {
        update_magnet_ui(world, magnet);
    });
    world.subscribe::<SalvageMagnet, AnchorStateChanged>(|world, magnet, event| {
        if event.anchored {
            update_magnet_ui(world, magnet);
        }
    });
    world.subscribe::<SalvageMagnet, BoundUiOpened>(|world, magnet, _| {
        update_magnet_ui(world, magnet);
    });
    world.add_game_systems(Update, update);
}

#[cfg(test)]
mod tests;
