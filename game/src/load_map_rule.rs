//! Правило, загружающее карту при добавлении: карту прототипа `gameMap`, файл карты или
//! файл грида на новой карте; гриды сообщаются правилу (`RuleLoadedGrids`). Образец —
//! `LoadMapRuleSystem`, `LoadMapRuleComponent` SS14 @ 2f4a2aad.
//!
//! Как в SS14: при неудаче правило сразу заканчивается; карта прототипа загружается без
//! инициализации, файлы — с ней.
//! Отличие: заранее загруженных гридов нет — правило с `preloadedGrid` сразу заканчивается,
//! как в SS14 при выключенной предзагрузке.

use astrocore_ecs::{EventWorldExt, RegistryWorldExt};
use astrocore_map::{MapLoadOptions, MapWorldExt};
use astrocore_math::{Angle, Vec2};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::game_ticker::{GameRuleEvent, end_game_rule};
use crate::rule_grids::RuleLoadedGrids;

/// Правило с картой (`LoadMapRuleComponent`): заполнено одно из полей.
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LoadMapRule {
    pub game_map: Option<String>,
    pub map_path: Option<String>,
    pub grid_path: Option<String>,
    /// Устарело в SS14: заранее загруженный грид.
    pub preloaded_grid: Option<String>,
}

/// Загрузить карту правила (`Added`).
fn added(world: &mut World, rule: Entity) {
    let Some(load) = world.get::<LoadMapRule>(rule).cloned() else {
        return;
    };
    let loaded = if load.preloaded_grid.is_some() {
        Err("заранее загруженных гридов нет".to_owned())
    } else if let Some(id) = &load.game_map {
        let game_map = world
            .get_resource::<astrocore_prototypes::Prototypes>()
            .and_then(|p| crate::stations::game_map(p, id));
        match game_map {
            Some(game_map) => crate::game_ticker::load_game_map(world, &game_map, false)
                .ok_or_else(|| format!("карта {id} не загрузилась")),
            None => Err(format!("нет карты {id}")),
        }
    } else if let Some(path) = &load.map_path {
        let options = MapLoadOptions {
            initialize: true,
            map_id: None,
        };
        crate::map_commands::load_map_path(world, &crate::stations::resource_path(path), options)
            .and_then(|report| {
                let (_, id) = report.maps.first().copied().ok_or("в файле нет карты")?;
                Ok((id, report.grids))
            })
    } else if let Some(path) = &load.grid_path {
        let (_, id) = world.create_map(true);
        crate::map_commands::load_grid_file(
            world,
            id,
            &crate::stations::resource_path(path),
            Vec2::ZERO,
            Angle::ZERO,
        )
        .map(|(grid, _)| (id, vec![grid]))
    } else {
        Err("у правила нет карты".to_owned())
    };
    match loaded {
        Ok((map, grids)) => world.raise(rule, &mut RuleLoadedGrids { map, grids }),
        Err(error) => {
            eprintln!("правило с картой: {error}");
            end_game_rule(world, rule);
        }
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<LoadMapRule>();
    if !side.is_server() {
        return;
    }
    crate::station_events::event::register_event_kind::<LoadMapRule>(world);
    world.subscribe_broadcast::<GameRuleEvent>(|world, event| {
        if let GameRuleEvent::Added(rule) = *event {
            added(world, rule);
        }
    });
}

#[cfg(test)]
mod tests;
