use astrocore_ecs::EventWorldExt;
use astrocore_map::ContainerWorldExt;
use astrocore_net::NetEntity;
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;

use super::system::{disk_programs, on_loader_message, used_disk_space};
use super::*;
use crate::item_slots;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: entity
  id: TestPda
  components:
  - type: Appearance
  - type: CartridgeLoader
    uiKey: enum.PdaUiKey.Key
    diskSpace: 2
    cartridgeSlot:
      whitelist:
        components:
        - Cartridge
- type: entity
  id: NotesCartridge
  components:
  - type: Item
  - type: Cartridge
    programName: notekeeper-program-name
  - type: UIFragment
    ui: !type:NotekeeperUi
- type: entity
  id: NewsCartridge
  components:
  - type: Item
  - type: Cartridge
    programName: news-read-program-name
"#;

#[derive(Resource, Default)]
struct Heard(Vec<(&'static str, Entity)>);

fn setup() -> (World, Entity, Entity) {
    let mut world = world_with(PROTOTYPES);
    world.init_resource::<Heard>();
    world.subscribe::<Cartridge, CartridgeActivated>(|world, program, _| {
        world.resource_mut::<Heard>().0.push(("activated", program));
    });
    world.subscribe::<Cartridge, CartridgeDeactivated>(|world, program, _| {
        world
            .resource_mut::<Heard>()
            .0
            .push(("deactivated", program));
    });
    world.subscribe::<CartridgeLoader, CartridgeLoaderNotificationSent>(|world, loader, _| {
        world.resource_mut::<Heard>().0.push(("notified", loader));
    });
    let grid = station(&mut world);
    let pda = spawn_at(&mut world, "TestPda", grid, 1, 1);
    (world, grid, pda)
}

fn net(world: &World, entity: Entity) -> NetEntity {
    *world.get::<NetEntity>(entity).unwrap()
}

fn press(world: &mut World, pda: Entity, cartridge: Entity, action: CartridgeUiMessageAction) {
    let message = CartridgeLoaderUiMessage {
        cartridge: net(world, cartridge),
        action,
    };
    on_loader_message(world, pda, &message);
}

#[test]
fn a_slotted_cartridge_runs_and_installs_a_copy_once() {
    let (mut world, grid, pda) = setup();
    let notes = spawn_at(&mut world, "NotesCartridge", grid, 1, 1);
    assert!(item_slots::insert(&mut world, pda, CARTRIDGE_SLOT, notes));
    // Сетевые номера выдаются на такте.
    astrocore_ecs::GameWorldExt::run_tick(&mut world);
    let cartridge = world.get::<Cartridge>(notes).unwrap();
    assert_eq!(cartridge.loader_uid, Some(pda));
    assert_eq!(cartridge.installation_status, InstallationStatus::Cartridge);
    let state = loader_ui_state(&world, pda);
    assert_eq!(state.programs.len(), 1);
    assert_eq!(state.programs[0].fragment.as_deref(), Some("NotekeeperUi"));
    press(&mut world, pda, notes, CartridgeUiMessageAction::Activate);
    assert_eq!(
        world.get::<CartridgeLoader>(pda).unwrap().active_program,
        Some(notes)
    );
    // Установка — копия на диске, вторая не ставится.
    press(&mut world, pda, notes, CartridgeUiMessageAction::Install);
    press(&mut world, pda, notes, CartridgeUiMessageAction::Install);
    assert_eq!(used_disk_space(&world, pda), 1);
    let copy = disk_programs(&world, pda)[0];
    assert_eq!(
        world.get::<Cartridge>(copy).unwrap().installation_status,
        InstallationStatus::Installed
    );
    // Вынутая запущенная программа закрывается.
    world.remove_from_container(notes, None).unwrap();
    assert_eq!(
        world.get::<CartridgeLoader>(pda).unwrap().active_program,
        None
    );
    assert_eq!(world.get::<Cartridge>(notes).unwrap().loader_uid, None);
    let heard = &world.resource::<Heard>().0;
    assert_eq!(heard[0], ("activated", notes));
    assert_eq!(heard[1], ("deactivated", notes));
}

#[test]
fn the_disk_fills_up_and_running_another_closes_the_first() {
    let (mut world, _, pda) = setup();
    assert!(install_program(&mut world, pda, "NotesCartridge", true));
    assert!(install_program(&mut world, pda, "NewsCartridge", false));
    assert!(!install_program(&mut world, pda, "NotesCartridge", true));
    let programs = disk_programs(&world, pda);
    let (notes, news) = (programs[1], programs[0]);
    assert_eq!(
        world.get::<Cartridge>(news).unwrap().installation_status,
        InstallationStatus::Readonly
    );
    activate_program(&mut world, pda, notes);
    activate_program(&mut world, pda, news);
    assert_eq!(
        world.get::<CartridgeLoader>(pda).unwrap().active_program,
        Some(news)
    );
    assert!(
        world
            .resource::<Heard>()
            .0
            .contains(&("deactivated", notes))
    );
    // Закрыть можно только запущенную; удалить — только с диска.
    deactivate_program(&mut world, pda, notes);
    assert_eq!(
        world.get::<CartridgeLoader>(pda).unwrap().active_program,
        Some(news)
    );
    assert!(uninstall_program(&mut world, pda, notes));
    assert_eq!(program_with::<Cartridge>(&world, pda), Some(news));
}

#[test]
fn notifications_reach_the_loader_only_when_enabled() {
    let (mut world, _, pda) = setup();
    send_notification(&mut world, pda, "Header", "Text");
    world
        .get_mut::<CartridgeLoader>(pda)
        .unwrap()
        .notifications_enabled = false;
    send_notification(&mut world, pda, "Header", "Text");
    let count = world
        .resource::<Heard>()
        .0
        .iter()
        .filter(|(what, _)| *what == "notified")
        .count();
    assert_eq!(count, 1);
}
