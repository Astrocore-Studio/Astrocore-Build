//! Клиент игры: мир клиента с контентом, сглаживанием спрайтов и скрытыми маркерами.

use astrocore_client::{Bindings, Sprite, register_client_components, register_draw_depth};
use astrocore_ecs::{ComponentInit, EventWorldExt, GameWorldExt, RegistryWorldExt};
use astrocore_input::{COMMON_CONTEXT, KeyBindings, engine_contexts};
use astrocore_movement::MovementClientPlugin;
use astrocore_net::{
    ClientNet, ClientTransport, ClientWorldExt, ConnId, Incoming, NetClientPlugin, ServerNet,
};
use astrocore_physics::PhysicsPlugin;
use astrocore_resources::Resources;
use bevy_ecs::component::Component;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::content;
use crate::smooth;

/// Служебная метка карты: точка появления, указатель для мапперов. В игре не видна
/// (`MarkerComponent` и `MarkerSystem` SS14).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Marker {}

/// Создаёт мир клиента и отправляет серверу приветствие с именем игрока.
pub fn start(name: &str) -> Result<(World, Resources), String> {
    content::register_names();
    for (depth, value) in content::DRAW_DEPTHS {
        register_draw_depth(depth, value);
    }
    let (resources, ss14) = content::mount_resources()?;
    let mut world = World::new();
    world.add_plugin(NetClientPlugin);
    world.add_plugin(PhysicsPlugin::CLIENT);
    world.add_plugin(MovementClientPlugin);
    register_client_components(&mut world);
    world.register_data_component::<Marker>();
    world.subscribe::<Marker, ComponentInit>(|world, entity, _| {
        if let Some(mut sprite) = world.get_mut::<Sprite>(entity) {
            sprite.visible = false;
        }
    });
    smooth::install(&mut world);
    crate::install_content(&mut world, crate::Side::Client);
    crate::inhands::install(&mut world);
    crate::clothing_visuals::install(&mut world);
    crate::storage_visuals::install(&mut world);
    crate::mob_visuals::install(&mut world);
    crate::stack_visuals::install(&mut world);
    crate::solution_visuals::install(&mut world);
    crate::chem_master_ui::install(&mut world);
    crate::cryo_pod_ui::install(&mut world);
    crate::stun_visuals::install(&mut world);
    crate::melee_view::install(&mut world);
    crate::guns_view::install(&mut world);
    crate::flash_view::install(&mut world);
    crate::body_visuals::install(&mut world);
    crate::cable_visuals::install(&mut world);
    crate::door_visuals::install(&mut world);
    crate::light_visuals::install(&mut world);
    crate::explosion_visuals::install(&mut world);
    crate::fire_visuals::install(&mut world);
    crate::alarm_visuals::install(&mut world);
    crate::lathe_view::install(&mut world);
    crate::anomaly_view::install(&mut world);
    crate::xeno_equipment_ui::install(&mut world);
    crate::recycler_visuals::install(&mut world);
    crate::pipe_color_view::install(&mut world);
    crate::surveillance_camera_view::install(&mut world);
    crate::dragon_view::install(&mut world);
    crate::alert_level_view::install(&mut world);
    crate::text_screen_view::install(&mut world);
    crate::puddle_view::install(&mut world);
    crate::vapor_view::install(&mut world);
    crate::smoke_view::install(&mut world);
    crate::drunk_view::install(&mut world);
    crate::microwave_view::install(&mut world);
    crate::plant_view::install(&mut world);
    crate::botany_ui::install(&mut world);
    crate::paper_ui::install(&mut world);
    crate::library_view::install(&mut world);
    crate::fax_ui::install(&mut world);
    crate::vending_ui::install(&mut world);
    crate::light_visuals::install_generator(&mut world);
    crate::light_visuals::install_power_state(&mut world);
    crate::gas_overlay_visuals::install(&mut world);
    let report = content::load_content(&mut world, &resources, &ss14);
    for error in report.errors.iter().take(20) {
        eprintln!("прототипы: {error}");
    }
    world.net_connect(name);
    Ok((world, resources))
}

/// Сервер в процессе клиента: игра в одиночку без сети. Пакеты передаются напрямую, сервер
/// делает такт вместе с клиентом.
pub struct LocalHost {
    pub server: World,
}

const LOCAL: ConnId = ConnId(1);

impl LocalHost {
    /// Сервер в процессе: игрок сидит за той же машиной и получает права хоста.
    pub fn new(mut server: World) -> Self {
        server
            .resource_mut::<ServerNet>()
            .addresses
            .insert(LOCAL, std::net::SocketAddr::from(([127, 0, 0, 1], 0)));
        Self { server }
    }
}

impl ClientTransport for LocalHost {
    fn receive(&mut self, client: &mut World) {
        let packets = std::mem::take(&mut self.server.resource_mut::<ServerNet>().outgoing);
        client
            .resource_mut::<ClientNet>()
            .incoming
            .extend(packets.into_iter().map(|packet| packet.bytes));
    }

    fn send(&mut self, client: &mut World) {
        let packets = std::mem::take(&mut client.resource_mut::<ClientNet>().outgoing);
        self.server.resource_mut::<ServerNet>().incoming.extend(
            packets
                .into_iter()
                .map(|(_, bytes)| Incoming::Packet(LOCAL, bytes)),
        );
        self.server.run_tick();
    }
}

/// Назначения клавиш SS14 (`keybinds.yml`) с изменениями игрока из файла `keybinds.yml`
/// в каталоге запуска и контексты ввода SS14. Активен контекст игрока-человека.
pub fn bindings(resources: &Resources) -> Bindings {
    let mut contexts = engine_contexts();
    for (name, parent, functions) in crate::input_contexts::CONTEXTS {
        contexts.add(name, parent.unwrap_or(COMMON_CONTEXT));
        contexts.add_functions(name, functions.iter().copied());
    }
    contexts.set_active("human");
    let mut keys = KeyBindings::default();
    let loaded = resources
        .read_to_string("keybinds.yml")
        .map_err(|error| error.to_string())
        .and_then(|text| astrocore_data::parse_yaml(&text).map_err(|error| error.to_string()))
        .and_then(|node| keys.load_defaults(&node).map_err(|error| error.to_string()));
    match loaded {
        Ok(()) => {
            if let Ok(text) = std::fs::read_to_string("keybinds.yml")
                && let Ok(node) = astrocore_data::parse_yaml(&text)
                && let Err(error) = keys.load_user(&node)
            {
                eprintln!("keybinds.yml игрока: {error}");
            }
            Bindings { keys, contexts }
        }
        Err(error) => {
            eprintln!("назначения клавиш SS14 не загружены: {error}");
            Bindings {
                contexts,
                ..Bindings::default()
            }
        }
    }
}
