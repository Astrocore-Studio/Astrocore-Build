//! Электромагнит (emag) и взломщик доступа: клик устройством по цели поднимает на ней
//! `GotEmagged`; если система цели взлом приняла (`handled`), тратится заряд, пишется журнал
//! администратора, а цель получает отметку `Emagged` с видом взлома (если взлом не
//! повторяемый). Образец — `EmagSystem`, `EmagComponent`, `EmaggedComponent`, `EmagType`,
//! `GotEmaggedEvent` SS14 @ 2f4a2aad.
//!
//! Как в SS14: цель с тегом неуязвимости устройства (`EmagImmune`, у взломщика доступа —
//! `AccessBreakerImmune`) не взламывается; пустое устройство пишет «нет зарядов»; заряд
//! тратится только при успехе. Устройство без `LimitedCharges` бесконечно. Виды взлома —
//! битовые флаги: `Interaction` (поведение машин), `Access` (замки, двери, считыватели).
//! Нет пока: сброса флага `Access` настройщиком доступа
//! (`OnAccessOverriderAccessUpdatedEvent`) — настройщика доступа ещё нет.

use std::fmt;

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{EventWorldExt, LifecycleWorldExt, RegistryWorldExt};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_net::NetRegistryWorldExt;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::Side;
use crate::admin_logs::{LogImpact, LogType, add_admin_log, player_of};
use crate::examine::loc;
use crate::interaction::AfterInteract;
use crate::limited_charges;
use crate::popups::{PopupType, PopupWorldExt};
use crate::tag::TagWorldExt;

/// Виды взлома (`EmagType`, флаги).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct EmagType(pub u32);

impl EmagType {
    pub const NONE: Self = Self(0);
    pub const ALL: Self = Self(!0);
    pub const INTERACTION: Self = Self(1 << 1);
    pub const ACCESS: Self = Self(1 << 2);

    const NAMED: [(&'static str, Self); 2] =
        [("Interaction", Self::INTERACTION), ("Access", Self::ACCESS)];

    /// Все флаги `flag` есть в `self` (`CompareFlag`).
    pub fn contains(self, flag: Self) -> bool {
        self.0 & flag.0 == flag.0
    }

    /// Разбор имени, как `Enum.Parse` для флагов: `Access`, `All`, `Interaction, Access`.
    pub fn parse(text: &str) -> Option<Self> {
        let mut result = Self::NONE;
        for part in text.split(',').map(str::trim) {
            let flag = match part {
                "None" => Self::NONE,
                "All" => Self::ALL,
                other => Self::NAMED.iter().find(|(name, _)| *name == other)?.1,
            };
            result |= flag;
        }
        Some(result)
    }
}

impl std::ops::BitOr for EmagType {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl std::ops::BitOrAssign for EmagType {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl fmt::Display for EmagType {
    /// Как `Enum.ToString` для флагов: точное имя, иначе имена флагов через запятую.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::NONE => return f.write_str("None"),
            Self::ALL => return f.write_str("All"),
            _ => {}
        }
        let names: Vec<&str> = Self::NAMED
            .iter()
            .filter(|(_, flag)| self.contains(*flag))
            .map(|(name, _)| *name)
            .collect();
        let known = Self::NAMED.iter().fold(0, |acc, (_, flag)| acc | flag.0);
        if names.is_empty() || self.0 & !known != 0 {
            return write!(f, "{}", self.0);
        }
        f.write_str(&names.join(", "))
    }
}

impl Serialize for EmagType {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for EmagType {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text)
            .ok_or_else(|| serde::de::Error::custom(format!("неизвестный EmagType: {text}")))
    }
}

fn immune_tag() -> String {
    "EmagImmune".into()
}
fn interaction() -> EmagType {
    EmagType::INTERACTION
}
fn sparks() -> SoundSpecifier {
    SoundSpecifier::collection("sparks")
}

/// Устройство взлома (`EmagComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Emag {
    /// Тег неуязвимых целей.
    #[serde(default = "immune_tag")]
    pub emag_immune_tag: String,
    #[serde(default = "interaction")]
    pub emag_type: EmagType,
    #[serde(default = "sparks")]
    pub emag_sound: SoundSpecifier,
}

/// Отметка взломанного (`EmaggedComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Emagged {
    #[serde(default)]
    pub emag_type: EmagType,
}

/// Цель взламывают (`GotEmaggedEvent`). Поднимается на цели. Система цели проверяет вид
/// взлома и то, что цель ещё не взломана, и ставит `handled`. `repeatable` — отметку
/// `Emagged` не ставить.
#[derive(Debug, Clone, Copy)]
pub struct GotEmagged {
    pub user: Entity,
    pub kind: EmagType,
    pub handled: bool,
    pub repeatable: bool,
}

impl GotEmagged {
    pub fn new(user: Entity, kind: EmagType) -> Self {
        Self {
            user,
            kind,
            handled: false,
            repeatable: false,
        }
    }
}

/// Взломана ли цель с флагом (`CheckFlag`).
pub fn check_flag(world: &World, target: Entity, flag: EmagType) -> bool {
    world
        .get::<Emagged>(target)
        .is_some_and(|e| e.emag_type.contains(flag))
}

/// Обычная проверка обработчика с видом `Interaction`: вид подходит и цель ещё не взломана.
pub fn interaction_applies(world: &World, target: Entity, event: &GotEmagged) -> bool {
    event.kind.contains(EmagType::INTERACTION) && !check_flag(world, target, EmagType::INTERACTION)
}

/// Взломать цель устройством (`TryEmagEffect`). `custom` заменяет вид взлома устройства.
pub fn try_emag_effect(
    world: &mut World,
    emag: Entity,
    user: Entity,
    target: Entity,
    custom: Option<EmagType>,
) -> bool {
    let Some(component) = world.get::<Emag>(emag).cloned() else {
        return false;
    };
    if world.has_tag(target, &component.emag_immune_tag) {
        return false;
    }
    if limited_charges::is_empty(world, emag) {
        let text = loc(world, "emag-no-charges", &[]);
        world.popup_entity_for(&text, user, user, PopupType::Small);
        return false;
    }
    let kind = custom.unwrap_or(component.emag_type);
    let mut event = GotEmagged::new(user, kind);
    world.raise(target, &mut event);
    if !event.handled {
        return false;
    }
    let target_arg = LocArg::from(world.entity_arg(target));
    let text = loc(world, "emag-success", &[("target", target_arg)]);
    world.popup_entity_for(&text, user, user, PopupType::Medium);
    world.play_entity(&component.emag_sound, emag, None);
    let message = format!(
        "{} emagged {} with flag(s): {kind}",
        world.entity_name(user),
        world.entity_name(target)
    );
    let players: Vec<_> = player_of(world, user).into_iter().collect();
    add_admin_log(
        world,
        LogType::Emag,
        LogImpact::High,
        &message,
        &[],
        &players,
    );
    limited_charges::try_use_charge(world, emag);
    if !event.repeatable {
        match world.get_mut::<Emagged>(target) {
            Some(mut emagged) => emagged.emag_type |= kind,
            None => {
                world.add_comp(target, Emagged { emag_type: kind });
            }
        }
    }
    true
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Emag>();
    world.register_net_serde::<Emag>();
    world.register_data_component::<Emagged>();
    world.register_net_serde::<Emagged>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<Emag, AfterInteract>(|world, emag, event| {
        let Some(target) = event.target else {
            return;
        };
        if !event.can_reach {
            return;
        }
        event.handled = try_emag_effect(world, emag, event.user, target, None);
    });
}

#[cfg(test)]
mod tests;
