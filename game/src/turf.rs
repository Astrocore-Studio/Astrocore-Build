//! Помощники тайлов: клетки грида в круге, космос ли тайл. Образец —
//! `SharedMapSystem.GetTilesIntersecting(Circle)` Robust и `TurfSystem.IsSpace`
//! SS14 @ 2f4a2aad.

use astrocore_map::{MapCoordinates, MapGrid, TileCoord, TransformWorldExt};
use astrocore_math::Vec2;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

/// Клетки грида, чей квадрат задевает круг (`GetTilesIntersecting(Circle, ignoreEmpty)`).
pub fn tiles_in_circle(
    world: &World,
    grid: Entity,
    center: MapCoordinates,
    radius: f32,
    ignore_empty: bool,
) -> Vec<TileCoord> {
    let (Some(placement), Some(map_grid)) =
        (world.world_transform(grid), world.get::<MapGrid>(grid))
    else {
        return Vec::new();
    };
    let local = placement.to_local(center.position);
    let level = center.z - placement.level;
    let (low, high) = (
        (local - Vec2::splat(radius)).floor(),
        (local + Vec2::splat(radius)).ceil(),
    );
    let mut cells = Vec::new();
    for x in low.x as i32..high.x as i32 {
        for y in low.y as i32..high.y as i32 {
            let nearest = Vec2::new(
                local.x.clamp(x as f32, x as f32 + 1.0),
                local.y.clamp(y as f32, y as f32 + 1.0),
            );
            let cell = TileCoord::new(x, y, level);
            if (nearest - local).length() <= radius
                && (!ignore_empty || !map_grid.tile(cell).is_empty())
            {
                cells.push(cell);
            }
        }
    }
    cells
}

/// Космос ли клетка грида (`TurfSystem.IsSpace`): пустая или с атмосферой карты.
pub fn is_space_at(world: &mut World, grid: Entity, cell: TileCoord) -> bool {
    let Some(tile) = world.get::<MapGrid>(grid).map(|g| g.tile(cell)) else {
        return true;
    };
    tile.type_id == 0 || crate::atmos::is_space_tile(world, tile.type_id)
}
