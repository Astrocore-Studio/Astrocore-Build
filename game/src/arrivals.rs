//! Прибытие опоздавших (Arrivals): в начале раунда загружается терминал (`/Maps/Misc/terminal.yml`)
//! на свою карту, у каждой станции с `StationArrivals` — свой шаттл прибытия, который сначала
//! прыгает к терминалу (первый переход — 10 с), а затем каждые `shuttle.arrivals_cooldown`
//! секунд летает между терминалом и самым большим гридом станции. Опоздавший в раунде
//! появляется на точке позднего входа терминала с отметкой «ещё не прибыл» и подсказкой,
//! когда шаттл; когда шаттл уходит со станции, мобов с него высаживают обратно (если
//! вернуться нельзя), оставшихся на шаттле опоздавших переносят на точки позднего входа
//! станции, а прибывшие перестают ждать и могут стать поздними антагонистами. Шаттл прибытия
//! и терминал не пилотируются; перезарядка прыжка шаттла прибытия —
//! `shuttle.arrivals_ftl_cooldown`. Команда `arrivals enable|disable|returns|force`. Образец —
//! `ArrivalsSystem`, `ServerArrivalsSystem`, компоненты прибытия SS14 @ 2f4a2aad.
//!
//! Подмодули:
//! - `components` — `StationArrivals`, `ArrivalsShuttle`, `ArrivalsSource`, `PendingClockIn`,
//!   `ArrivalsBlacklist`;
//! - `system` — терминал, рейсы, появление, высадка, подсказки, команда.
//!
//! Как в SS14: следующий рейс назначается прибавкой перерыва к прошлому, даже если рейс
//! опоздал; на терминале опоздавший ждёт, даже если шаттл улетел без него; высаженные с
//! шаттла встают по месту у грида, а не у своего родителя.
//! Отличие: опоздавший с шаттла переносится на точку позднего входа станции, которой
//! принадлежит точка (`GetOwningStation`).
//! Нет пока: терминала на планете (`shuttle.arrivals_planet`, биомы), неуязвимости на
//! терминале (`shuttle.godmode_arrivals`, `Godmode`), поворота камеры (`AutoOrient`),
//! защиты гридов (`ProtectedGrid`).

pub mod components;
pub mod system;

pub use components::{
    ArrivalsBlacklist, ArrivalsShuttle, ArrivalsSource, PendingClockIn, StationArrivals,
};
pub use system::{
    ARRIVALS_COOLDOWN, ARRIVALS_MAP, ARRIVALS_RETURNS, ARRIVALS_SHUTTLES, enabled,
    handle_player_spawning, is_on_arrivals, next_shuttle_arrival, try_get_arrivals,
};

use astrocore_console::{ConfigWorldExt, ConsoleCommand, ConsoleWorldExt};
use astrocore_ecs::{ComponentStartup, EventWorldExt, GameWorldExt, RegistryWorldExt, Update};
use bevy_ecs::world::World;

use crate::Side;

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<StationArrivals>();
    world.register_data_component::<ArrivalsShuttle>();
    world.register_data_component::<ArrivalsSource>();
    world.register_data_component::<PendingClockIn>();
    world.register_data_component::<ArrivalsBlacklist>();
    world.register_cvar(&ARRIVALS_SHUTTLES);
    if !side.is_server() {
        return;
    }
    world.register_cvar(&system::ARRIVALS_COOLDOWN);
    world.register_cvar(&system::ARRIVALS_MAP);
    world.register_cvar(&system::ARRIVALS_RETURNS);
    world.register_cvar(&system::ARRIVALS_PLANET);
    world.register_cvar(&system::GODMODE_ARRIVALS);
    // Шаттл прибытия не пилотируется (`OnShuttleStartup`).
    world.subscribe::<ArrivalsShuttle, ComponentStartup>(|world, uid, _| {
        world
            .entity_mut(uid)
            .insert(crate::shuttles::PreventPilot {});
    });
    world.subscribe_broadcast::<crate::game_ticker::RoundStarting>(|world, _| {
        if enabled(world) {
            system::setup_arrivals_station(world);
        }
    });
    world.subscribe_broadcast::<crate::stations::StationInitialized>(|world, event| {
        if enabled(world) {
            system::setup_shuttle(world, event.station);
        }
    });
    world.subscribe::<ArrivalsShuttle, crate::shuttles::FtlStarted>(|world, uid, event| {
        system::on_arrivals_ftl(world, uid, event);
    });
    world.subscribe::<ArrivalsShuttle, crate::shuttles::FtlCompleted>(|world, uid, event| {
        system::on_arrivals_docked(world, uid, event.map);
    });
    world.subscribe_broadcast::<crate::game_ticker::PlayerSpawnComplete>(|world, event| {
        system::send_directions(world, event);
    });
    world.subscribe_broadcast::<astrocore_console::CVarChanged>(|world, event| {
        system::on_cvar_changed(world, &event.name);
    });
    world.register_command(ConsoleCommand {
        name: "arrivals",
        description: "Включает и выключает прибытие, возврат шаттлом, высаживает опоздавших.",
        help: "arrivals <enable|disable|returns|force>",
        execute: system::arrivals_command,
        complete: None,
    });
    world.add_game_systems(Update, system::update);
}

#[cfg(test)]
mod tests;
