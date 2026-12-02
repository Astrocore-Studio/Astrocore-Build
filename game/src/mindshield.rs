//! Щит разума: имплант (или компонент на самом существе) защищает от обращения в
//! революцию; при вживлении снимает обращение с революционера и ломается у главы
//! революции; ложный щит Синдиката только показывается щитом. Статус щита собирается
//! событием с самого существа и его имплантов. Образец — `MindShieldSystem`,
//! `MindshieldImplantSystem`, `FakeMindShieldSystem`, `MindShieldComponent`,
//! `MindShieldStatusComponent`, `MindShieldImplantComponent`, `FakeMindShieldComponent`
//! SS14 @ 2f4a2aad.
//!
//! Как в SS14: статус пересчитывается при вживлении, извлечении, появлении и удалении
//! щита; ложный щит переключается действием с меткой и выключается при извлечении.
//! Отличие: в сообщениях — имя, а не опознанная личность. Нет пока: щита и ложного щита
//! на одежде (пересылки из инвентаря), хамелеона, значков щита над людьми.

use astrocore_ecs::{ComponentRemove, EventWorldExt, LifecycleWorldExt, MapInit, RegistryWorldExt};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::actions::ActionEvent;
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::examine::loc;
use crate::implants::relay::{ImplantRelay, relay_to_implants};
use crate::implants::{ImplantImplanted, ImplantRemoved, Implanted};
use crate::popups::{PopupType, PopupWorldExt};
use crate::revolution::{HeadRevolutionary, Revolutionary};
use crate::roles::RevolutionaryRole;

/// Щит разума (`MindShieldComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct MindShield {}

/// Статус щита существа (`MindShieldStatusComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MindShieldStatus {
    pub is_mindshielded: bool,
    pub is_visible: bool,
}

/// Имплант щита (`MindShieldImplantComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct MindShieldImplant {}

fn fake_tag() -> String {
    "FakeMindShieldImplant".into()
}
fn fake_action() -> String {
    "FakeMindShieldToggleAction".into()
}
fn enabled_popup() -> String {
    "fake-mindshield-enabled".into()
}
fn disabled_popup() -> String {
    "fake-mindshield-disabled".into()
}
fn yes() -> bool {
    true
}

/// Ложный щит (`FakeMindShieldComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FakeMindShield {
    #[serde(default)]
    pub is_enabled: bool,
    #[serde(default = "fake_tag")]
    pub action_tag: String,
    #[serde(default = "yes")]
    pub chameleon_controllable: bool,
    #[serde(default)]
    pub is_innate: bool,
    #[serde(default = "fake_action")]
    pub action: String,
    #[serde(default = "enabled_popup")]
    pub enabled_popup: String,
    #[serde(default = "disabled_popup")]
    pub disabled_popup: String,
}

/// Собрать статус щита (`GetMindShieldStatusEvent`).
#[derive(Debug, Clone, Copy, Default)]
pub struct GetMindShieldStatus {
    pub is_mindshielded: bool,
    pub is_visible: bool,
}

/// Пересчитать статус (`RefreshMindshieldStatus`).
pub fn refresh_mindshield_status(world: &mut World, entity: Entity) {
    let mut event = GetMindShieldStatus::default();
    world.raise(entity, &mut event);
    if !event.is_mindshielded && !event.is_visible {
        if world.get::<MindShieldStatus>(entity).is_some() {
            world.remove_comp::<MindShieldStatus>(entity);
        }
        return;
    }
    let status = MindShieldStatus {
        is_mindshielded: event.is_mindshielded,
        is_visible: event.is_visible,
    };
    match world.get_mut::<MindShieldStatus>(entity) {
        Some(mut current) => *current = status,
        None => {
            world.add_comp(entity, status);
        }
    }
}

/// Статус щита (`GetMindshieldStatus`): по последнему пересчёту.
pub fn mindshield_status(world: &World, entity: Entity) -> (bool, bool) {
    world
        .get::<MindShieldStatus>(entity)
        .map_or((false, false), |s| (s.is_mindshielded, s.is_visible))
}

/// Щит вживлён: революционер освобождается, глава революции ломает щит
/// (`MindshieldImplantSystem.OnImplantImplanted`).
fn on_mindshield_implanted(world: &mut World, implant: Entity, implanted: Entity) {
    if world.get::<HeadRevolutionary>(implanted).is_some() {
        let text = loc(world, "head-rev-break-mindshield", &[]);
        world.popup_entity(&text, implanted, PopupType::Small);
        world.queue_delete(implant);
        return;
    }
    let Some(stun) = world.get::<Revolutionary>(implanted).map(|r| r.stun_time) else {
        return;
    };
    if let Some(mind) = crate::mind::mind_of(world, implanted) {
        let text = format!(
            "{} was deconverted due to being implanted with a Mindshield.",
            world.entity_name(implanted)
        );
        add_admin_log(world, LogType::Mind, LogImpact::Medium, &text, &[], &[]);
        if crate::roles::mind_has_role::<RevolutionaryRole>(world, mind).is_some() {
            crate::roles::mind_remove_role::<RevolutionaryRole>(world, mind);
        }
    }
    let name = LocArg::from(world.entity_name(implanted));
    world.remove_comp::<Revolutionary>(implanted);
    crate::stun::try_update_paralyze_duration(
        world,
        implanted,
        Some(std::time::Duration::from_secs_f64(stun)),
        true,
    );
    let text = loc(world, "rev-break-control", &[("name", name)]);
    world.popup_entity(&text, implanted, PopupType::Small);
}

/// Переключить ложный щит (`OnToggleMindshield`).
fn on_toggle_fake(world: &mut World, entity: Entity, event: &mut ActionEvent) {
    if event.kind != "FakeMindShieldToggleEvent" {
        return;
    }
    let tag = crate::entity_effects::text(&event.data, "actionTag").unwrap_or_else(fake_tag);
    let Some(mut comp) = world.get_mut::<FakeMindShield>(entity) else {
        return;
    };
    if tag != comp.action_tag {
        return;
    }
    comp.is_enabled = !comp.is_enabled;
    let key = if comp.is_enabled {
        comp.enabled_popup.clone()
    } else {
        comp.disabled_popup.clone()
    };
    event.toggle = true;
    event.handled = true;
    let text = loc(world, &key, &[]);
    world.popup_entity_for(&text, event.performer, event.performer, PopupType::Small);
    refresh_mindshield_status(world, event.performer);
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<MindShield>();
    world.register_data_component::<MindShieldStatus>();
    astrocore_net::NetRegistryWorldExt::register_net_serde::<MindShieldStatus>(world);
    world.register_data_component::<MindShieldImplant>();
    world.register_data_component::<FakeMindShield>();
    if !side.is_server() {
        return;
    }
    // Статус собирается с имплантов (`RefRelayToImplantEvent<GetMindShieldStatusEvent>`).
    world.subscribe::<Implanted, GetMindShieldStatus>(|world, entity, event| {
        relay_to_implants(world, entity, event);
    });
    world.subscribe::<MindShield, GetMindShieldStatus>(|_, _, event| {
        event.is_mindshielded = true;
        event.is_visible = true;
    });
    world.subscribe::<MindShield, ImplantRelay<GetMindShieldStatus>>(|_, _, event| {
        event.args.is_mindshielded = true;
        event.args.is_visible = true;
    });
    world.subscribe::<FakeMindShield, ImplantRelay<GetMindShieldStatus>>(
        |world, implant, event| {
            let enabled = world
                .get::<FakeMindShield>(implant)
                .is_some_and(|f| f.is_enabled);
            event.args.is_visible |= enabled;
        },
    );
    world.subscribe::<FakeMindShield, GetMindShieldStatus>(|world, entity, event| {
        let enabled = world
            .get::<FakeMindShield>(entity)
            .is_some_and(|f| f.is_enabled);
        event.is_visible |= enabled;
    });
    world.subscribe::<MindShield, MapInit>(|world, entity, _| {
        refresh_mindshield_status(world, entity);
    });
    world.subscribe::<MindShield, ComponentRemove>(|world, entity, _| {
        refresh_mindshield_status(world, entity);
    });
    world.subscribe::<MindShield, ImplantImplanted>(|world, _, event| {
        refresh_mindshield_status(world, event.implanted);
    });
    world.subscribe::<MindShield, ImplantRemoved>(|world, _, event| {
        refresh_mindshield_status(world, event.implanted);
    });
    world.subscribe::<MindShieldImplant, ImplantImplanted>(|world, implant, event| {
        on_mindshield_implanted(world, implant, event.implanted);
    });
    world.subscribe::<FakeMindShield, ImplantImplanted>(|world, _, event| {
        refresh_mindshield_status(world, event.implanted);
    });
    world.subscribe::<FakeMindShield, ImplantRemoved>(|world, implant, event| {
        if let Some(mut comp) = world.get_mut::<FakeMindShield>(implant) {
            comp.is_enabled = false;
        }
        refresh_mindshield_status(world, event.implanted);
    });
    world.subscribe::<FakeMindShield, MapInit>(|world, entity, _| {
        let Some(comp) = world.get::<FakeMindShield>(entity).cloned() else {
            return;
        };
        if !comp.is_innate {
            return;
        }
        crate::actions::ActionsWorldExt::add_action(world, entity, &comp.action, None);
        refresh_mindshield_status(world, entity);
    });
    world.subscribe::<FakeMindShield, ComponentRemove>(|world, entity, _| {
        if world
            .get::<FakeMindShield>(entity)
            .is_some_and(|f| f.is_innate)
        {
            refresh_mindshield_status(world, entity);
        }
    });
    world.subscribe::<FakeMindShield, ActionEvent>(on_toggle_fake);
}

#[cfg(test)]
mod tests;
