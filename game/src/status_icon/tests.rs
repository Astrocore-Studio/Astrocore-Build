use astrocore_ecs::GameWorldExt;
use astrocore_math::{Box2, Vec2};
use astrocore_net::ClientNet;
use bevy_ecs::entity::Entity;

use super::*;
use crate::inventory::{EquipOptions, InventoryWorldExt};
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: inventoryTemplate
  id: human
  slots:
  - name: id
    slotFlags: IDCARD
    displayName: ID
  - name: eyes
    slotFlags: EYES
    displayName: Eyes
- type: jobIcon
  id: JobIcon
  abstract: true
  priority: 1
  locationPreference: Right
  isShaded: true
- type: jobIcon
  parent: JobIcon
  id: JobIconTest
  icon:
    sprite: /Textures/Interface/Misc/job_icons.rsi
    state: Test
- type: jobIcon
  parent: JobIcon
  id: JobIconNoId
  isCrewJob: false
  icon:
    sprite: /Textures/Interface/Misc/job_icons.rsi
    state: NoId
- type: statusIcon
  id: CrewBorderIcon
  priority: 2
  offset: -4
  offsetHorizontal: 4
  locationPreference: Right
  layer: Mod
  icon:
    sprite: /Textures/Interface/Misc/job_icons_borders.rsi
    state: border
- type: statusIcon
  id: SecurityIconWanted
  icon:
    sprite: /Textures/Interface/Misc/security_icons.rsi
    state: hud_wanted
- type: statusIcon
  id: MindShieldIcon
  icon:
    sprite: /Textures/Interface/Misc/job_icons.rsi
    state: MindShield
- type: statusIcon
  id: RevolutionaryFaction
  priority: 11
  showTo:
    components:
    - ShowAntagIcons
    - Revolutionary
  icon:
    sprite: /Textures/Interface/Misc/job_icons.rsi
    state: Revolutionary
- type: entity
  id: SecHud
  components:
  - type: Item
  - type: Clothing
    slots: [eyes]
  - type: ShowCriminalRecordIcons
  - type: ShowMindShieldIcons
  - type: ShowHealthIcons
- type: statusIcon
  id: HealthIconCritical
  icon:
    sprite: /Textures/Interface/Misc/health_icons.rsi
    state: Critical
- type: entity
  id: Human
  components:
  - type: Inventory
  - type: Hands
  - type: JobStatus
  - type: StatusIcon
    bounds: -0.5,-0.5,0.5,0.5
- type: entity
  id: Card
  components:
  - type: Item
  - type: IdCard
    jobIcon: JobIconTest
  - type: Clothing
    slots: [idcard]
- type: entity
  id: HudGlasses
  components:
  - type: Item
  - type: Clothing
    slots: [eyes]
  - type: ShowJobIcons
  - type: ShowCrewIcons
"#;

const FORCE: EquipOptions = EquipOptions {
    silent: true,
    force: true,
    delay: false,
};

fn scene() -> (World, Entity, Entity) {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let human = spawn_at(&mut world, "Human", grid, 2, 2);
    world.run_tick();
    (world, grid, human)
}

#[test]
fn data_and_bounds_come_from_prototypes() {
    let (mut world, _, human) = scene();
    let icon = job_icon(&mut world, "JobIconTest").unwrap();
    assert_eq!(icon.priority, 1);
    assert_eq!(icon.location_preference, LocationPreference::Right);
    assert!(icon.is_shaded && icon.is_crew_job);
    assert!(job_icon(&mut world, "JobIcon").is_none());
    assert!(!job_icon(&mut world, "JobIconNoId").unwrap().is_crew_job);
    let border = status_icon(&mut world, "CrewBorderIcon").unwrap();
    assert_eq!((border.offset, border.layer), (-4, IconLayer::Mod));
    assert_eq!(
        world.get::<StatusIcon>(human).unwrap().bounds,
        Some(Box2::new(-0.5, -0.5, 0.5, 0.5))
    );
}

#[test]
fn job_status_follows_the_worn_card() {
    let (mut world, grid, human) = scene();
    let status = |world: &World| world.get::<JobStatus>(human).unwrap().clone();
    assert_eq!(
        status(&world).job_status_icon.as_deref(),
        Some("JobIconNoId")
    );
    let card = spawn_at(&mut world, "Card", grid, 2, 2);
    world.try_equip(human, human, card, "id", FORCE);
    assert_eq!(
        status(&world).job_status_icon.as_deref(),
        Some("JobIconTest")
    );
    assert!(status(&world).is_crew);
    world.try_unequip(human, human, "id", FORCE);
    assert_eq!(
        status(&world).job_status_icon.as_deref(),
        Some("JobIconNoId")
    );
    assert!(!status(&world).is_crew);
}

#[test]
fn job_icons_need_a_hud_on_the_viewer() {
    let (mut world, grid, human) = scene();
    let card = spawn_at(&mut world, "Card", grid, 2, 2);
    world.try_equip(human, human, card, "id", FORCE);
    let viewer = spawn_at(&mut world, "Human", grid, 3, 2);
    world.insert_resource(ClientNet::default());
    world.resource_mut::<ClientNet>().attached = Some(viewer);
    let ids = |world: &mut World| {
        let mut event = GetStatusIconsEvent::default();
        system::on_get_job_icons(world, human, &mut event);
        event.icons.iter().map(|i| i.id.clone()).collect::<Vec<_>>()
    };
    assert!(ids(&mut world).is_empty());
    let glasses = spawn_at(&mut world, "HudGlasses", grid, 3, 2);
    world.try_equip(viewer, viewer, glasses, "eyes", FORCE);
    assert_eq!(ids(&mut world), ["JobIconTest", "CrewBorderIcon"]);
    // Свои значки видны всегда, чужие спрятанные в контейнере — нет.
    let icon = job_icon(&mut world, "JobIconTest").unwrap();
    assert!(is_visible(&world, human, &icon, Some(viewer)));
    assert!(is_visible(&world, viewer, &icon, Some(viewer)));
}

#[test]
fn layout_stacks_right_icons_and_overlays_mods() {
    let mut world = world_with(PROTOTYPES);
    let job = job_icon(&mut world, "JobIconTest").unwrap();
    let border = status_icon(&mut world, "CrewBorderIcon").unwrap();
    let icons = [
        LaidIcon {
            data: &job,
            size: (8, 8),
        },
        LaidIcon {
            data: &border,
            size: (8, 8),
        },
        LaidIcon {
            data: &job,
            size: (8, 8),
        },
    ];
    let bounds = Box2::new(-0.5, -0.5, 0.5, 0.5);
    let placed = layout(&icons, bounds, 1.0, Vec2::ZERO);
    // Первый — в правом верхнем углу; рамка — поверх него со сдвигами; второй — ниже.
    assert_eq!(placed[0], Some(Vec2::new(0.25, 0.25)));
    assert_eq!(placed[1], Some(Vec2::new(0.375, 0.125)));
    assert_eq!(placed[2], Some(Vec2::new(0.25, 0.0)));
    // Спрайт ниже двух значков — второй не влезает.
    let placed = layout(&icons, bounds, 0.4, Vec2::ZERO);
    assert_eq!(placed[2], None);
}

#[test]
fn security_hud_shows_records_and_shields() {
    let (mut world, grid, human) = scene();
    let viewer = spawn_at(&mut world, "Human", grid, 3, 2);
    world.insert_resource(ClientNet::default());
    world.resource_mut::<ClientNet>().attached = Some(viewer);
    world
        .entity_mut(human)
        .insert(crate::criminal_records::CriminalRecordIcon::default());
    world
        .entity_mut(human)
        .insert(crate::mindshield::MindShieldStatus {
            is_mindshielded: true,
            is_visible: true,
        });
    let ids = |world: &mut World| {
        let mut event = GetStatusIconsEvent::default();
        hud_icons::on_criminal_record(world, human, &mut event);
        hud_icons::on_mind_shield(world, human, &mut event);
        event.icons.iter().map(|i| i.id.clone()).collect::<Vec<_>>()
    };
    assert!(ids(&mut world).is_empty());
    let hud = spawn_at(&mut world, "SecHud", grid, 3, 2);
    world.try_equip(viewer, viewer, hud, "eyes", FORCE);
    assert_eq!(ids(&mut world), ["SecurityIconWanted", "MindShieldIcon"]);
}

#[test]
fn faction_icons_are_shown_to_the_listed_only() {
    let (mut world, grid, human) = scene();
    let viewer = spawn_at(&mut world, "Human", grid, 3, 2);
    let icon = status_icon(&mut world, "RevolutionaryFaction").unwrap();
    assert!(!is_visible(&world, human, &icon, Some(viewer)));
    world
        .entity_mut(viewer)
        .insert(crate::revolution::Revolutionary::default());
    assert!(is_visible(&world, human, &icon, Some(viewer)));
    world
        .entity_mut(viewer)
        .remove::<crate::revolution::Revolutionary>();
    world.entity_mut(viewer).insert(ShowAntagIcons::default());
    assert!(is_visible(&world, human, &icon, Some(viewer)));
    assert!(!is_visible(&world, human, &icon, None));
}

#[test]
fn medical_hud_shows_the_mob_state() {
    let (mut world, grid, human) = scene();
    let viewer = spawn_at(&mut world, "Human", grid, 3, 2);
    world.insert_resource(ClientNet::default());
    world.resource_mut::<ClientNet>().attached = Some(viewer);
    world.entity_mut(human).insert(crate::damage::Injurable {
        damage_container: Some("Biological".into()),
        ..Default::default()
    });
    world
        .entity_mut(human)
        .insert(crate::mobs::MobStateComponent {
            current_state: crate::mobs::MobState::Critical,
            ..Default::default()
        });
    let hud = spawn_at(&mut world, "SecHud", grid, 3, 2);
    world.try_equip(viewer, viewer, hud, "eyes", FORCE);
    let mut event = GetStatusIconsEvent::default();
    hud_icons::on_health(&mut world, human, &mut event);
    let ids: Vec<_> = event.icons.iter().map(|i| i.id.clone()).collect();
    assert_eq!(ids, ["HealthIconCritical"]);
}
