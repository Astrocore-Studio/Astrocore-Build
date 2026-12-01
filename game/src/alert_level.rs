//! Уровни тревоги станции: уровень на сущности станции, выбор из доступных (выбираемых), пауза
//! между сменами (`game.alert_level_change_delay`), блокировка выбора у особых уровней,
//! объявление станции цветом уровня и его звук, табло на стенах (вид по уровню и питанию),
//! время прилёта шаттла эвакуации по уровню, команда `setalertlevel`. Образец —
//! `AlertLevelSystem`, `AlertLevelComponent`, `AlertLevelPrototype`, `AlertLevelDisplaySystem`
//! сервера и клиента, `SetAlertLevelCommand`, `CCVars.GameAlertLevelChangeDelay` SS14 @
//! 2f4a2aad. Выбор уровня — в окне консоли связи (`communications.rs`).
//!
//! Как в SS14: имя, объявление и указания уровня «станции» (`AlertLevelName(station)` и
//! соседи) берутся от уровня по умолчанию, а не от текущего. Нет пока: цвета аварийного
//! света по уровню (`EmergencyLightColor`).

use std::time::Duration;

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_console::{
    CVarDef, CVarFlags, ConfigWorldExt, ConsoleCommand, ConsoleShell, ConsoleWorldExt,
};
use astrocore_ecs::{
    ComponentInit, EventWorldExt, GameTime, GameWorldExt, RegistryWorldExt, Update,
};
use astrocore_math::Color;
use astrocore_net::{AppearanceWorldExt, NetRegistryWorldExt, NetTarget};
use astrocore_prototypes::Prototypes;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::examine::loc;
use crate::power::PowerChanged;

/// Пауза между сменами уровня, с (`GameAlertLevelChangeDelay`).
pub const ALERT_LEVEL_CHANGE_DELAY: CVarDef<i32> = CVarDef::new(
    "game.alert_level_change_delay",
    30,
    CVarFlags::SERVERONLY,
    "Через сколько секунд после смены уровня тревоги его можно сменить снова",
);
/// Ключи вида табло (`AlertLevelDisplay`).
pub const DISPLAY_CURRENT_LEVEL: &str = "enum.AlertLevelDisplay.CurrentLevel";
pub const DISPLAY_POWERED: &str = "enum.AlertLevelDisplay.Powered";
pub const DISPLAY_LAYER: &str = "enum.AlertLevelDisplay.Layer";

const FALLBACK_NAME: &str = "generic-unknown-title";
const FALLBACK_ANNOUNCEMENT: &str = "alert-level-unknown-announcement";
const FALLBACK_INSTRUCTIONS: &str = "alert-level-unknown-instructions";

/// Уровень тревоги (`AlertLevelPrototype`).
#[derive(Debug, Clone, PartialEq)]
pub struct AlertLevelPrototype {
    pub id: String,
    pub name: String,
    pub selectable: bool,
    pub disable_selection: bool,
    pub announcement: Option<String>,
    pub instructions: Option<String>,
    pub sound: Option<SoundSpecifier>,
    pub color: Color,
    pub emergency_light_color: Color,
    pub force_enable_emergency_lights: bool,
    pub shuttle_time: Duration,
}

/// Прототип уровня по идентификатору (с наследованием).
pub fn alert_level_prototype(world: &World, id: &str) -> Option<AlertLevelPrototype> {
    let node = world
        .get_resource::<Prototypes>()?
        .resolved_node("alertLevel", id)?;
    let text = |key: &str| crate::entity_effects::text(node, key);
    let flag = |key: &str| crate::entity_effects::flag(node, key);
    let color = |key: &str, default: &str| {
        text(key)
            .and_then(|c| Color::parse(&c))
            .or_else(|| Color::parse(default))
            .unwrap_or(Color::WHITE)
    };
    let shuttle = crate::entity_effects::text(node, "shuttleTime")
        .and_then(|t| parse_time_span(&t))
        .unwrap_or(Duration::from_secs(300));
    Some(AlertLevelPrototype {
        id: id.to_owned(),
        name: text("name").unwrap_or_default(),
        selectable: flag("selectable").unwrap_or(true),
        disable_selection: flag("disableSelection").unwrap_or(false),
        announcement: text("announcement"),
        instructions: text("instructions"),
        sound: crate::entity_effects::field(node, "sound"),
        color: color("color", "#FFFFFF"),
        emergency_light_color: color("emergencyLightColor", "#FF4020"),
        force_enable_emergency_lights: flag("forceEnableEmergencyLights").unwrap_or(false),
        shuttle_time: shuttle,
    })
}

/// Время из данных: `HH:MM:SS`, `MM:SS`, секунды числом или число с единицей `s`, `m`, `h`
/// (`TimeSpan`, `TimeSpanExt.TryTimeSpan` Robust: `1.5h`, `8m`).
pub(crate) fn parse_time_span(text: &str) -> Option<Duration> {
    let trimmed = text.trim();
    if let Some(last) = trimmed.chars().last()
        && !trimmed.contains([',', ' ', ':'])
        && trimmed.parse::<f64>().is_err()
    {
        let number: f64 = trimmed[..trimmed.len() - last.len_utf8()].parse().ok()?;
        let seconds = match last {
            's' | 'S' => number,
            'm' | 'M' => number * 60.0,
            'h' | 'H' => number * 3600.0,
            _ => return None,
        };
        return (seconds >= 0.0).then(|| Duration::from_secs_f64(seconds));
    }
    let parts: Vec<f64> = text
        .split(':')
        .map(|p| p.trim().parse::<f64>())
        .collect::<Result<_, _>>()
        .ok()?;
    let seconds = match parts.as_slice() {
        [s] => *s,
        [m, s] => m * 60.0 + s,
        [h, m, s] => h * 3600.0 + m * 60.0 + s,
        [d, h, m, s] => d * 86400.0 + h * 3600.0 + m * 60.0 + s,
        _ => return None,
    };
    (seconds >= 0.0).then(|| Duration::from_secs_f64(seconds))
}

fn green() -> String {
    "Green".into()
}

/// Уровень тревоги станции (`AlertLevelComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlertLevel {
    pub available_alert_levels: Vec<String>,
    #[serde(default = "green")]
    pub default_alert_level: String,
    #[serde(default = "green")]
    pub current_alert_level: String,
    #[serde(default)]
    pub is_level_locked: bool,
    /// До какого времени нельзя сменить, с.
    #[serde(default)]
    pub delayed_until: Option<f64>,
}

/// Табло уровня тревоги (`AlertLevelDisplayComponent`): состояние слоя по уровню, в порядке
/// записи — без уровня берётся первое.
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlertLevelDisplay {
    #[serde(default, deserialize_with = "ordered_map")]
    pub alert_visuals: Vec<(String, String)>,
}

impl AlertLevelDisplay {
    /// Состояние по уровню, иначе первое (`GetValueOrDefault(level) ?? Values.First()`).
    pub fn state_for(&self, level: Option<&str>) -> Option<&str> {
        level
            .and_then(|l| self.alert_visuals.iter().find(|(k, _)| k == l))
            .or_else(|| self.alert_visuals.first())
            .map(|(_, v)| v.as_str())
    }
}

/// Словарь из данных в порядке записи.
fn ordered_map<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<(String, String)>, D::Error> {
    struct Visitor;
    impl<'de> serde::de::Visitor<'de> for Visitor {
        type Value = Vec<(String, String)>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("словарь")
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> Result<Self::Value, A::Error> {
            let mut out = Vec::new();
            while let Some(entry) = map.next_entry::<String, String>()? {
                out.push(entry);
            }
            Ok(out)
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> Result<Self::Value, A::Error> {
            let mut out = Vec::new();
            while let Some(entry) = seq.next_element::<(String, String)>()? {
                out.push(entry);
            }
            Ok(out)
        }
    }
    deserializer.deserialize_any(Visitor)
}

/// Уровень сменился (`AlertLevelChangedEvent`). Широковещательно.
#[derive(Debug, Clone)]
pub struct AlertLevelChanged {
    pub station: Entity,
    pub alert_level: String,
}

/// Пауза смены кончилась (`AlertLevelDelayFinishedEvent`). Широковещательно.
#[derive(Debug, Clone, Copy, Default)]
pub struct AlertLevelDelayFinished;

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

/// Можно ли сменить (`CanChangeAlertLevel`).
pub fn can_change_alert_level(world: &World, station: Entity) -> bool {
    world
        .get::<AlertLevel>(station)
        .is_some_and(|a| a.delayed_until.is_none() && !a.is_level_locked)
}

/// Выбираемые уровни (`GetSelectableAlertLevels`).
pub fn selectable_alert_levels(world: &World, station: Entity) -> Vec<String> {
    let Some(component) = world.get::<AlertLevel>(station) else {
        return Vec::new();
    };
    component
        .available_alert_levels
        .iter()
        .filter(|id| alert_level_prototype(world, id).is_some_and(|p| p.selectable))
        .cloned()
        .collect()
}

/// Текущий уровень (`TryGetLevel`).
pub fn current_level(world: &World, station: Entity) -> Option<String> {
    world
        .get::<AlertLevel>(station)
        .map(|a| a.current_alert_level.clone())
}

/// Сколько ждать до смены (`GetAlertLevelDelay`).
pub fn alert_level_delay(world: &World, station: Entity) -> Duration {
    world
        .get::<AlertLevel>(station)
        .and_then(|a| a.delayed_until)
        .map_or(Duration::ZERO, |until| {
            Duration::from_secs_f64((until - now(world)).max(0.0))
        })
}

/// Сменить уровень (`SetLevel`).
pub fn set_level(
    world: &mut World,
    station: Entity,
    level: &str,
    play_sound: bool,
    announce: bool,
    force: bool,
    locked: Option<bool>,
) {
    let Some(component) = world.get::<AlertLevel>(station) else {
        return;
    };
    if component.current_alert_level == level {
        return;
    }
    let Some(prototype) = alert_level_prototype(world, level) else {
        return;
    };
    let delay = f64::from(world.cvar(&ALERT_LEVEL_CHANGE_DELAY));
    let time = now(world);
    if !force {
        if !can_change_alert_level(world, station) || !prototype.selectable {
            return;
        }
        if let Some(mut component) = world.get_mut::<AlertLevel>(station) {
            component.delayed_until = Some(time + delay);
        }
    }
    if let Some(mut component) = world.get_mut::<AlertLevel>(station) {
        component.current_alert_level = level.to_owned();
        component.is_level_locked = locked.unwrap_or(prototype.disable_selection);
    }
    let station_name = crate::stations::entity_name(world, station);
    let level_name = loc(world, &prototype.name, &[]);
    let announcement = alert_level_announcement(world, &prototype);
    let full = loc(
        world,
        "alert-level-announcement",
        &[
            ("name", level_name.into()),
            ("announcement", announcement.into()),
        ],
    );
    world.raise_broadcast(&mut AlertLevelChanged {
        station,
        alert_level: level.to_owned(),
    });
    let mut play_default = false;
    if play_sound {
        match &prototype.sound {
            Some(sound) => {
                for session in sessions_in_station(world, station) {
                    world.play_global(sound, NetTarget::Session(session));
                }
            }
            None => play_default = true,
        }
    }
    if announce {
        crate::chat::dispatch_station_announcement(
            world,
            station,
            &full,
            Some(&station_name),
            play_default,
            Some(prototype.color.to_hex()),
        );
    }
}

/// Сессии игроков на гридах станции (`GetInOwningStation`).
fn sessions_in_station(world: &mut World, station: Entity) -> Vec<Entity> {
    let sessions: Vec<(Entity, Entity)> = world
        .query::<(Entity, &astrocore_net::Session)>()
        .iter(world)
        .filter_map(|(s, data)| Some((s, data.attached?)))
        .collect();
    sessions
        .into_iter()
        .filter(|(_, player)| crate::stations::owning_station(world, *player) == Some(station))
        .map(|(s, _)| s)
        .collect()
}

/// Объявление уровня (`AlertLevelAnnouncement`).
pub fn alert_level_announcement(world: &World, level: &AlertLevelPrototype) -> String {
    loc(
        world,
        level
            .announcement
            .as_deref()
            .unwrap_or(FALLBACK_ANNOUNCEMENT),
        &[],
    )
}

/// Указания уровня (`AlertLevelInstructions`).
pub fn alert_level_instructions(world: &World, level: &AlertLevelPrototype) -> String {
    loc(
        world,
        level
            .instructions
            .as_deref()
            .unwrap_or(FALLBACK_INSTRUCTIONS),
        &[],
    )
}

/// Имя и указания уровня (`AlertLevelData(level)`); нет уровня — заглушки.
pub fn alert_level_data(world: &World, level: Option<&str>) -> (String, String) {
    match level.and_then(|l| alert_level_prototype(world, l)) {
        Some(proto) => (
            loc(world, &proto.name, &[]),
            alert_level_instructions(world, &proto),
        ),
        None => (
            loc(world, FALLBACK_NAME, &[]),
            loc(world, FALLBACK_INSTRUCTIONS, &[]),
        ),
    }
}

/// Имя уровня станции (`AlertLevelName(station)`): как в SS14 — уровня по умолчанию.
pub fn station_alert_level_name(world: &World, station: Entity) -> String {
    world
        .get::<AlertLevel>(station)
        .and_then(|a| alert_level_prototype(world, &a.default_alert_level))
        .map_or_else(
            || loc(world, FALLBACK_NAME, &[]),
            |p| loc(world, &p.name, &[]),
        )
}

/// Время прилёта шаттла по уровню станции (`AlertLevelPrototype.ShuttleTime`).
pub fn shuttle_time(world: &World, station: Entity) -> Option<Duration> {
    let level = current_level(world, station)?;
    alert_level_prototype(world, &level).map(|p| p.shuttle_time)
}

fn update(world: &mut World) {
    let time = now(world);
    let finished: Vec<Entity> = world
        .query::<(Entity, &AlertLevel)>()
        .iter(world)
        .filter(|(_, a)| a.delayed_until.is_some_and(|until| until <= time))
        .map(|(e, _)| e)
        .collect();
    for station in finished {
        world.raise_broadcast(&mut AlertLevelDelayFinished);
        if let Some(mut component) = world.get_mut::<AlertLevel>(station) {
            component.delayed_until = None;
        }
    }
}

fn set_display_level(world: &mut World, display: Entity, level: &str) {
    world.set_appearance(display, DISPLAY_CURRENT_LEVEL, level);
}

fn setalertlevel_command(world: &mut World, shell: &mut ConsoleShell, args: &[String]) {
    let Some(player) = shell
        .player
        .and_then(|s| world.get::<astrocore_net::Session>(s)?.attached)
    else {
        shell.write_line(loc(world, "shell-only-players-can-run-this-command", &[]));
        return;
    };
    let Some(level) = args.first() else {
        shell.write_error(loc(world, "shell-wrong-arguments-number", &[]));
        return;
    };
    let mut locked = None;
    if let Some(arg) = args.get(1) {
        match arg.to_ascii_lowercase().parse::<bool>() {
            Ok(value) => locked = Some(value),
            Err(_) => {
                shell.write_line(loc(world, "shell-argument-must-be-boolean", &[]));
                return;
            }
        }
    }
    let Some(station) = crate::stations::owning_station(world, player) else {
        shell.write_line(loc(world, "cmd-setalertlevel-invalid-grid", &[]));
        return;
    };
    if alert_level_prototype(world, level).is_none() {
        shell.write_line(loc(world, "cmd-setalertlevel-invalid-level", &[]));
        return;
    }
    set_level(world, station, level, true, true, true, locked);
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<AlertLevel>();
    world.register_net_serde::<AlertLevel>();
    world.register_data_component::<AlertLevelDisplay>();
    world.register_net_serde::<AlertLevelDisplay>();
    world.register_cvar(&ALERT_LEVEL_CHANGE_DELAY);
    if !side.is_server() {
        return;
    }
    world.add_game_systems(Update, update);
    world.subscribe_broadcast::<AlertLevelChanged>(|world, event| {
        let displays: Vec<Entity> = world
            .query_filtered::<Entity, bevy_ecs::query::With<AlertLevelDisplay>>()
            .iter(world)
            .collect();
        let level = event.alert_level.clone();
        for display in displays {
            set_display_level(world, display, &level);
        }
    });
    world.subscribe::<AlertLevelDisplay, ComponentInit>(|world, display, _| {
        let level =
            crate::stations::owning_station(world, display).and_then(|s| current_level(world, s));
        if let Some(level) = level {
            set_display_level(world, display, &level);
        }
    });
    world.subscribe::<AlertLevelDisplay, PowerChanged>(|world, display, event| {
        world.set_appearance(display, DISPLAY_POWERED, event.powered);
    });
    world.register_command(ConsoleCommand {
        name: "setalertlevel",
        description: "Сменить уровень тревоги станции.",
        help: "setalertlevel <уровень> [заблокировать]",
        execute: setalertlevel_command,
        complete: None,
    });
}

#[cfg(test)]
mod tests;
