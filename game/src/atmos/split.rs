//! Раскол грида: новые гриды получают атмосферу, их клетки — воздух, пламя, теплоёмкость,
//! температуру и перепад давления прежних клеток; клетки пересчитываются. Образец —
//! `AtmosphereSystem.GridAtmosphere.OnGridSplit` SS14 @ 2f4a2aad.
//!
//! Как в SS14: клетка нового грида берёт данные клетки старого с тем же номером, хотя после
//! сдвига начала нового грида это уже другая клетка.

use astrocore_map::{MapGrid, TileCoord};
use astrocore_physics::GridSplit;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::{GridAtmosphere, ensure_grid_atmosphere};

fn on_grid_split(world: &mut World, grid: Entity, event: &GridSplit) {
    for new_grid in event.new_grids.clone() {
        let Some(map_grid) = world.get::<MapGrid>(new_grid) else {
            continue;
        };
        let levels: Vec<i16> = map_grid.levels().collect();
        let tiles: Vec<TileCoord> = levels
            .into_iter()
            .flat_map(|z| map_grid.tiles_on_level(z).map(|(tile, _)| tile))
            .collect();
        ensure_grid_atmosphere(world, new_grid);
        for tile in tiles {
            let Some(old) = world
                .get::<GridAtmosphere>(grid)
                .and_then(|atmos| atmos.tile_at(tile))
                .cloned()
            else {
                continue;
            };
            if let Some(mut atmos) = world.get_mut::<GridAtmosphere>(new_grid) {
                let index = atmos.get_or_new(tile, false);
                let new = atmos.tile_mut(index);
                new.air = old.air.clone();
                new.hotspot = old.hotspot;
                new.heat_capacity = old.heat_capacity;
                new.temperature = old.temperature;
                new.pressure_difference = old.pressure_difference;
                new.pressure_direction = old.pressure_direction;
                atmos.invalidate(tile);
            }
            if let Some(mut atmos) = world.get_mut::<GridAtmosphere>(grid) {
                atmos.invalidate(tile);
            }
        }
    }
}

pub(super) fn install(world: &mut World) {
    use astrocore_ecs::EventWorldExt;
    world.subscribe::<GridAtmosphere, GridSplit>(|world, grid, event| {
        let event = event.clone();
        on_grid_split(world, grid, &event);
    });
}
