//! Программа «Манифест экипажа»: манифест станции, где лежит КПК; без станции — сообщение
//! о неудаче; при настройке `crewmanifest.unsecure` выключенной программа не ставится и
//! удаляется, включённой — ставится. Образец — `CrewManifestCartridgeSystem`,
//! `CrewManifestCartridgeComponent`, `CrewManifestUiState` SS14 @ 2f4a2aad.
//!
//! Как в SS14: при включении настройки программа ставится только в первый загрузчик и
//! перебор кончается (`return` в цикле).

use astrocore_console::{CVarDef, CVarFlags, ConfigWorldExt};
use astrocore_ecs::EventWorldExt;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::cartridge_loader::{
    CartridgeLoader, CartridgeUiReady, ProgramInstallationAttempt, install_program, program_with,
    uninstall_program, update_cartridge_ui_state,
};
use crate::crew_manifest::{CrewManifestEntries, crew_manifest};
use crate::examine::loc;

/// Прототип программы (`CartridgePrototypeName`).
const CARTRIDGE_PROTOTYPE: &str = "CrewManifestCartridge";

/// Манифест можно смотреть не только с консоли (`CCVars.CrewManifestUnsecure`).
pub const CREW_MANIFEST_UNSECURE: CVarDef<bool> = CVarDef::new(
    "crewmanifest.unsecure",
    true,
    CVarFlags::REPLICATED,
    "Манифест экипажа можно смотреть с КПК.",
);

/// Программа «Манифест экипажа» (`CrewManifestCartridgeComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CrewManifestCartridge {}

/// Состояние окна (`CrewManifestUiState`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CrewManifestUiState {
    pub station_name: String,
    pub entries: Option<CrewManifestEntries>,
}

fn update_ui_state(world: &mut World, program: Entity, loader: Entity) {
    let state = match crate::stations::owning_station(world, program) {
        None => CrewManifestUiState {
            station_name: loc(world, "crew-manifest-cartridge-loading-failed", &[]),
            entries: Some(CrewManifestEntries::default()),
        },
        Some(station) => {
            let (station_name, entries) = crew_manifest(world, station);
            CrewManifestUiState {
                station_name,
                entries,
            }
        }
    };
    update_cartridge_ui_state(world, loader, program, &state);
}

/// Настройка сменилась (`OnCrewManifestUnsecureChanged`).
fn on_unsecure_changed(world: &mut World, allowed: bool) {
    let mut loaders: Vec<Entity> = world
        .query_filtered::<Entity, bevy_ecs::query::With<CartridgeLoader>>()
        .iter(world)
        .collect();
    loaders.sort();
    for loader in loaders {
        if allowed {
            install_program(world, loader, CARTRIDGE_PROTOTYPE, false);
            return;
        }
        if let Some(program) = program_with::<CrewManifestCartridge>(world, loader) {
            uninstall_program(world, loader, program);
        }
    }
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<CrewManifestCartridge, CartridgeUiReady>(|world, program, event| {
        update_ui_state(world, program, event.loader);
    });
    world.subscribe_broadcast::<ProgramInstallationAttempt>(|world, event| {
        if event.prototype == CARTRIDGE_PROTOTYPE && !world.cvar(&CREW_MANIFEST_UNSECURE) {
            event.cancelled = true;
        }
    });
    world.subscribe_broadcast::<astrocore_console::CVarChanged>(|world, event| {
        if event.name == CREW_MANIFEST_UNSECURE.name {
            let allowed = world.cvar(&CREW_MANIFEST_UNSECURE);
            on_unsecure_changed(world, allowed);
        }
    });
}
