//! Режим дракона: брифинг с направлением на станцию и цель «зарядить разломы».
//! Образец — `DragonRuleSystem`, `CarpRiftsConditionSystem` SS14 @ 2f4a2aad.

use astrocore_ecs::EventWorldExt;
use astrocore_loc::LocArg;
use astrocore_map::{Transform, TransformWorldExt};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{CarpRiftsCondition, DragonRule};
use crate::antag_selection::{AfterAntagEntitySelected, send_briefing_to_entity};
use crate::examine::{format_direction, loc};
use crate::objectives::{ObjectiveGetProgress, number_target};
use crate::roles::{DragonRole, GetBriefing, mind_has_role};

/// Брифинг дракона (`MakeBriefing`): в какой стороне станция его карты.
pub fn make_briefing(world: &mut World, dragon: Entity) -> String {
    let mut direction = String::new();
    let map = world.get::<Transform>(dragon).and_then(Transform::map);
    let grid = map
        .and_then(|m| crate::stations::station_in_map(world, m))
        .and_then(|station| crate::emergency_shuttle::largest_grid(world, station));
    if let Some(grid) = grid
        && let (Some(station), Some(here)) =
            (world.map_coordinates(grid), world.map_coordinates(dragon))
    {
        let vector = station.position - here.position;
        direction = format_direction(world, astrocore_math::Direction::from_vec(vector));
    }
    loc(
        world,
        "dragon-role-briefing",
        &[("direction", LocArg::from(direction))],
    )
}

/// Прогресс цели (`CarpRiftsConditionSystem.GetProgress`).
pub fn carp_rifts_progress(charged: i32, target: i32) -> f32 {
    if target == 0 || charged >= target {
        return 1.0;
    }
    charged as f32 / target as f32
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<DragonRole, GetBriefing>(|world, _, event| {
        let Some(owned) = world
            .get::<crate::mind::Mind>(event.mind)
            .and_then(|m| m.owned_entity)
        else {
            return;
        };
        let text = make_briefing(world, owned);
        event.append(&text);
    });
    world.subscribe::<DragonRule, AfterAntagEntitySelected>(|world, _, event| {
        let Some(mind) = crate::mind::mind_of(world, event.entity) else {
            return;
        };
        if mind_has_role::<DragonRole>(world, mind).is_none() {
            return;
        }
        let text = make_briefing(world, event.entity);
        send_briefing_to_entity(world, event.entity, &text, None, None);
    });
    world.subscribe::<CarpRiftsCondition, ObjectiveGetProgress>(|world, objective, event| {
        let charged = world
            .get::<CarpRiftsCondition>(objective)
            .map_or(0, |c| c.rifts_charged);
        let target = number_target(world, objective);
        event.progress = Some(carp_rifts_progress(charged, target));
    });
}
