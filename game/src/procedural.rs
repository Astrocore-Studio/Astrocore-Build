//! Генерация подземелий и биомов на гриде: настройка `dungeonConfig` (слои, число и сдвиг
//! повторов, резерв тайлов) разворачивается зерном; слой шума (`NoiseDunGen`) заливкой от края
//! находит шум выше порога и заливает его тайлами слоя до предела (по Гауссу); биом
//! (`BiomeDunGen`) перекрашивает тайлы, кладёт декали и ставит сущности по слоям шаблона
//! (`biomeTemplate`: тайл, декаль, сущность, вложенный шаблон, пустышка — сверху вниз); руда
//! (`OreDunGen`) жилами заменяет найденные сущности (с заменой по `EntityRemap`). Образец —
//! `DungeonJob` (`GetDungeons`, `RunLayer`), `DungeonJob.Noise`, `DungeonJob.Biome`,
//! `DungeonJob.Ore`, `DungeonConfig`, `NoiseDunGen`, `BiomeDunGen`, `OreDunGen`,
//! `OreDunGenPrototype`, `SharedBiomeSystem` (`TryGetTile`, `TryGetEntity`, `TryGetDecals`,
//! `Pick`, `GetNoise`), слои `Biome*Layer`, `BiomeTemplatePrototype`, `EntityRemapComponent`,
//! `TileSystem.PickVariant` SS14 @ 2f4a2aad.
//!
//! Зерно разворачивается нашим генератором (`GameRandom`), а не `System.Random`; шум — тот же
//! FastNoise Lite (ADR-0022 движка). Тайлы подземелья перебираются по порядку координат (в SS14
//! — по порядку `HashSet`). Генерация идёт целиком за один вызов (в SS14 — задачей по кускам).
//!
//! Нет пока: прочих слоёв (комнаты, коридоры, стены, проводка, мобы, префабы — `DungeonJob.*`)
//! — вместе с экспедициями утиля; раскола грида после генерации — вместе с расколом гридов.

use std::collections::{BTreeMap, BTreeSet};

use astrocore_data::DataNode;
use astrocore_ecs::{LifecycleWorldExt, MetaData};
use astrocore_map::{
    EntityCoordinates, MapGrid, MapWorldExt, SpawnWorldExt, Tile, TileCoord, TileDefinitions,
    Transform, TransformWorldExt,
};
use astrocore_math::Vec2;
use astrocore_noise::NoiseSettings;
use astrocore_prototypes::Prototypes;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use crate::floor_tile::{TileDef, tile_def};
use crate::random::GameRandom;

/// Клетка грида на нулевом этаже.
pub type Cell = (i32, i32);

/// Слой шума (`NoiseDunGenLayer`).
#[derive(Debug, Clone, PartialEq)]
pub struct NoiseDunGenLayer {
    pub threshold: f32,
    pub tile: String,
    pub noise: NoiseSettings,
}

/// Подземелье шума (`NoiseDunGen`).
#[derive(Debug, Clone, PartialEq)]
pub struct NoiseDunGen {
    pub iterations: i32,
    pub tile_cap: i32,
    pub cap_std: f32,
    pub layers: Vec<NoiseDunGenLayer>,
}

/// Биом поверх подземелья (`BiomeDunGen`).
#[derive(Debug, Clone, PartialEq)]
pub struct BiomeDunGen {
    pub biome_template: String,
    pub tile_mask: Option<Vec<String>>,
}

/// Жилы руды (`OreDunGen`).
#[derive(Debug, Clone, PartialEq)]
pub struct OreDunGen {
    pub replacement: Option<String>,
    pub entity: String,
    pub count: i32,
    pub min_group_size: i32,
    pub max_group_size: i32,
}

/// Слой подземелья (`IDunGenLayer`).
#[derive(Debug, Clone, PartialEq)]
pub enum DunGenLayer {
    Noise(NoiseDunGen),
    Biome(BiomeDunGen),
    Ore(OreDunGen),
    /// Ещё не перенесённый вид: пропускается.
    Unsupported(String),
}

/// Настройка подземелья (`DungeonConfig`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DungeonConfig {
    pub layers: Vec<DunGenLayer>,
    pub reserve_tiles: bool,
    pub min_count: i32,
    pub max_count: i32,
    pub min_offset: i32,
    pub max_offset: i32,
}

/// Комната (`DungeonRoom`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DungeonRoom {
    pub tiles: BTreeSet<Cell>,
    pub center: Vec2,
}

/// Подземелье (`Dungeon`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Dungeon {
    pub rooms: Vec<DungeonRoom>,
    /// Все тайлы (`AllTiles`).
    pub all_tiles: BTreeSet<Cell>,
}

fn text(node: &DataNode, key: &str) -> Option<String> {
    node.get(key).and_then(DataNode::as_str).map(str::to_owned)
}

fn int(node: &DataNode, key: &str, default: i32) -> i32 {
    text(node, key)
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

fn float(node: &DataNode, key: &str, default: f32) -> f32 {
    text(node, key)
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

fn flag(node: &DataNode, key: &str) -> bool {
    text(node, key).is_some_and(|v| v.eq_ignore_ascii_case("true"))
}

fn strings(node: &DataNode, key: &str) -> Option<Vec<String>> {
    node.get(key).and_then(DataNode::as_seq).map(|list| {
        list.iter()
            .filter_map(|n| n.as_str().map(str::to_owned))
            .collect()
    })
}

/// Шум из данных; без записи — `fallback` (у слоёв биома — зерно 0).
fn noise(node: &DataNode, fallback: NoiseSettings) -> NoiseSettings {
    node.get("noise")
        .and_then(|n| astrocore_data::from_node(n).ok())
        .unwrap_or(fallback)
}

/// Жилы руды из данных (`OreDunGen`, `oreDunGen`).
pub fn ore_layer(node: &DataNode) -> OreDunGen {
    OreDunGen {
        replacement: text(node, "replacement"),
        entity: text(node, "entity").unwrap_or_default(),
        count: int(node, "count", 10),
        min_group_size: int(node, "minGroupSize", 1),
        max_group_size: int(node, "maxGroupSize", 1),
    }
}

/// Слой из данных по тегу `!type:`.
pub fn dun_gen_layer(node: &DataNode) -> DunGenLayer {
    match node.type_tag().unwrap_or_default() {
        "NoiseDunGen" => DunGenLayer::Noise(NoiseDunGen {
            iterations: int(node, "iterations", i32::MAX),
            tile_cap: int(node, "tileCap", 128),
            cap_std: float(node, "capStd", 8.0),
            layers: node
                .get("layers")
                .and_then(DataNode::as_seq)
                .unwrap_or_default()
                .iter()
                .map(|layer| NoiseDunGenLayer {
                    threshold: float(layer, "threshold", 0.0),
                    tile: text(layer, "tile").unwrap_or_default(),
                    // Обязательное поле: `new FastNoiseLite()` с зерном 1337.
                    noise: noise(layer, NoiseSettings::default()),
                })
                .collect(),
        }),
        "BiomeDunGen" => DunGenLayer::Biome(BiomeDunGen {
            biome_template: text(node, "biomeTemplate").unwrap_or_default(),
            tile_mask: strings(node, "tileMask"),
        }),
        "OreDunGen" => DunGenLayer::Ore(ore_layer(node)),
        other => DunGenLayer::Unsupported(other.to_owned()),
    }
}

/// Настройка по прототипу `dungeonConfig`.
pub fn dungeon_config(world: &World, id: &str) -> Option<DungeonConfig> {
    let node = world
        .get_resource::<Prototypes>()?
        .resolved_node("dungeonConfig", id)?;
    Some(DungeonConfig {
        layers: node
            .get("layers")
            .and_then(DataNode::as_seq)
            .unwrap_or_default()
            .iter()
            .map(dun_gen_layer)
            .collect(),
        reserve_tiles: flag(node, "reserveTiles"),
        min_count: int(node, "minCount", 1),
        max_count: int(node, "maxCount", 1),
        min_offset: int(node, "minOffset", 0),
        max_offset: int(node, "maxOffset", 0),
    })
}

/// Жилы по прототипу `oreDunGen`.
pub fn ore_prototype(world: &World, id: &str) -> Option<OreDunGen> {
    let node = world
        .get_resource::<Prototypes>()?
        .resolved_node("oreDunGen", id)?;
    Some(ore_layer(node))
}

// Биом.

/// Слой биома (`IBiomeLayer`).
#[derive(Debug, Clone, PartialEq)]
pub enum BiomeLayer {
    Tile {
        noise: NoiseSettings,
        threshold: f32,
        invert: bool,
        variants: Option<Vec<u8>>,
        tile: String,
    },
    Decal {
        allowed_tiles: Vec<String>,
        divisions: f32,
        noise: NoiseSettings,
        threshold: f32,
        invert: bool,
        decals: Vec<String>,
    },
    Entity {
        allowed_tiles: Vec<String>,
        noise: NoiseSettings,
        threshold: f32,
        invert: bool,
        entities: Vec<String>,
    },
    Meta {
        noise: NoiseSettings,
        threshold: f32,
        invert: bool,
        template: String,
    },
    Dummy,
}

impl BiomeLayer {
    fn noise(&self) -> Option<&NoiseSettings> {
        match self {
            BiomeLayer::Tile { noise, .. }
            | BiomeLayer::Decal { noise, .. }
            | BiomeLayer::Entity { noise, .. }
            | BiomeLayer::Meta { noise, .. } => Some(noise),
            BiomeLayer::Dummy => None,
        }
    }

    fn threshold_invert(&self) -> (f32, bool) {
        match self {
            BiomeLayer::Tile {
                threshold, invert, ..
            }
            | BiomeLayer::Decal {
                threshold, invert, ..
            }
            | BiomeLayer::Entity {
                threshold, invert, ..
            }
            | BiomeLayer::Meta {
                threshold, invert, ..
            } => (*threshold, *invert),
            BiomeLayer::Dummy => (0.0, false),
        }
    }

    fn allowed_tiles(&self) -> Option<&[String]> {
        match self {
            BiomeLayer::Decal { allowed_tiles, .. } | BiomeLayer::Entity { allowed_tiles, .. } => {
                Some(allowed_tiles)
            }
            _ => None,
        }
    }
}

fn biome_layer(node: &DataNode) -> Option<BiomeLayer> {
    // Слои биома без записи шума — `new(0)`.
    let noise = noise(node, NoiseSettings::with_seed(0));
    let invert = flag(node, "invert");
    Some(match node.type_tag()? {
        "BiomeTileLayer" => BiomeLayer::Tile {
            noise,
            threshold: float(node, "threshold", 0.5),
            invert,
            variants: strings(node, "variants")
                .map(|v| v.iter().filter_map(|x| x.parse().ok()).collect()),
            tile: text(node, "tile").unwrap_or_default(),
        },
        "BiomeDecalLayer" => BiomeLayer::Decal {
            allowed_tiles: strings(node, "allowedTiles").unwrap_or_default(),
            divisions: float(node, "divisions", 1.0),
            noise,
            threshold: float(node, "threshold", 0.8),
            invert,
            decals: strings(node, "decals").unwrap_or_default(),
        },
        "BiomeEntityLayer" => BiomeLayer::Entity {
            allowed_tiles: strings(node, "allowedTiles").unwrap_or_default(),
            noise,
            threshold: float(node, "threshold", 0.5),
            invert,
            entities: strings(node, "entities").unwrap_or_default(),
        },
        "BiomeMetaLayer" => BiomeLayer::Meta {
            noise,
            threshold: float(node, "threshold", -1.0),
            invert,
            template: text(node, "template").unwrap_or_default(),
        },
        "BiomeDummyLayer" => BiomeLayer::Dummy,
        _ => return None,
    })
}

/// Слои шаблона `biomeTemplate`.
pub fn biome_template(world: &World, id: &str) -> Option<Vec<BiomeLayer>> {
    let node = world
        .get_resource::<Prototypes>()?
        .resolved_node("biomeTemplate", id)?;
    Some(
        node.get("layers")
            .and_then(DataNode::as_seq)
            .unwrap_or_default()
            .iter()
            .filter_map(biome_layer)
            .collect(),
    )
}

/// Копия шума со сдвигом зерна (`GetNoise`).
fn layer_noise(settings: &NoiseSettings, seed: i32) -> astrocore_noise::Noise {
    settings.offset_seed(seed).build()
}

/// Значение слоя в клетке с учётом `invert`.
fn layer_value(noise: &astrocore_noise::Noise, cell: Cell, invert: bool) -> f32 {
    let value = noise.get_2d(cell.0 as f32, cell.1 as f32);
    if invert { -value } else { value }
}

/// Выбор по значению `[0, 1]` (`Pick`): как в SS14, не совсем равномерно.
pub fn pick_index(count: usize, value: f32) -> usize {
    let value = (value % 1.0).clamp(0.0, 1.0);
    if count == 1 {
        return 0;
    }
    let mut rand = value * count as f32;
    for index in 0..count {
        rand -= 1.0;
        if rand <= 0.0 {
            return index;
        }
    }
    // В SS14 — исключение; сюда не доходит при `value <= 1`.
    count - 1
}

/// Вариант рисунка тайла (`PickVariant`).
fn pick_variant(def: &TileDef, random: &mut GameRandom) -> u8 {
    if def.placement_variants.is_empty() {
        return random.range(0, i32::from(def.variants.max(1))) as u8;
    }
    let sum: f32 = def.placement_variants.iter().sum();
    let roll = random.next_f32() * sum;
    let mut accumulated = 0.0;
    for (index, weight) in def.placement_variants.iter().enumerate() {
        accumulated += weight;
        if accumulated >= roll {
            return index as u8;
        }
    }
    0
}

fn tile_of(world: &World, id: &str) -> Option<Tile> {
    world.get_resource::<TileDefinitions>()?.tile(id)
}

fn tile_name(world: &World, tile: Tile) -> Option<String> {
    world
        .get_resource::<TileDefinitions>()?
        .get(tile.type_id)
        .map(|d| d.id.clone())
}

/// Тайл биома в клетке (`TryGetTile`): слои сверху вниз.
pub fn try_get_tile(world: &World, cell: Cell, layers: &[BiomeLayer], seed: i32) -> Option<Tile> {
    for layer in layers.iter().rev() {
        let Some(settings) = layer.noise() else {
            continue;
        };
        let (threshold, invert) = layer.threshold_invert();
        let noise = layer_noise(settings, seed);
        if layer_value(&noise, cell, invert) < threshold {
            continue;
        }
        match layer {
            BiomeLayer::Meta { template, .. } => {
                if let Some(inner) = biome_template(world, template)
                    && let Some(tile) = try_get_tile(world, cell, &inner, seed)
                {
                    return Some(tile);
                }
            }
            BiomeLayer::Tile { variants, tile, .. } => {
                let Some(mut found) = tile_of(world, tile) else {
                    continue;
                };
                let def = tile_def(world, tile).unwrap_or_default();
                let count = variants.as_ref().map_or(def.variants as usize, Vec::len);
                if count > 1 {
                    // Как в SS14: 3D-шум в восьмикратных координатах, номер варианта — зерно.
                    let value =
                        (noise.get_3d((cell.0 * 8) as f32, (cell.1 * 8) as f32, count as f32)
                            + 1.0)
                            * 100.0;
                    let mut random = GameRandom::seeded(value as i32 as u32 as u64);
                    found.variant = pick_variant(&def, &mut random);
                }
                return Some(found);
            }
            _ => {}
        }
    }
    None
}

/// Проходит ли слой с тайлами по разрешённым.
fn world_layer_allows(layer: &BiomeLayer, tile_id: &str) -> Option<bool> {
    match layer {
        BiomeLayer::Dummy => None,
        BiomeLayer::Meta { .. } => Some(true),
        BiomeLayer::Tile { .. } => None,
        other => Some(
            other
                .allowed_tiles()
                .is_some_and(|tiles| tiles.iter().any(|t| t == tile_id)),
        ),
    }
}

/// Сущность биома в клетке (`TryGetEntity`).
pub fn try_get_entity(
    world: &World,
    cell: Cell,
    layers: &[BiomeLayer],
    tile: Tile,
    seed: i32,
) -> Option<String> {
    let tile_id = tile_name(world, tile).unwrap_or_default();
    for (index, layer) in layers.iter().enumerate().rev() {
        if world_layer_allows(layer, &tile_id) != Some(true) {
            continue;
        }
        let settings = layer.noise()?;
        let (threshold, invert) = layer.threshold_invert();
        let noise = layer_noise(settings, seed);
        if layer_value(&noise, cell, invert) < threshold {
            continue;
        }
        match layer {
            BiomeLayer::Meta { template, .. } => {
                if let Some(inner) = biome_template(world, template)
                    && let Some(entity) = try_get_entity(world, cell, &inner, tile, seed)
                {
                    return Some(entity);
                }
            }
            BiomeLayer::Entity { entities, .. } if !entities.is_empty() => {
                let value = noise.get_3d(cell.0 as f32, cell.1 as f32, index as f32);
                return Some(entities[pick_index(entities.len(), (value + 1.0) / 2.0)].clone());
            }
            // Декаль впереди заслоняет сущность.
            _ => return None,
        }
    }
    None
}

/// Декали биома в клетке (`TryGetDecals`): имя и точка в координатах грида.
pub fn try_get_decals(
    world: &World,
    cell: Cell,
    layers: &[BiomeLayer],
    tile: Tile,
    seed: i32,
) -> Option<Vec<(String, Vec2)>> {
    let tile_id = tile_name(world, tile).unwrap_or_default();
    for layer in layers.iter().rev() {
        if world_layer_allows(layer, &tile_id) != Some(true) {
            continue;
        }
        let settings = layer.noise()?;
        let (threshold, invert) = layer.threshold_invert();
        let noise = layer_noise(settings, seed);
        if layer_value(&noise, cell, invert) < threshold {
            continue;
        }
        match layer {
            BiomeLayer::Meta { template, .. } => {
                if let Some(inner) = biome_template(world, template)
                    && let Some(decals) = try_get_decals(world, cell, &inner, tile, seed)
                {
                    return Some(decals);
                }
            }
            BiomeLayer::Decal {
                divisions,
                threshold,
                decals,
                ..
            } if !decals.is_empty() => {
                let mut found = Vec::new();
                let steps = divisions.max(0.0) as i32;
                for x in 0..steps {
                    for y in 0..steps {
                        let point = Vec2::new(
                            cell.0 as f32 + x as f32 / divisions,
                            cell.1 as f32 + y as f32 / divisions,
                        );
                        let mut value = noise.get_2d(point.x, point.y);
                        if invert {
                            value = -value;
                        }
                        if value < *threshold {
                            continue;
                        }
                        let pick = noise.get_3d(
                            cell.0 as f32,
                            cell.1 as f32,
                            (x as f32) + (y as f32) * divisions,
                        );
                        found.push((
                            decals[pick_index(decals.len(), (pick + 1.0) / 2.0)].clone(),
                            point,
                        ));
                    }
                }
                if found.is_empty() {
                    continue;
                }
                return Some(found);
            }
            // Сущность впереди заслоняет декали.
            _ => return None,
        }
    }
    None
}

// Генерация.

fn floored(x: f32, y: f32) -> Cell {
    (x.floor() as i32, y.floor() as i32)
}

/// Прямоугольник клеток (`Box2i`): правая и верхняя границы — не включая.
#[derive(Debug, Clone, Copy, Default)]
struct Area {
    left: i32,
    bottom: i32,
    right: i32,
    top: i32,
}

impl Area {
    /// `UnionTile`.
    fn union_tile(self, cell: Cell) -> Area {
        Area {
            left: self.left.min(cell.0),
            bottom: self.bottom.min(cell.1),
            right: self.right.max(cell.0 + 1),
            top: self.top.max(cell.1 + 1),
        }
    }
}

/// Подземелье шума (`GenerateNoiseDunGen`).
fn generate_noise(
    world: &mut World,
    grid: Entity,
    position: Cell,
    dungen: &NoiseDunGen,
    reserved: &BTreeSet<Cell>,
    seed: i32,
    random: &mut GameRandom,
) -> Dungeon {
    // Зерно слоёв — зерно подземелья.
    let layers: Vec<(f32, String, astrocore_noise::Noise)> = dungen
        .layers
        .iter()
        .map(|l| {
            let mut settings = l.noise.clone();
            settings.seed = seed;
            (l.threshold, l.tile.clone(), settings.build())
        })
        .collect();
    let defs: BTreeMap<String, (Option<Tile>, TileDef)> = dungen
        .layers
        .iter()
        .map(|l| {
            (
                l.tile.clone(),
                (
                    tile_of(world, &l.tile),
                    tile_def(world, &l.tile).unwrap_or_default(),
                ),
            )
        })
        .collect();
    let mut tiles: Vec<(TileCoord, Tile)> = Vec::new();
    let mut iterations = dungen.iterations;
    let mut area = Area::default();
    let mut frontier: std::collections::VecDeque<Cell> = std::collections::VecDeque::new();
    let mut rooms = Vec::new();
    let mut tile_count = 0;
    let tile_cap = random.next_gaussian(f64::from(dungen.tile_cap), f64::from(dungen.cap_std));
    let mut visited: BTreeSet<Cell> = BTreeSet::new();
    let mut all_tiles = BTreeSet::new();
    while iterations > 0 && f64::from(tile_count) < tile_cap {
        let mut room_tiles = BTreeSet::new();
        iterations -= 1;
        // Случайная клетка снаружи — начало заливки.
        let seed_tile = match random.range(0, 4) {
            0 => (random.range(area.left - 2, area.right + 1), area.bottom - 2),
            1 => (area.right + 1, random.range(area.bottom - 2, area.top + 1)),
            2 => (random.range(area.left - 2, area.right + 1), area.top + 1),
            _ => (area.left - 2, random.range(area.bottom - 2, area.top + 1)),
        };
        let mut noise_fill = false;
        frontier.clear();
        visited.insert(seed_tile);
        frontier.push_back(seed_tile);
        area = area.union_tile(seed_tile);
        while f64::from(tile_count) < tile_cap {
            let Some(node) = frontier.pop_front() else {
                break;
            };
            let mut found_noise = false;
            for (threshold, tile_id, noise) in &layers {
                let value = noise.get_2d(node.0 as f32, node.1 as f32);
                if value < *threshold {
                    continue;
                }
                found_noise = true;
                noise_fill = true;
                // Тайл занят другим — шум найден, но ставить нельзя.
                if reserved.contains(&node) {
                    break;
                }
                let (tile, def) = &defs[tile_id];
                let adjusted = (node.0 + position.0, node.1 + position.1);
                if let Some(mut tile) = *tile {
                    tile.variant = pick_variant(def, random);
                    tiles.push((TileCoord::new(adjusted.0, adjusted.1, 0), tile));
                }
                room_tiles.insert(adjusted);
                tile_count += 1;
                break;
            }
            // Шум уже найден, а здесь его нет — соседей не брать.
            if noise_fill && !found_noise {
                continue;
            }
            for (dx, dy) in [(-1, 0), (0, -1), (0, 1), (1, 0)] {
                let neighbor = (node.0 + dx, node.1 + dy);
                if !visited.insert(neighbor) {
                    continue;
                }
                area = area.union_tile(neighbor);
                frontier.push_back(neighbor);
            }
        }
        let mut center = Vec2::ZERO;
        for tile in &room_tiles {
            center += Vec2::new(tile.0 as f32 + 0.5, tile.1 as f32 + 0.5);
        }
        center /= room_tiles.len() as f32;
        all_tiles.extend(room_tiles.iter().copied());
        rooms.push(DungeonRoom {
            tiles: room_tiles,
            center,
        });
    }
    world.set_tiles(grid, tiles);
    Dungeon { rooms, all_tiles }
}

fn grid_tiles(world: &World, grid: Entity) -> Vec<(Cell, Tile)> {
    let Some(map_grid) = world.get::<MapGrid>(grid) else {
        return Vec::new();
    };
    let mut tiles: Vec<(Cell, Tile)> = map_grid
        .tiles_on_level(0)
        .map(|(coord, tile)| ((coord.x, coord.y), tile))
        .collect();
    tiles.sort_by_key(|(cell, _)| *cell);
    tiles
}

fn spawn_anchored(world: &mut World, grid: Entity, cell: Cell, prototype: &str) -> Option<Entity> {
    let at = EntityCoordinates::new(grid, Vec2::new(cell.0 as f32 + 0.5, cell.1 as f32 + 0.5));
    let entity = world.spawn_attached(prototype, at).ok()?;
    if !world
        .get::<Transform>(entity)
        .is_some_and(Transform::anchored)
    {
        world.anchor(entity);
    }
    Some(entity)
}

/// Биом по тайлам грида (`PostGen(BiomeDunGen)`).
fn generate_biome(
    world: &mut World,
    grid: Entity,
    dungen: &BiomeDunGen,
    reserved: &BTreeSet<Cell>,
    random: &mut GameRandom,
) {
    let Some(layers) = biome_template(world, &dungen.biome_template) else {
        return;
    };
    let seed = random.range(0, i32::MAX);
    for (cell, existing) in grid_tiles(world, grid) {
        if reserved.contains(&cell) {
            continue;
        }
        if let Some(mask) = &dungen.tile_mask
            && !tile_name(world, existing).is_some_and(|id| mask.contains(&id))
        {
            continue;
        }
        let tile = try_get_tile(world, cell, &layers, seed);
        if let Some(tile) = tile {
            world.set_tile(grid, TileCoord::new(cell.0, cell.1, 0), tile);
        }
        let current = tile.unwrap_or(existing);
        // Декали — по тайлу грида, как `TryGetBiomeTile`.
        if let Some(decals) = try_get_decals(world, cell, &layers, current, seed) {
            for (id, point) in decals {
                crate::decals::place(
                    world,
                    grid,
                    point,
                    crate::decals::Decal {
                        coordinates: point,
                        id,
                        color: None,
                        angle: 0.0,
                        z_index: 0,
                        cleanable: false,
                    },
                );
            }
        }
        if let Some(prototype) = try_get_entity(world, cell, &layers, current, seed) {
            spawn_anchored(world, grid, cell, &prototype);
        }
    }
}

/// Замена по `EntityRemap` прототипа руды.
fn entity_remap(world: &World, prototype: &str) -> BTreeMap<String, String> {
    world
        .get_resource::<Prototypes>()
        .and_then(|p| p.entity(prototype))
        .and_then(|proto| proto.component("EntityRemap"))
        .and_then(|c| c.node.get("mask").and_then(DataNode::as_map).cloned())
        .map(|map| {
            map.iter()
                .filter_map(|(k, v)| Some((k.to_owned(), v.as_str()?.to_owned())))
                .collect()
        })
        .unwrap_or_default()
}

/// Жилы руды (`PostGen(OreDunGen)`).
fn generate_ore(
    world: &mut World,
    grid: Entity,
    ore: &OreDunGen,
    dungeons: &[Dungeon],
    reserved: &BTreeSet<Cell>,
    random: &mut GameRandom,
) {
    for dungeon in dungeons {
        let mut replace: BTreeMap<Cell, Entity> = BTreeMap::new();
        let mut available: Vec<Cell> = Vec::new();
        for &node in &dungeon.all_tiles {
            if reserved.contains(&node) {
                continue;
            }
            let Some(map_grid) = world.get::<MapGrid>(grid) else {
                return;
            };
            let coord = TileCoord::new(node.0, node.1, 0);
            if map_grid.tile(coord).is_empty() {
                continue;
            }
            // Готовые сущности — метки, где ставить руду.
            let Some(replacement) = &ore.replacement else {
                continue;
            };
            let anchored: Vec<Entity> = map_grid.anchored_at(coord).to_vec();
            let found = anchored.into_iter().find(|e| {
                world
                    .get::<MetaData>(*e)
                    .and_then(|m| m.prototype.as_deref())
                    == Some(replacement.as_str())
            });
            let Some(found) = found else {
                continue;
            };
            replace.insert(node, found);
            available.push(node);
        }
        let remapping = entity_remap(world, &ore.entity);
        for _ in 0..ore.count {
            let mut group_size = random.range(ore.min_group_size, ore.max_group_size + 1);
            while group_size > 0 && !available.is_empty() {
                let index = random.range(0, available.len() as i32) as usize;
                let start = available.remove(index);
                let mut frontier = vec![start];
                // Жила может разойтись на части: важнее число, чем место.
                while !frontier.is_empty() && group_size > 0 {
                    let index = random.range(0, frontier.len() as i32) as usize;
                    let node = frontier.swap_remove(index);
                    if let Some(position) = available.iter().position(|c| *c == node) {
                        available.remove(position);
                    }
                    for dx in -1..=1 {
                        for dy in -1..=1 {
                            let neighbor = (node.0 + dx, node.1 + dy);
                            if frontier.contains(&neighbor) || !available.contains(&neighbor) {
                                continue;
                            }
                            frontier.push(neighbor);
                        }
                    }
                    let mut prototype = ore.entity.clone();
                    if let Some(existing) = replace.remove(&node) {
                        let existing_proto = world
                            .get::<MetaData>(existing)
                            .and_then(|m| m.prototype.as_deref().map(str::to_owned));
                        world.delete_entity(existing);
                        if let Some(remapped) =
                            existing_proto.and_then(|p| remapping.get(&p).cloned())
                        {
                            prototype = remapped;
                        }
                    }
                    let at = EntityCoordinates::new(
                        grid,
                        Vec2::new(node.0 as f32 + 0.5, node.1 as f32 + 0.5),
                    );
                    let _ = world.spawn_attached(&prototype, at);
                    group_size -= 1;
                }
            }
            if group_size > 0 {
                eprintln!(
                    "жилы {}: осталось {group_size}",
                    ore.replacement.as_deref().unwrap_or("null")
                );
            }
        }
    }
}

/// Грид и зерно задачи (`DungeonJob`).
#[derive(Debug, Clone, Copy)]
struct Job {
    grid: Entity,
    seed: i32,
}

fn run_layer(
    world: &mut World,
    job: Job,
    dungeons: &mut Vec<Dungeon>,
    position: Cell,
    layer: &DunGenLayer,
    reserved: &BTreeSet<Cell>,
    random: &mut GameRandom,
) {
    let Job { grid, seed } = job;
    match layer {
        DunGenLayer::Noise(noise) => {
            let dungeon = generate_noise(world, grid, position, noise, reserved, seed, random);
            dungeons.push(dungeon);
        }
        DunGenLayer::Biome(biome) => {
            // В SS14 — по последнему подземелью; без него — исключение.
            if !dungeons.is_empty() {
                generate_biome(world, grid, biome, reserved, random);
            }
        }
        DunGenLayer::Ore(ore) => generate_ore(world, grid, ore, dungeons, reserved, random),
        DunGenLayer::Unsupported(kind) => {
            eprintln!("слой подземелья {kind} ещё не перенесён");
        }
    }
}

/// Подземелья настройки (`GetDungeons`).
fn get_dungeons(
    world: &mut World,
    grid: Entity,
    mut position: Cell,
    config: &DungeonConfig,
    reserved: &mut BTreeSet<Cell>,
    seed: i32,
    random: &mut GameRandom,
) -> Vec<Dungeon> {
    let mut dungeons: Vec<Dungeon> = Vec::new();
    let count = random.range(config.min_count, config.max_count + 1);
    for _ in 0..count {
        let (dx, dy) = random.next_vector2(config.min_offset as f32, config.max_offset as f32);
        let offset = floored(dx, dy);
        position = (position.0 + offset.0, position.1 + offset.1);
        for layer in &config.layers {
            let before = dungeons.len();
            run_layer(
                world,
                Job { grid, seed },
                &mut dungeons,
                position,
                layer,
                reserved,
                random,
            );
            if config.reserve_tiles {
                for dungeon in &dungeons[before..] {
                    reserved.extend(dungeon.all_tiles.iter().copied());
                }
            }
            if world.get_entity(grid).is_err() {
                return Vec::new();
            }
        }
    }
    dungeons
}

/// Сгенерировать подземелье на гриде (`GenerateDungeon`, `DungeonJob.Process`).
pub fn generate_dungeon(
    world: &mut World,
    config: &DungeonConfig,
    grid: Entity,
    position: Cell,
    seed: i32,
) -> Vec<Dungeon> {
    let mut random = GameRandom::seeded(seed as u32 as u64);
    let (dx, dy) = random.next_vector2(config.min_offset as f32, config.max_offset as f32);
    let position = floored(position.0 as f32 + dx, position.1 as f32 + dy);
    let mut reserved = BTreeSet::new();
    get_dungeons(
        world,
        grid,
        position,
        config,
        &mut reserved,
        seed,
        &mut random,
    )
}

#[cfg(test)]
mod tests;
