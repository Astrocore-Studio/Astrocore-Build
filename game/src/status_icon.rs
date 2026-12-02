//! Значки статуса над сущностями: прототипы `statusIcon` и `jobIcon`, сбор значков на
//! клиенте событием, видимость, раскладка по краям спрайта (рисует движок, ADR-0026),
//! настройки показа; значок должности по ID-карте и рамка экипажа — через очки и шлемы,
//! дающие значки. Образец — `StatusIconPrototype`, `JobIconPrototype`, `StatusIconData`,
//! `StatusIconComponent`, `GetStatusIconsEvent`, `StatusIconSystem` и `StatusIconOverlay`
//! клиента, `EquipmentHudSystem`, `ShowJobIconsComponent`, `ShowCrewIconsComponent`,
//! `JobStatusComponent`, `SharedJobStatusSystem`, `JobStatusSystem` клиента,
//! `CCVars.GlobalStatusIconsEnabled`, `LocalStatusIconsEnabled` SS14 @ 2f4a2aad.
//!
//! Через очки также видны статус СБ, оперативники, щит разума и здоровье (`hud_icons`).
//!
//! Отличия: значок должности считает только сервер (в SS14 — и клиент); значки HUD
//! проверяются при каждом сборе, а не по событиям надевания; анимированные значки —
//! первым кадром.

mod components;
mod data;
mod hud;
mod hud_icons;
mod layout;
mod system;

pub use components::{
    GetStatusIconsEvent, JobStatus, ShowAntagIcons, ShowCrewIcons, ShowCriminalRecordIcons,
    ShowHealthIcons, ShowJobIcons, ShowMindShieldIcons, ShowSyndicateIcons, StatusIcon,
};
pub use data::{
    IconLayer, JOB_ICON_KIND, LocationPreference, STATUS_ICON_KIND, StatusIconData, icon_of,
    job_icon, status_icon,
};
pub use hud::{hud_active, hud_components};
pub use layout::{LaidIcon, layout};
pub use system::{
    GLOBAL_STATUS_ICONS_ENABLED, LOCAL_STATUS_ICONS_ENABLED, get_status_icons, icons_enabled,
    is_visible, local_player, update_id_holder_status, update_job_status,
};

use astrocore_console::ConfigWorldExt;
use astrocore_ecs::{EventWorldExt, RegistryWorldExt};
use astrocore_net::NetRegistryWorldExt;
use bevy_ecs::world::World;

use crate::Side;
use crate::hands::{DidEquipHand, DidUnequipHand};
use crate::inventory::{Equipped, Unequipped};

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<StatusIcon>();
    world.register_data_component::<JobStatus>();
    world.register_net_serde::<JobStatus>();
    world.register_data_component::<ShowJobIcons>();
    world.register_data_component::<ShowCrewIcons>();
    world.register_data_component::<ShowCriminalRecordIcons>();
    world.register_data_component::<ShowSyndicateIcons>();
    world.register_data_component::<ShowMindShieldIcons>();
    world.register_data_component::<ShowAntagIcons>();
    world.register_data_component::<ShowHealthIcons>();
    world.register_net_serde::<ShowAntagIcons>();
    world.register_cvar(&GLOBAL_STATUS_ICONS_ENABLED);
    world.register_cvar(&LOCAL_STATUS_ICONS_ENABLED);
    match side {
        Side::Server => {
            world.subscribe::<JobStatus, Equipped>(|world, entity, _| {
                update_job_status(world, entity)
            });
            world.subscribe::<JobStatus, Unequipped>(|world, entity, _| {
                update_job_status(world, entity)
            });
            world.subscribe::<JobStatus, DidEquipHand>(|world, entity, _| {
                update_job_status(world, entity)
            });
            world.subscribe::<JobStatus, DidUnequipHand>(|world, entity, _| {
                update_job_status(world, entity)
            });
        }
        Side::Client => {
            world.subscribe::<JobStatus, GetStatusIconsEvent>(system::on_get_job_icons);
            world.subscribe::<crate::criminal_records::CriminalRecordIcon, GetStatusIconsEvent>(
                hud_icons::on_criminal_record,
            );
            world.subscribe::<crate::nukeops::NukeOperative, GetStatusIconsEvent>(
                hud_icons::on_syndicate,
            );
            world.subscribe::<StatusIcon, GetStatusIconsEvent>(hud_icons::on_mind_shield);
            world.subscribe::<crate::damage::Injurable, GetStatusIconsEvent>(hud_icons::on_health);
        }
    }
}

#[cfg(test)]
mod tests;
