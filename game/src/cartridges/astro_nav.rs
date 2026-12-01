//! AstroNav: пока программа стоит в загрузчике, сам загрузчик (КПК) — ручной GPS; снимается,
//! только когда в загрузчике не осталось ни одной такой программы. Образец —
//! `AstroNavCartridgeSystem`, `AstroNavCartridgeComponent` SS14 @ 2f4a2aad.

use astrocore_ecs::EventWorldExt;
use bevy_ecs::component::Component;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::cartridge_loader::{CartridgeAdded, CartridgeRemoved, program_with};
use crate::gps::HandheldGps;

/// Программа AstroNav (`AstroNavCartridgeComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AstroNavCartridge {}

pub(super) fn install(world: &mut World) {
    world.subscribe::<AstroNavCartridge, CartridgeAdded>(|world, _, event| {
        if world.get::<HandheldGps>(event.loader).is_none() {
            world
                .entity_mut(event.loader)
                .insert(HandheldGps::default());
        }
    });
    world.subscribe::<AstroNavCartridge, CartridgeRemoved>(|world, _, event| {
        if program_with::<AstroNavCartridge>(world, event.loader).is_none() {
            world.entity_mut(event.loader).remove::<HandheldGps>();
        }
    });
}
