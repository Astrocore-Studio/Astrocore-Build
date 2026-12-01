//! Взрывы (ADR-0008): очередь взрывов, заливка клеток от эпицентра с задержкой на
//! непроницаемых преградах — по каждому гриду и по космосу между ними — и обработка клеток
//! по тактам: урон сущностям, отбрасывание, ломка пола. Образец — `ExplosionSystem`
//! (`TileFill`, `GridMap`, `Airtight`, `Processing`, `Visuals`), `ExplosionTileFlood`,
//! `ExplosionGridTileFlood`, `ExplosionSpaceTileFlood`, `ExplosionPrototype`,
//! `ExplosiveComponent` и `ExplosionResistanceComponent` SS14 @ 2f4a2aad.
//!
//! Отличия (ADR-0008): взрыв идёт по этажу эпицентра; стойкость преград и края гридов
//! считаются при взрыве; пол ломается сразу при обработке клетки
//! (`explosion.incremental_tile`).
//!
//! Подмодули: `prototype` — вид взрыва, взрывчатка, защита, сила и радиус, стойкость;
//! `queue` — очередь и взрывчатка; `flood` — заливка клеток грида; `space_flood` — заливка
//! космоса; `grid_map` — края гридов; `tile_fill` — сборка заливок по волнам;
//! `processing` — обработка по тактам; `visuals` — вид для клиента.

mod flood;
mod grid_map;
mod processing;
mod prototype;
mod queue;
mod space_flood;
mod tile_fill;
mod visuals;

pub use flood::{SpaceFrame, Tile, TileLists};
pub use processing::{ActiveExplosion, ExplosionData};
pub use prototype::*;
pub use queue::*;
pub use tile_fill::{ExplosionTiles, explosion_tiles, get_local_grids};
pub use visuals::*;

use astrocore_console::{CVarDef, CVarFlags, ConfigWorldExt};
use astrocore_ecs::{EntityTerminating, EventWorldExt, GameWorldExt, RegistryWorldExt, Update};
use bevy_ecs::world::World;

use crate::Side;

const SERVER: CVarFlags = CVarFlags::SERVER;
/// Клеток за такт (`explosion.tiles_per_tick`).
pub const TILES_PER_TICK: CVarDef<i32> = CVarDef::new(
    "explosion.tiles_per_tick",
    100,
    SERVER,
    "Клеток взрыва за такт.",
);
/// Отбрасывать во всём взрыве, если он меньше этого (`explosion.throw_limit`).
pub const THROW_LIMIT: CVarDef<i32> = CVarDef::new(
    "explosion.throw_limit",
    400,
    SERVER,
    "Площадь взрыва, до которой отбрасывает везде.",
);
/// Наибольшая площадь (`explosion.max_area`).
pub const MAX_AREA: CVarDef<i32> = CVarDef::new(
    "explosion.max_area",
    3 * 256 * 256,
    SERVER,
    "Наибольшая площадь взрыва, клеток.",
);
/// Наибольшее число волн (`explosion.max_iterations`).
pub const MAX_ITERATIONS: CVarDef<i32> = CVarDef::new(
    "explosion.max_iterations",
    500,
    SERVER,
    "Наибольшее число волн взрыва.",
);
/// Время на взрывы за такт, мс (`explosion.max_tick_time`).
pub const MAX_TICK_TIME: CVarDef<f32> = CVarDef::new(
    "explosion.max_tick_time",
    7.0,
    SERVER,
    "Время на взрывы за такт, мс.",
);
/// Больше этого взрыв начинает обрабатываться со следующего такта
/// (`explosion.single_tick_area_limit`).
pub const SINGLE_TICK_AREA_LIMIT: CVarDef<i32> = CVarDef::new(
    "explosion.single_tick_area_limit",
    400,
    SERVER,
    "Площадь взрыва, которую можно начать в том же такте.",
);
/// Не пересобирать сети узлов во время взрыва (`explosion.node_sleep`).
pub const NODE_SLEEP: CVarDef<bool> = CVarDef::new(
    "explosion.node_sleep",
    true,
    SERVER,
    "Пауза пересборки сетей узлов во время взрыва.",
);
/// Может ли взрыв проломить пол до космоса (`explosion.can_create_vacuum`).
pub const CAN_CREATE_VACUUM: CVarDef<bool> = CVarDef::new(
    "explosion.can_create_vacuum",
    true,
    SERVER,
    "Взрыв может проломить пол в космос.",
);

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Explosive>();
    world.register_data_component::<ExplosionResistance>();
    astrocore_net::NetRegistryWorldExt::register_net_serde::<ExplosionVisuals>(world);
    if !side.is_server() {
        return;
    }
    world.register_cvar(&PERSISTENCE);
    world.subscribe::<ExplosionVisuals, EntityTerminating>(|world, entity, _| {
        if let Some(mut overrides) = world.get_resource_mut::<astrocore_net::PvsOverrides>() {
            overrides.global.retain(|e| *e != entity);
        }
    });
    for cvar in [
        &TILES_PER_TICK,
        &THROW_LIMIT,
        &MAX_AREA,
        &MAX_ITERATIONS,
        &SINGLE_TICK_AREA_LIMIT,
    ] {
        world.register_cvar(cvar);
    }
    world.register_cvar(&MAX_TICK_TIME);
    world.register_cvar(&CAN_CREATE_VACUUM);
    world.register_cvar(&NODE_SLEEP);
    world.init_resource::<Explosions>();
    world.add_game_systems(Update, processing::update);
}

#[cfg(test)]
mod tests;
