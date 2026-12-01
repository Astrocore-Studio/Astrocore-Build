//! Якорь станции: включённый и закреплённый якорь делает грид неподвижным; выключился,
//! разрядился или откреплён — грид снова шаттл. Работающий якорь нельзя открепить. Образец
//! — `StationAnchorSystem`, `StationAnchorComponent` SS14 @ 2f4a2aad.
//!
//! Как в SS14: при появлении включённый якорь держит грид сразу, не дожидаясь заряда.

use astrocore_ecs::{EventWorldExt, MapInit, RegistryWorldExt};
use astrocore_map::{AnchorStateChanged, Transform};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use super::shuttle::{Shuttle, disable, enable};
use crate::anchorable::AnchorAttempt;
use crate::examine::loc;
use crate::gravity::{ChargedMachineActivated, ChargedMachineDeactivated};
use crate::popups::{PopupType, PopupWorldExt};

/// Якорь станции (`StationAnchorComponent`).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StationAnchor {
    #[serde(default = "yes")]
    pub switched_on: bool,
}

impl Default for StationAnchor {
    fn default() -> Self {
        Self { switched_on: true }
    }
}

fn yes() -> bool {
    true
}

/// Держать грид или отпустить (`SetStatus`).
pub fn set_status(world: &mut World, anchor: Entity, enabled: bool) {
    let Some(transform) = world.get::<Transform>(anchor) else {
        return;
    };
    let (grid, anchored) = (transform.grid(), transform.anchored());
    let Some(grid) = grid else {
        return;
    };
    if !anchored && enabled || world.get::<Shuttle>(grid).is_none() {
        return;
    }
    if enabled {
        disable(world, grid);
    } else {
        enable(world, grid);
    }
}

pub(super) fn register(world: &mut World) {
    world.register_data_component::<StationAnchor>();
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<StationAnchor, MapInit>(|world, anchor, _| {
        if world
            .get::<StationAnchor>(anchor)
            .is_some_and(|a| a.switched_on)
        {
            set_status(world, anchor, true);
        }
    });
    world.subscribe::<StationAnchor, ChargedMachineActivated>(|world, anchor, _| {
        set_status(world, anchor, true);
    });
    world.subscribe::<StationAnchor, ChargedMachineDeactivated>(|world, anchor, _| {
        set_status(world, anchor, false);
    });
    world.subscribe::<StationAnchor, AnchorAttempt>(|world, anchor, event| {
        if event.anchoring
            || !world
                .get::<StationAnchor>(anchor)
                .is_some_and(|a| a.switched_on)
        {
            return;
        }
        let text = loc(world, "station-anchor-unanchoring-failed", &[]);
        world.popup_entity_for(&text, anchor, event.user, PopupType::Medium);
        event.cancelled = true;
    });
    world.subscribe::<StationAnchor, AnchorStateChanged>(|world, anchor, event| {
        if !event.anchored {
            set_status(world, anchor, false);
        }
    });
}
