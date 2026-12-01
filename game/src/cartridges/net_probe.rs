//! NetProbe: щелчок КПК по устройству сети запоминает его имя, адрес, частоту и сеть (не
//! больше 9, старые уходят; уже записанный адрес не повторяется), звук сканирования и
//! сообщение у курсора. Образец — `NetProbeCartridgeSystem`, `NetProbeCartridgeComponent`,
//! `NetProbeUiState`, `ProbedNetworkDevice` SS14 @ 2f4a2aad.

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_ecs::EventWorldExt;
use astrocore_loc::{EntityNameWorldExt, LocArg};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::cartridge_loader::{CartridgeRelayed, CartridgeUiReady, update_cartridge_ui_state};
use crate::device_network::{
    DeviceNetwork, address_of, frequency_to_string, net_id_to_localized_name,
};
use crate::examine::loc;
use crate::interaction::AfterInteract;
use crate::popups::{PopupType, PopupWorldExt};

/// Записанное устройство (`ProbedNetworkDevice`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ProbedNetworkDevice {
    pub name: String,
    pub address: String,
    pub frequency: String,
    pub net_id: String,
}

fn max_saved_devices() -> usize {
    9
}

fn sound_scan() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Machines/scan_finish.ogg")
}

/// Программа NetProbe (`NetProbeCartridgeComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetProbeCartridge {
    #[serde(default)]
    pub probed_devices: Vec<ProbedNetworkDevice>,
    #[serde(default = "max_saved_devices")]
    pub max_saved_devices: usize,
    #[serde(default = "sound_scan")]
    pub sound_scan: SoundSpecifier,
}

impl Default for NetProbeCartridge {
    fn default() -> Self {
        Self {
            probed_devices: Vec::new(),
            max_saved_devices: max_saved_devices(),
            sound_scan: sound_scan(),
        }
    }
}

/// Состояние окна (`NetProbeUiState`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NetProbeUiState {
    pub probed_devices: Vec<ProbedNetworkDevice>,
}

fn update_ui_state(world: &mut World, program: Entity, loader: Entity) {
    let Some(probed_devices) = world
        .get::<NetProbeCartridge>(program)
        .map(|c| c.probed_devices.clone())
    else {
        return;
    };
    update_cartridge_ui_state(world, loader, program, &NetProbeUiState { probed_devices });
}

/// Записать устройство под щелчком (`AfterInteract`).
fn after_interact(world: &mut World, program: Entity, loader: Entity, args: &AfterInteract) {
    if args.handled || !args.can_reach {
        return;
    }
    let Some(target) = args.target else {
        return;
    };
    let Some(network) = world.get::<DeviceNetwork>(target).cloned() else {
        return;
    };
    let address = address_of(world, target);
    let Some(comp) = world.get::<NetProbeCartridge>(program).cloned() else {
        return;
    };
    if comp.probed_devices.iter().any(|d| d.address == address) {
        return;
    }
    let mut sound = comp.sound_scan.clone();
    let mut params = sound.params();
    params.volume -= 2.0;
    params.variation = Some(0.2);
    sound = sound.with_params(params);
    world.play_entity(&sound, target, None);
    let name = world.entity_name(target);
    let text = loc(
        world,
        "net-probe-scan",
        &[("device", LocArg::from(name.clone()))],
    );
    world.popup_cursor(&text, args.user, PopupType::Small);
    let device = ProbedNetworkDevice {
        name,
        address,
        frequency: frequency_to_string(network.receive_frequency),
        net_id: net_id_to_localized_name(world, network.device_net_id),
    };
    if let Some(mut comp) = world.get_mut::<NetProbeCartridge>(program) {
        if comp.probed_devices.len() >= comp.max_saved_devices && !comp.probed_devices.is_empty() {
            comp.probed_devices.remove(0);
        }
        comp.probed_devices.push(device);
    }
    update_ui_state(world, program, loader);
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<NetProbeCartridge, CartridgeUiReady>(|world, program, event| {
        update_ui_state(world, program, event.loader);
    });
    world.subscribe::<NetProbeCartridge, CartridgeRelayed<AfterInteract>>(
        |world, program, event| {
            let (loader, args) = (event.loader, event.args);
            after_interact(world, program, loader, &args);
        },
    );
}
