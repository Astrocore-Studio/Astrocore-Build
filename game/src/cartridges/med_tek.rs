//! Программа MedTek: пока она стоит в загрузчике, КПК — медсканер. Образец —
//! `MedTekCartridgeSystem`, `MedTekCartridgeComponent` SS14 @ 2f4a2aad.
//!
//! Как в SS14: медсканер снимается, только когда в загрузчике не осталось ни одной
//! программы MedTek.

use astrocore_ecs::{EventWorldExt, LifecycleWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::cartridge_loader::{CartridgeAdded, CartridgeRemoved, program_with};
use crate::health_analyzer::HealthAnalyzer;

/// Программа MedTek (`MedTekCartridgeComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MedTekCartridge {}

pub(super) fn install(world: &mut World) {
    world.subscribe::<MedTekCartridge, CartridgeAdded>(|world, _, event| {
        world.ensure_comp::<HealthAnalyzer>(event.loader);
    });
    world.subscribe::<MedTekCartridge, CartridgeRemoved>(|world, _, event| {
        if program_with::<MedTekCartridge>(world, event.loader).is_none() {
            world.remove_comp::<HealthAnalyzer>(event.loader);
        }
    });
}
