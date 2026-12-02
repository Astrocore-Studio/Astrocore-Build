//! Данные навигационной карты: чанки 8×8 клеток грида (пол, стены и шлюзы по четырём
//! направлениям — по 4 бита на вид), маяки на карте; стены и двери для карты. Образец —
//! `NavMapComponent`, `NavMapChunk`, `NavMapChunkType`, `NavMapSystem` (константы,
//! `GetTileIndex`, `NavMapBeacon`), `NavMapDoorComponent`, `WallComponent` SS14 @ 2f4a2aad.

use std::collections::BTreeMap;

use astrocore_ecs::GameTick;
use bevy_ecs::component::Component;
use serde::{Deserialize, Serialize};

/// Направлений на вид (`Directions`).
pub const DIRECTIONS: i32 = 4;
/// Сторона чанка в клетках (`ChunkSize`).
pub const CHUNK_SIZE: i32 = 8;
/// Клеток в чанке (`ArraySize`).
pub const ARRAY_SIZE: usize = (CHUNK_SIZE * CHUNK_SIZE) as usize;
/// Все направления одного вида (`AllDirMask`).
pub const ALL_DIR_MASK: i32 = (1 << DIRECTIONS) - 1;
/// Сдвиг вида в данных клетки (`NavMapChunkType`): пол, стена, шлюз.
pub const FLOOR: i32 = 0;
pub const WALL: i32 = DIRECTIONS;
pub const AIRLOCK: i32 = 2 * DIRECTIONS;
pub const FLOOR_MASK: i32 = ALL_DIR_MASK << FLOOR;
pub const WALL_MASK: i32 = ALL_DIR_MASK << WALL;
pub const AIRLOCK_MASK: i32 = ALL_DIR_MASK << AIRLOCK;

/// Номер клетки в чанке (`GetTileIndex`): столбец × сторону + строка.
pub fn tile_index(x: i32, y: i32) -> usize {
    (x * CHUNK_SIZE + y) as usize
}

/// Клетка в чанке по номеру (`GetTileFromIndex`).
pub fn tile_from_index(index: usize) -> (i32, i32) {
    let index = index as i32;
    (index / CHUNK_SIZE, index % CHUNK_SIZE)
}

/// Чанк карты (`NavMapChunk`).
#[derive(Debug, Clone, PartialEq)]
pub struct NavMapChunk {
    pub origin: (i32, i32),
    pub tile_data: [i32; ARRAY_SIZE],
    /// Такт последнего изменения (для частичного состояния).
    pub last_update: GameTick,
}

impl NavMapChunk {
    pub fn new(origin: (i32, i32)) -> Self {
        Self {
            origin,
            tile_data: [0; ARRAY_SIZE],
            last_update: GameTick::ZERO,
        }
    }
}

/// Маяк на карте (`NavMapBeacon`): цвет, надпись, место на гриде.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NavMapBeaconData {
    pub color: String,
    pub text: String,
    pub position: (f32, f32),
}

/// Навигационная карта грида (`NavMapComponent`). Восстанавливается по гриду — не
/// сохраняется.
#[derive(Component, Debug, Clone, Default, PartialEq)]
pub struct NavMap {
    pub chunks: BTreeMap<(i32, i32), NavMapChunk>,
    /// Маяки по ключу: на сервере — сущность маяка (`Entity::to_bits`), на клиенте — её
    /// сетевой номер (сетевые номера выдаются позже, чем грузится карта).
    pub beacons: BTreeMap<u64, NavMapBeaconData>,
    /// Области карты по владельцу (ключ — как у маяков).
    pub regions: super::regions::NavMapRegions,
}

/// Дверь, видная на карте шлюзом (`NavMapDoorComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NavMapDoor {}

/// Стена (`WallComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Wall {}
