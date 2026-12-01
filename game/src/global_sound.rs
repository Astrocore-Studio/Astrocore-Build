//! Звуки на всю станцию и музыка событий: звук без положения слышат игроки станции (на её
//! гридах или в 32 клетках от них) и все, кто видит источник; музыку события клиент держит
//! потоком своего вида и останавливает по просьбе. Образец — `GlobalSoundSystem`
//! (`PlayGlobalOnStation`, `DispatchStationEventMusic`, `StopStationEventMusic`,
//! `GetStationAndPvs`), `StationSystem.GetInOwningStation`, станционная музыка
//! `ContentAudioSystem` клиента SS14 @ 2f4a2aad.
//!
//! Как в SS14: звук выбирается один на всех (файл коллекции — один раз), музыка события
//! тише на 8 дБ; та же музыка у клиента не начинается дважды.
//! Нет пока: отключения музыки событий настройкой клиента (`EventMusicEnabled`) и её
//! остановки при перезапуске раунда.

use std::collections::HashMap;

use astrocore_audio::{AudioParams, AudioWorldExt, SoundSource, SoundSpecifier, SoundStream};
use astrocore_map::TransformWorldExt;
use astrocore_net::{NetEvent, NetEventWorldExt, NetTarget};
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;

/// Вид музыки события (`StationEventMusicType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StationEventMusicType {
    Nuke,
}

/// Начать музыку события (`StationEventMusicEvent`). Сервер → клиент.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StationEventMusic {
    pub sound: SoundSpecifier,
    pub kind: StationEventMusicType,
}

/// Остановить музыку события (`StopStationEventMusic`). Сервер → клиент.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StopStationEventMusic {
    pub kind: StationEventMusicType,
}

/// Звук, выбранный один раз (`ResolveSound`).
fn resolved(world: &mut World, sound: &SoundSpecifier, volume: f32) -> Option<SoundSpecifier> {
    let (path, params) = world.resolve_sound(sound)?;
    Some(SoundSpecifier::path(&path).with_params(AudioParams {
        volume: params.volume + volume,
        ..params
    }))
}

/// Игроки станции источника и видящие его (`GetStationAndPvs`).
fn station_and_pvs(world: &mut World, source: Entity) -> Vec<Entity> {
    let mut sessions = crate::stations::owning_station(world, source)
        .map(|station| crate::stations::sessions_in_station(world, station))
        .unwrap_or_default();
    if let Some(at) = world.map_coordinates(source) {
        sessions.extend(crate::popups::sessions_seeing(world, at));
    }
    sessions.sort();
    sessions.dedup();
    sessions
}

/// Звук без положения для станции источника (`PlayGlobalOnStation`); `volume` — прибавка, дБ.
pub fn play_global_on_station(
    world: &mut World,
    source: Entity,
    sound: &SoundSpecifier,
    volume: f32,
) {
    let Some(sound) = resolved(world, sound, volume) else {
        return;
    };
    for session in station_and_pvs(world, source) {
        world.play_global(&sound, NetTarget::Session(session));
    }
}

/// Музыка события для станции источника (`DispatchStationEventMusic`).
pub fn dispatch_station_event_music(
    world: &mut World,
    source: Entity,
    sound: &SoundSpecifier,
    kind: StationEventMusicType,
) {
    let Some(sound) = resolved(world, sound, -8.0) else {
        return;
    };
    let event = StationEventMusic { sound, kind };
    for session in station_and_pvs(world, source) {
        world.send_net_event(NetTarget::Session(session), &event);
    }
}

/// Остановить музыку события у станции источника (`StopStationEventMusic`).
pub fn stop_station_event_music(world: &mut World, source: Entity, kind: StationEventMusicType) {
    let event = StopStationEventMusic { kind };
    for session in station_and_pvs(world, source) {
        world.send_net_event(NetTarget::Session(session), &event);
    }
}

/// Играющая музыка событий клиента по видам.
#[derive(Resource, Debug, Default)]
struct EventMusic(HashMap<StationEventMusicType, SoundStream>);

pub fn install(world: &mut World, side: Side) {
    world.register_net_event::<StationEventMusic>();
    world.register_net_event::<StopStationEventMusic>();
    if side.is_server() {
        return;
    }
    world.init_resource::<EventMusic>();
    world.subscribe_net_event::<StationEventMusic>(
        |world, event: &mut NetEvent<StationEventMusic>| {
            let kind = event.event.kind;
            // Та же музыка не начинается дважды.
            if world.resource::<EventMusic>().0.contains_key(&kind) {
                return;
            }
            if let Some(stream) = world.play_local_stream(&event.event.sound, SoundSource::Global) {
                world.resource_mut::<EventMusic>().0.insert(kind, stream);
            }
        },
    );
    world.subscribe_net_event::<StopStationEventMusic>(
        |world, event: &mut NetEvent<StopStationEventMusic>| {
            if let Some(stream) = world
                .resource_mut::<EventMusic>()
                .0
                .remove(&event.event.kind)
            {
                world.stop_stream(stream);
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use astrocore_map::{EntityCoordinates, MapWorldExt, SpawnWorldExt};
    use astrocore_math::Vec2;
    use astrocore_net::{ConnId, ServerNet, Session, SessionWorldExt};

    use super::*;
    use crate::testing::{sent_net_events, station, world_with};

    const PROTOTYPES: &str = "- type: entity\n  id: TestBody\n";

    fn player(world: &mut World, conn: u64, at: EntityCoordinates) -> Entity {
        let body = world.spawn_attached("TestBody", at).unwrap();
        world
            .resource_mut::<ServerNet>()
            .addresses
            .insert(ConnId(conn), "127.0.0.1:1".parse().unwrap());
        let session = world
            .spawn(Session {
                conn: ConnId(conn),
                user_id: astrocore_net::NetUserId::random(),
                name: format!("p{conn}"),
                attached: None,
                last_input: 0,
                sync: Default::default(),
            })
            .id();
        world.attach_player(session, body);
        session
    }

    #[test]
    fn event_music_reaches_the_station_and_the_onlookers_only() {
        let mut world = world_with(PROTOTYPES);
        let grid = station(&mut world);
        let station_entity = world.spawn_entity();
        world
            .entity_mut(station_entity)
            .insert(crate::stations::StationData::default());
        crate::stations::add_grid_to_station(&mut world, station_entity, grid, None);
        let source = world
            .spawn_attached(
                "TestBody",
                EntityCoordinates::new(grid, Vec2::new(3.5, 3.5)),
            )
            .unwrap();
        let aboard = player(
            &mut world,
            1,
            EntityCoordinates::new(grid, Vec2::new(8.5, 8.5)),
        );
        let (far_map, _) = world.create_map(true);
        player(&mut world, 2, EntityCoordinates::new(far_map, Vec2::ZERO));
        let probe = StopStationEventMusic {
            kind: StationEventMusicType::Nuke,
        };
        sent_net_events(&mut world, &probe);
        dispatch_station_event_music(
            &mut world,
            source,
            &SoundSpecifier::path("/Audio/test.ogg"),
            StationEventMusicType::Nuke,
        );
        let sent = sent_net_events(
            &mut world,
            &StationEventMusic {
                sound: SoundSpecifier::path("/x.ogg"),
                kind: StationEventMusicType::Nuke,
            },
        );
        let conn = world.get::<Session>(aboard).unwrap().conn;
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].0, conn);
        assert_eq!(sent[0].1.sound.params().volume, -8.0);
    }
}
