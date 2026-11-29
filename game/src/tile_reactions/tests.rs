use astrocore_map::{MapGrid, TileCoord};

use super::*;
use crate::testing::{station, world_with};

#[derive(Debug)]
struct EatHalf;

impl TileReactionKind for EatHalf {
    fn react(
        &self,
        _: &mut World,
        _: TileRef,
        _: &str,
        volume: FixedPoint2,
        _: &[ReagentData],
    ) -> FixedPoint2 {
        volume / FixedPoint2::new(2)
    }
}

#[test]
fn reagents_spend_volume_on_their_tile_reactions() {
    let mut world = world_with(
        r#"
- type: reagent
  id: Acid
  tileReactions:
  - !type:EatHalf {}
  - !type:Mystery {}
- type: reagent
  id: Water
"#,
    );
    world.register_tile_reaction("EatHalf", |_| Some(Arc::new(EatHalf)));
    let grid = station(&mut world);
    let coord = TileCoord::new(1, 1, 0);
    let tile = TileRef {
        grid,
        coord,
        tile: world.get::<MapGrid>(grid).unwrap().tile(coord),
    };
    let catalog = crate::solution::reagents(&mut world);
    let mut solution = Solution::of("Acid", FixedPoint2::new(10));
    solution.add_solution(&Solution::of("Water", FixedPoint2::new(4)), &catalog);
    do_tile_reactions(&mut world, tile, &mut solution);
    assert_eq!(solution.prototype_quantity("Acid"), FixedPoint2::new(5));
    assert_eq!(solution.prototype_quantity("Water"), FixedPoint2::new(4));
    assert_eq!(
        world
            .resource::<TileReactionRegistry>()
            .unknown
            .get("Mystery"),
        Some(&1)
    );
}
