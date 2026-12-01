//! Мир сервера для юнит-тестов систем: плагины движка, системы контента, прототипы из
//! YAML в формате SS14 и маленькая станция.

use astrocore_data::DataFormat;
use astrocore_ecs::{ComponentRegistry, GameWorldExt};
use astrocore_map::{EntityCoordinates, MapWorldExt, SpawnWorldExt, Tile, TileCoord};
use astrocore_math::Vec2;
use astrocore_movement::MovementServerPlugin;
use astrocore_net::NetServerPlugin;
use astrocore_physics::PhysicsPlugin;
use astrocore_prototypes::{LoadReport, Prototypes};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use crate::{Side, content, install_content};

/// Мир сервера с системами контента и прототипами из текста.
pub fn world_with(prototypes: &str) -> World {
    content::register_names();
    let mut world = World::new();
    world.add_plugin(NetServerPlugin);
    world.add_plugin(PhysicsPlugin::SERVER);
    world.add_plugin(MovementServerPlugin);
    world.add_plugin(astrocore_audio::AudioPlugin);
    world.add_plugin(astrocore_light::LightPlugin);
    install_content(&mut world, Side::Server);
    // Без бюджета времени атмоса: под нагрузкой параллельных тестов обработка иначе
    // обрывается по часам, и результат зависит от скорости машины.
    world.insert_resource(crate::atmos::AtmosConfig {
        max_process_time: f32::INFINITY,
        ..crate::atmos::AtmosConfig::default()
    });
    let mut loaded = Prototypes::default();
    let mut report = LoadReport::default();
    loaded.load_str("test.yml", DataFormat::Yaml, prototypes, &mut report);
    loaded.resolve(world.resource::<ComponentRegistry>(), &mut report);
    assert!(
        report.errors.is_empty(),
        "прототипы теста: {:?}",
        report.errors
    );
    world.insert_resource(loaded);
    astrocore_loc::EntityNameWorldExt::build_entity_names(&mut world);
    world
}

/// Станция 16×16 тайлов пола; возвращает грид.
pub fn station(world: &mut World) -> Entity {
    let (map, _) = world.create_map(true);
    let grid = world.create_grid(map);
    let floor = world
        .resource::<astrocore_map::TileDefinitions>()
        .tile("Plating")
        .unwrap_or(Tile::new(1));
    world.set_tiles(
        grid,
        (0..16).flat_map(|x| (0..16).map(move |y| (TileCoord::new(x, y, 0), floor))),
    );
    grid
}

/// Создаёт сущность прототипа в центре тайла `(x, y)` грида.
pub fn spawn_at(world: &mut World, prototype: &str, grid: Entity, x: i32, y: i32) -> Entity {
    world
        .spawn_attached(
            prototype,
            EntityCoordinates::new(grid, Vec2::new(x as f32 + 0.5, y as f32 + 0.5)),
        )
        .unwrap_or_else(|error| panic!("{prototype}: {error}"))
}

/// Сетевые события вида `E`, ушедшие с сервера с прошлого вызова: исходящие пакеты
/// забираются и разбираются. Номер события узнаётся отправкой `probe` служебной сессии.
pub fn sent_net_events<E>(world: &mut World, probe: &E) -> Vec<(astrocore_net::ConnId, E)>
where
    E: serde::Serialize + serde::de::DeserializeOwned + 'static,
{
    use astrocore_net::{ConnId, NetEventWorldExt, NetTarget, ServerMessage, ServerNet, Session};
    const PROBE: ConnId = ConnId(u64::MAX);
    let outgoing = std::mem::take(&mut world.resource_mut::<ServerNet>().outgoing);
    let session = world
        .spawn(Session {
            conn: PROBE,
            user_id: astrocore_net::NetUserId(uuid::Uuid::nil()),
            name: String::new(),
            attached: None,
            last_input: 0,
            sync: Default::default(),
        })
        .id();
    world.send_net_event(NetTarget::Session(session), probe);
    world.despawn(session);
    let sent = std::mem::take(&mut world.resource_mut::<ServerNet>().outgoing);
    let decode = |bytes: &[u8]| match postcard::from_bytes::<ServerMessage>(bytes) {
        Ok(ServerMessage::Event { id, bytes }) => Some((id, bytes)),
        _ => None,
    };
    let Some((id, _)) = sent.iter().find_map(|o| decode(&o.bytes)) else {
        return Vec::new();
    };
    outgoing
        .iter()
        .filter_map(|o| {
            let (got, bytes) = decode(&o.bytes)?;
            (got == id).then(|| (o.conn, postcard::from_bytes(&bytes).unwrap()))
        })
        .collect()
}

/// Временный каталог ресурсов с подкаталогом `Maps`; удаляется вместе с тестом.
pub struct TempDir(std::path::PathBuf);

impl TempDir {
    pub fn new() -> Self {
        let path =
            std::env::temp_dir().join(format!("astrocore-test-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(path.join("Maps")).unwrap();
        Self(path)
    }

    pub fn path(&self) -> &std::path::Path {
        &self.0
    }

    /// Подключить каталог как ресурсы мира.
    pub fn mount(&self, world: &mut World) {
        let mut resources = astrocore_resources::Resources::default();
        resources.mount(self.path());
        world.insert_resource(resources);
    }
}

impl Default for TempDir {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
