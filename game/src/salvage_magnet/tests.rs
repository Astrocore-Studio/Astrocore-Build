use astrocore_ecs::{GameWorldExt, LifecycleWorldExt, MetaData};
use astrocore_map::{MapSaveOptions, MapSaveWorldExt, TileCoord};
use astrocore_resources::Resources;

use super::*;
use crate::stations::add_grid_to_station;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: weightedRandom
  id: AsteroidOre
  weights:
    OreIron: 1.0
    OreGold: 0.25
- type: dungeonConfig
  id: BlobAsteroid
  layers:
  - !type:NoiseDunGen
    tileCap: 60
    capStd: 0
    layers:
    - tile: Plating
      threshold: -1.0
      noise:
        frequency: 0.02
  - !type:BiomeDunGen
    biomeTemplate: Rocks
- type: biomeTemplate
  id: Rocks
  layers:
  - !type:BiomeEntityLayer
    threshold: -1.0
    allowedTiles: [ Plating ]
    entities: [ AsteroidRock ]
- type: oreDunGen
  id: OreIron
  replacement: AsteroidRock
  entity: AsteroidRockTin
  count: 5
  minGroupSize: 5
  maxGroupSize: 7
- type: oreDunGen
  id: OreGold
  replacement: AsteroidRock
  entity: AsteroidRockGold
  count: 2
  minGroupSize: 1
  maxGroupSize: 1
- type: entity
  id: AsteroidRock
  components:
  - type: Transform
    anchored: true
- type: entity
  id: AsteroidRockTin
  components:
  - type: Transform
    anchored: true
- type: entity
  id: AsteroidRockGold
  components:
  - type: Transform
    anchored: true
- type: salvageMap
  id: Small1
  mapPath: /Maps/Salvage/small-1.yml
  sizeString: salvage-map-wreck-size-small
- type: salvageMap
  id: Broken
  mapPath: /Maps/Salvage/missing.yml
  sizeString: salvage-map-wreck-size-large
- type: entity
  id: Magnet
  components:
  - type: SalvageMagnet
- type: entity
  id: Miner
  components:
  - type: MobState
- type: entity
  id: Carp
  components:
  - type: MobState
  - type: SalvageMobRestrictions
"#;

struct TempDir(std::path::PathBuf);

impl TempDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "astrocore-magnet-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(path.join("Maps/Salvage")).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Scene {
    world: World,
    station: Entity,
    grid: Entity,
    magnet: Entity,
    _dir: TempDir,
}

/// Крушение 4×4 в `Maps/Salvage/small-1.yml`.
fn save_wreck(world: &mut World, dir: &TempDir) {
    let (map, _) = world.create_map(false);
    let wreck = world.create_grid(map);
    let tile = world
        .resource::<astrocore_map::TileDefinitions>()
        .tile("Plating")
        .unwrap();
    world.set_tiles(
        wreck,
        (0..4).flat_map(|x| (0..4).map(move |y| (TileCoord::new(x, y, 0), tile))),
    );
    let saved = world.save_grid(wreck, MapSaveOptions::default()).unwrap();
    std::fs::write(
        dir.0.join("Maps/Salvage/small-1.yml"),
        astrocore_data::to_yaml_string(&saved.document),
    )
    .unwrap();
    world.delete_entity(map);
}

fn scene() -> Scene {
    let mut world = world_with(PROTOTYPES);
    world
        .resource_mut::<astrocore_map::TileDefinitions>()
        .register("Plating", None, 1);
    let dir = TempDir::new();
    save_wreck(&mut world, &dir);
    let mut resources = Resources::default();
    resources.mount(&dir.0);
    world.insert_resource(resources);
    let grid = station(&mut world);
    let station_entity = world.spawn(crate::stations::StationData::default()).id();
    crate::job_specials::add_component_from_node(
        &mut world,
        station_entity,
        &astrocore_data::parse_yaml("type: SalvageMagnetData\n").unwrap(),
        false,
    );
    add_grid_to_station(&mut world, station_entity, grid, None);
    let magnet = spawn_at(&mut world, "Magnet", grid, 8, 8);
    Scene {
        world,
        station: station_entity,
        grid,
        magnet,
        _dir: dir,
    }
}

fn data(world: &World, station: Entity) -> SalvageMagnetData {
    world.get::<SalvageMagnetData>(station).unwrap().clone()
}

/// Первое зерно, дающее крушение `id`.
fn wreck_seed(world: &World, id: &str) -> i32 {
    (0..10_000)
        .find(|seed| {
            matches!(get_salvage_offering(world, *seed),
                Some(SalvageMagnetOffering::Salvage { id: found, .. }) if found == id)
        })
        .expect("зерно крушения")
}

fn run(world: &mut World, seconds: f32) {
    let rate = f32::from(world.resource::<GameTime>().tick_rate);
    for _ in 0..(seconds * rate).ceil() as u32 {
        world.run_tick();
    }
}

#[test]
fn offerings_come_from_the_seed_with_all_three_kinds() {
    let world = world_with(PROTOTYPES);
    assert_eq!(
        get_salvage_offering(&world, 42),
        get_salvage_offering(&world, 42)
    );
    let (mut asteroids, mut debris, mut wrecks) = (0, 0, 0);
    for seed in 0..1000 {
        match get_salvage_offering(&world, seed).unwrap() {
            SalvageMagnetOffering::Asteroid {
                id,
                ores,
                marker_layers,
            } => {
                asteroids += 1;
                assert!(ASTEROID_CONFIGS.contains(&id.as_str()));
                assert!((5..=7).contains(&ores.len()));
                assert_eq!(marker_layers.values().sum::<i32>() as usize, ores.len());
            }
            SalvageMagnetOffering::Debris { id } => {
                debris += 1;
                assert_eq!(id, "ChunkDebris");
            }
            SalvageMagnetOffering::Salvage { size_string, .. } => {
                wrecks += 1;
                assert!(size_string.starts_with("salvage-map-wreck-size-"));
            }
        }
    }
    // Веса 4,5 : 3,5 : 2.
    assert!(asteroids > debris && debris > wrecks && wrecks > 100);
}

#[test]
fn offers_refresh_on_their_cooldown() {
    let mut s = scene();
    s.world
        .get_mut::<SalvageMagnetData>(s.station)
        .unwrap()
        .offer_cooldown = 5.0;
    create_magnet_offers(&mut s.world, s.station);
    let first = data(&s.world, s.station);
    assert_eq!(first.offered.len(), 5);
    // Две первые — круглые, остальные — на единицу больше.
    assert!(first.offered[..2].iter().all(|seed| seed % 10 == 0));
    assert!(
        first.offered[2..]
            .iter()
            .all(|seed| seed.rem_euclid(10) == 1)
    );
    assert!((first.next_offer - 5.0).abs() < 1.0);
    run(&mut s.world, 6.0);
    assert_ne!(data(&s.world, s.station).offered, first.offered);
}

#[test]
fn claimed_wreck_arrives_next_to_the_station_and_leaves_survivors_behind() {
    let mut s = scene();
    let seed = wreck_seed(&s.world, "Small1");
    s.world
        .get_mut::<SalvageMagnetData>(s.station)
        .unwrap()
        .offered = vec![seed];
    on_claim(&mut s.world, s.magnet, 0);
    let active = data(&s.world, s.station);
    assert_eq!(active.active_seed, seed);
    assert!(active.end_time.is_some());
    let wrecks = active.active_entities.clone().expect("обломки притянуты");
    assert_eq!(wrecks.len(), 1);
    let wreck = wrecks[0];
    let map = s.world.get::<Transform>(s.grid).unwrap().map();
    assert_eq!(s.world.get::<Transform>(wreck).unwrap().map(), map);
    // Не на станции.
    let station_box = world_box(&mut s.world, s.grid).unwrap();
    let wreck_box = world_box(&mut s.world, wreck).unwrap();
    assert!(!station_box.intersects(&wreck_box));
    // Пока держится — второе не взять.
    on_claim(&mut s.world, s.magnet, 0);
    assert_eq!(
        data(&s.world, s.station).active_entities,
        Some(wrecks.clone())
    );

    let miner = spawn_at(&mut s.world, "Miner", wreck, 1, 1);
    let carp = spawn_at(&mut s.world, "Carp", wreck, 2, 2);
    s.world
        .get_mut::<SalvageMobRestrictions>(carp)
        .unwrap()
        .linked_entity = Some(wreck);
    let at = s.world.world_transform(miner).unwrap().position;
    end_magnet(&mut s.world, s.station);
    s.world.run_tick();
    assert!(s.world.get_entity(wreck).is_err());
    assert!(s.world.get_entity(carp).is_err());
    // Шахтёр — в космосе на том же месте.
    let transform = s.world.get::<Transform>(miner).unwrap();
    assert_eq!(transform.grid(), None);
    assert_eq!(transform.map(), map);
    let now_at = s.world.world_transform(miner).unwrap().position;
    assert!((now_at - at).length() < 1e-3);
    let ended = data(&s.world, s.station);
    assert!(ended.end_time.is_none() && ended.active_entities.is_none());
}

#[test]
fn hold_time_runs_out_and_missing_files_disintegrate() {
    let mut s = scene();
    let broken = wreck_seed(&s.world, "Broken");
    {
        let mut magnet = s.world.get_mut::<SalvageMagnetData>(s.station).unwrap();
        magnet.offered = vec![broken];
        magnet.active_time = 40.0;
    }
    on_claim(&mut s.world, s.magnet, 0);
    // Файла нет: обломков нет, но магнит занят до конца срока — как в SS14.
    let failed = data(&s.world, s.station);
    assert!(failed.active_entities.is_none());
    assert!(failed.end_time.is_some());
    run(&mut s.world, 41.0);
    let ended = data(&s.world, s.station);
    assert!(ended.end_time.is_none());
    // Срок кончился — новые предложения.
    assert_eq!(ended.offered.len(), 5);

    let seed = wreck_seed(&s.world, "Small1");
    s.world
        .get_mut::<SalvageMagnetData>(s.station)
        .unwrap()
        .offered = vec![seed];
    on_claim(&mut s.world, s.magnet, 0);
    let wreck = data(&s.world, s.station).active_entities.unwrap()[0];
    run(&mut s.world, 10.0);
    assert!(
        data(&s.world, s.station).announced,
        "объявление за 30 секунд"
    );
    run(&mut s.world, 31.0);
    assert!(s.world.get_entity(wreck).is_err());
}

#[test]
fn claimed_asteroid_is_generated_with_ore_and_named() {
    let mut s = scene();
    let seed = (0..10_000)
        .find(|seed| {
            matches!(get_salvage_offering(&s.world, *seed),
                Some(SalvageMagnetOffering::Asteroid { id, .. }) if id == "BlobAsteroid")
        })
        .expect("зерно астероида");
    s.world
        .get_mut::<SalvageMagnetData>(s.station)
        .unwrap()
        .offered = vec![seed];
    on_claim(&mut s.world, s.magnet, 0);
    let asteroid = data(&s.world, s.station).active_entities.expect("астероид")[0];
    assert_eq!(crate::docking::grid_tiles(&s.world, asteroid).len(), 60);
    assert_eq!(
        s.world.get::<MetaData>(asteroid).unwrap().name.as_deref(),
        Some("salvage-asteroid-name")
    );
    s.world.flush_deletions();
    let ores = s
        .world
        .query::<(&MetaData, &Transform)>()
        .iter(&s.world)
        .filter(|(m, t)| {
            t.grid() == Some(asteroid)
                && matches!(
                    m.prototype.as_deref(),
                    Some("AsteroidRockTin" | "AsteroidRockGold")
                )
        })
        .count();
    assert!(ores > 0, "руда в астероиде");
}
