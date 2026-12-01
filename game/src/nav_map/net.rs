//! Состояние навигационной карты для клиента: клиенту, ещё не знающему грид, — вся карта;
//! иначе — только изменённые с прошлой передачи чанки, список всех чанков (лишние клиент
//! убирает) и все маяки. Образец — `NavMapSystem.OnGetState`, `NavMapState`,
//! `NavMapDeltaState`, `ClientNavMapSystem.OnHandleState` SS14 @ 2f4a2aad.
//!
//! Нет пока: областей карты (`RegionProperties`) — вместе с консолями атмосферы и
//! энергосети.

use astrocore_ecs::GameTick;
use astrocore_net::{NetComponent, NetEntity, NetError, WriteContext};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use super::components::{ARRAY_SIZE, NavMap, NavMapBeaconData, NavMapChunk};

type ChunkData = ((i32, i32), Vec<i32>);
type Beacons = Vec<(NetEntity, NavMapBeaconData)>;

/// Состояние карты (`NavMapState`, `NavMapDeltaState`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum NavMapState {
    Full {
        chunks: Vec<ChunkData>,
        beacons: Beacons,
    },
    Delta {
        modified_chunks: Vec<ChunkData>,
        beacons: Beacons,
        all_chunks: Vec<(i32, i32)>,
    },
}

/// Состояние для клиента, у которого карта есть с такта `since` (`OnGetState`); маяки —
/// по сетевым номерам их сущностей.
pub fn state_since(world: &World, nav: &NavMap, since: GameTick) -> NavMapState {
    let beacons = nav
        .beacons
        .iter()
        .filter_map(|(key, data)| {
            let entity = Entity::try_from_bits(*key)?;
            Some((world.get::<NetEntity>(entity).copied()?, data.clone()))
        })
        .collect();
    if since == GameTick::ZERO {
        return NavMapState::Full {
            chunks: nav
                .chunks
                .iter()
                .map(|(origin, c)| (*origin, c.tile_data.to_vec()))
                .collect(),
            beacons,
        };
    }
    NavMapState::Delta {
        modified_chunks: nav
            .chunks
            .iter()
            .filter(|(_, c)| c.last_update >= since)
            .map(|(origin, c)| (*origin, c.tile_data.to_vec()))
            .collect(),
        beacons,
        all_chunks: nav.chunks.keys().copied().collect(),
    }
}

/// Применить состояние к карте клиента (`OnHandleState`).
pub fn apply_state(nav: &mut NavMap, state: NavMapState) {
    let (modified, beacons) = match state {
        NavMapState::Full { chunks, beacons } => {
            nav.chunks
                .retain(|origin, _| chunks.iter().any(|(o, _)| o == origin));
            (chunks, beacons)
        }
        NavMapState::Delta {
            modified_chunks,
            beacons,
            all_chunks,
        } => {
            nav.chunks.retain(|origin, _| all_chunks.contains(origin));
            (modified_chunks, beacons)
        }
    };
    for (origin, data) in modified {
        let mut chunk = NavMapChunk::new(origin);
        for (slot, value) in chunk
            .tile_data
            .iter_mut()
            .zip(data.into_iter().take(ARRAY_SIZE))
        {
            *slot = value;
        }
        nav.chunks.insert(origin, chunk);
    }
    nav.beacons = beacons
        .into_iter()
        .map(|(net, data)| (u64::from(net.0), data))
        .collect();
}

impl NetComponent for NavMap {
    const NAME: &'static str = "NavMap";

    fn write(&self, world: &World, _: Entity, ctx: &WriteContext, out: &mut Vec<u8>) {
        let state = state_since(world, self, ctx.since);
        if let Ok(bytes) = postcard::to_extend(&state, std::mem::take(out)) {
            *out = bytes;
        }
    }

    fn apply(world: &mut World, entity: Entity, bytes: &[u8]) -> Result<(), NetError> {
        let state: NavMapState = postcard::from_bytes(bytes)?;
        let mut nav = world.get::<NavMap>(entity).cloned().unwrap_or_default();
        apply_state(&mut nav, state);
        world.entity_mut(entity).insert(nav);
        Ok(())
    }
}
