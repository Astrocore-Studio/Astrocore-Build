//! Программы КПК: заметки, манифест экипажа, MedTek, список разыскиваемых. Загрузчик — `cartridge_loader.rs`,
//! фрагменты окон — `cartridges_ui.rs`. Образец — `Content.Shared/CartridgeLoader/Cartridges`,
//! `Content.Server/CartridgeLoader/Cartridges` SS14 @ 2f4a2aad.
//!
//! - [`notekeeper`] — заметки;
//! - [`crew_manifest`] — манифест экипажа;
//! - [`med_tek`] — медсканер в КПК;
//! - [`wanted_list`] — список разыскиваемых.
//!
//! Нет пока: новостей, задач (NanoTask), сетевых зондов (NetProbe,
//! LogProbe), навигатора (AstroNav — вместе с GPS).

pub mod crew_manifest;
pub mod med_tek;
pub mod notekeeper;
pub mod wanted_list;

use astrocore_console::ConfigWorldExt;
use astrocore_ecs::RegistryWorldExt;
use bevy_ecs::world::World;

pub use crew_manifest::{CrewManifestCartridge, CrewManifestUiState};
pub use med_tek::MedTekCartridge;
pub use notekeeper::{
    NotekeeperCartridge, NotekeeperUiAction, NotekeeperUiMessage, NotekeeperUiState,
};
pub use wanted_list::{WantedListCartridge, WantedListUiState, WantedRecord};

use crate::Side;

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<NotekeeperCartridge>();
    world.register_data_component::<CrewManifestCartridge>();
    world.register_data_component::<MedTekCartridge>();
    world.register_data_component::<WantedListCartridge>();
    world.register_cvar(&crew_manifest::CREW_MANIFEST_UNSECURE);
    if !side.is_server() {
        return;
    }
    notekeeper::install(world);
    crew_manifest::install(world);
    med_tek::install(world);
    wanted_list::install(world);
}

#[cfg(test)]
mod tests;
