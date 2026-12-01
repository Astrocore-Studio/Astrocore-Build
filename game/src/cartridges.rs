//! Программы КПК: заметки, манифест экипажа, MedTek, список разыскиваемых, новости, NanoTask,
//! сетевой и журнальный зонды, навигатор. Загрузчик — `cartridge_loader.rs`,
//! фрагменты окон — `cartridges_ui.rs`. Образец — `Content.Shared/CartridgeLoader/Cartridges`,
//! `Content.Server/CartridgeLoader/Cartridges` SS14 @ 2f4a2aad.
//!
//! - [`notekeeper`] — заметки;
//! - [`crew_manifest`] — манифест экипажа;
//! - [`med_tek`] — медсканер в КПК;
//! - [`wanted_list`] — список разыскиваемых;
//! - [`news_reader`] — читалка новостей станции;
//! - [`nano_task`] — задачи с распечаткой;
//! - [`net_probe`] — адреса устройств сети;
//! - [`log_probe`] — журналы доступа считывателей;
//! - [`astro_nav`] — GPS в КПК.

pub mod astro_nav;
pub mod crew_manifest;
pub mod log_probe;
pub mod med_tek;
pub mod nano_task;
pub mod net_probe;
pub mod news_reader;
pub mod notekeeper;
pub mod wanted_list;

use astrocore_console::ConfigWorldExt;
use astrocore_ecs::RegistryWorldExt;
use bevy_ecs::world::World;

pub use astro_nav::AstroNavCartridge;
pub use crew_manifest::{CrewManifestCartridge, CrewManifestUiState};
pub use log_probe::{LogProbeCartridge, LogProbePrintMessage, LogProbeUiState, PulledAccessLog};
pub use med_tek::MedTekCartridge;
pub use nano_task::{
    NanoTaskCartridge, NanoTaskItem, NanoTaskItemAndId, NanoTaskPrinted, NanoTaskPriority,
    NanoTaskUiMessage, NanoTaskUiState,
};
pub use net_probe::{NetProbeCartridge, NetProbeUiState, ProbedNetworkDevice};
pub use news_reader::{
    NewsReaderCartridge, NewsReaderUiAction, NewsReaderUiMessage, NewsReaderUiState,
};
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
    world.register_data_component::<NewsReaderCartridge>();
    world.register_data_component::<NanoTaskCartridge>();
    world.register_data_component::<NanoTaskPrinted>();
    world.register_data_component::<NetProbeCartridge>();
    world.register_data_component::<LogProbeCartridge>();
    world.register_data_component::<AstroNavCartridge>();
    world.register_cvar(&crew_manifest::CREW_MANIFEST_UNSECURE);
    if !side.is_server() {
        return;
    }
    notekeeper::install(world);
    crew_manifest::install(world);
    med_tek::install(world);
    wanted_list::install(world);
    news_reader::install(world);
    nano_task::install(world);
    net_probe::install(world);
    log_probe::install(world);
    astro_nav::install(world);
}

#[cfg(test)]
mod tests;
