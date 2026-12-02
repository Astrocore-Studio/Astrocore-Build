use astrocore_ecs::{EventWorldExt, LifecycleWorldExt, MetaData};
use astrocore_map::TransformWorldExt;
use astrocore_net::AppearanceWorldExt;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::items::{Produce, Seed, SeedExtractor};
use super::plant::{self, Plant, PlantHolder};
use super::tray::{self, PlantTray};
use crate::fixed_point::FixedPoint2;
use crate::hands::HandsWorldExt;
use crate::interaction::{AfterInteract, InteractHand, InteractUsing};
use crate::solution::ReagentId;
use crate::solution_container as containers;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: reagent
  id: Water
  plantMetabolism:
  - !type:PlantAdjustWater
    amount: 1
- type: reagent
  id: Nutriment
- type: cloningSettings
  id: PlantClone
  components:
  - Plant
  - PlantHarvest
  - PlantChemicals
  - PlantGrowth
  - PlantToxins
  - PlantWeedPest
  - PlantTraitSeedless
- type: cloningSettings
  id: PlantLifecycleClone
  parent: PlantClone
  eventComponents:
  - PlantHolder
- type: randomPlantMutationList
  id: Potent
  mutations:
  - name: MorePotency
    baseOdds: 1
    persists: false
    effect: !type:PlantAdjustPotency
      amount: 10
- type: entity
  id: Human
  components:
  - type: ComplexInteraction
  - type: DoAfter
  - type: Hands
    startingHands:
      hand_right:
        location: Right
- type: entity
  id: Tray
  components:
  - type: PlantTray
    drawWarnings: true
  - type: Solution
    id: soil
    solution:
      maxVol: 200
  - type: Appearance
- type: entity
  id: WheatPlants
  components:
  - type: Appearance
  - type: Plant
    lifespan: 25
    maturation: 6
    production: 3
    yield: 3
    potency: 5
  - type: PlantData
    name: seeds-wheat-name
    packetPrototype: WheatSeeds
    productPrototypes: [ WheatBushel ]
  - type: PlantHolder
  - type: PlantHarvest
  - type: PlantGrowth
  - type: PlantToxins
  - type: PlantWeedPest
  - type: PlantChemicals
    chemicals:
      Nutriment:
        min: 1
        max: 20
        potencyDivisor: 20
- type: entity
  id: WheatSeeds
  components:
  - type: Item
  - type: Seed
    plantId: WheatPlants
- type: entity
  id: WheatBushel
  components:
  - type: Item
  - type: Appearance
  - type: Solution
    id: food
  - type: Produce
    plantId: WheatPlants
- type: entity
  id: Extractor
  components:
  - type: SeedExtractor
    baseSeeds:
      min: 2
      max: 2
"#;

fn setup() -> (World, Entity, Entity, Entity) {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "Human", grid, 2, 2);
    let tray_entity = spawn_at(&mut world, "Tray", grid, 3, 2);
    (world, grid, user, tray_entity)
}

fn after_interact(world: &mut World, user: Entity, used: Entity, target: Entity) -> bool {
    let mut event = AfterInteract {
        user,
        used,
        target: Some(target),
        click: world.map_coordinates(target).unwrap(),
        can_reach: true,
        handled: false,
    };
    world.raise(used, &mut event);
    event.handled
}

fn plant_seed(world: &mut World, grid: Entity, user: Entity, tray_entity: Entity) -> Entity {
    let seed = spawn_at(world, "WheatSeeds", grid, 2, 2);
    assert!(after_interact(world, user, seed, tray_entity));
    world.flush_deletions();
    assert!(world.get_entity(seed).is_err(), "пакет израсходован");
    tray::get_plant(world, tray_entity).expect("посажено")
}

fn of_prototype(world: &mut World, prototype: &str) -> Vec<Entity> {
    world
        .query::<(Entity, &MetaData)>()
        .iter(world)
        .filter(|(_, m)| m.prototype.as_deref() == Some(prototype))
        .map(|(e, _)| e)
        .collect()
}

fn ripen(world: &mut World, plant_entity: Entity) {
    for _ in 0..40 {
        if world
            .get::<PlantHolder>(plant_entity)
            .is_some_and(|h| h.ready_for_harvest)
        {
            return;
        }
        if let Some(mut holder) = world.get_mut::<PlantHolder>(plant_entity) {
            holder.skip_aging = 0;
            holder.age += 1;
        }
        plant::update_plant(world, plant_entity, true);
    }
    panic!("не созрело");
}

#[test]
fn seeds_plant_into_the_tray_and_the_plant_belongs_to_it() {
    let (mut world, grid, user, tray_entity) = setup();
    let plant_entity = plant_seed(&mut world, grid, user, tray_entity);
    assert_eq!(world.coordinates(plant_entity).unwrap().parent, tray_entity);
    assert_eq!(plant::get_tray(&world, plant_entity), Some(tray_entity));
    let holder = world.get::<PlantHolder>(plant_entity).unwrap();
    assert_eq!(holder.health, 100.0);
    // Второй пакет в занятый лоток не сажается.
    let seed = spawn_at(&mut world, "WheatSeeds", grid, 2, 2);
    assert!(after_interact(&mut world, user, seed, tray_entity));
    assert!(world.get_entity(seed).is_ok());
}

#[test]
fn ripe_plant_gives_produce_with_chemicals_by_potency() {
    let (mut world, grid, user, tray_entity) = setup();
    let plant_entity = plant_seed(&mut world, grid, user, tray_entity);
    ripen(&mut world, plant_entity);
    assert_eq!(
        world.appearance(tray_entity, tray::HARVEST_LIGHT),
        Some(&astrocore_net::AppearanceValue::Bool(true))
    );
    let mut hand = InteractHand {
        user,
        target: plant_entity,
        handled: false,
    };
    world.raise(plant_entity, &mut hand);
    assert!(hand.handled);
    world.flush_deletions();
    let produce = of_prototype(&mut world, "WheatBushel");
    assert_eq!(produce.len(), 3, "урожайность 3");
    // 1 + 5 / 20 единиц.
    let (_, solution) = containers::solution_named(&mut world, produce[0], "food").unwrap();
    assert_eq!(
        solution.prototype_quantity("Nutriment"),
        FixedPoint2::from_cents(125)
    );
    let component = world.get::<Produce>(produce[0]).unwrap();
    assert_eq!(component.plant_proto_id.as_deref(), Some("WheatPlants"));
    assert!(component.plant_data.is_some(), "гены растения");
    // Без повтора урожая растение убрано.
    assert!(world.get_entity(plant_entity).is_err());
    assert!(tray::get_plant(&world, tray_entity).is_none());
}

#[test]
fn genes_travel_from_plant_to_produce_to_seeds() {
    let (mut world, grid, user, tray_entity) = setup();
    let plant_entity = plant_seed(&mut world, grid, user, tray_entity);
    world.get_mut::<Plant>(plant_entity).unwrap().potency = 40.0;
    ripen(&mut world, plant_entity);
    let at = world.coordinates(user).unwrap();
    super::items::spawn_produce(&mut world, plant_entity, at, 1);
    let produce = of_prototype(&mut world, "WheatBushel")[0];
    let extractor = spawn_at(&mut world, "Extractor", grid, 2, 3);
    assert!(world.try_pickup_any_hand(user, produce, false));
    let mut event = InteractUsing {
        user,
        used: produce,
        target: extractor,
        click: world.map_coordinates(extractor).unwrap(),
        handled: false,
    };
    world.raise(extractor, &mut event);
    assert!(event.handled);
    assert!(world.get::<SeedExtractor>(extractor).is_some());
    world.flush_deletions();
    let seeds = of_prototype(&mut world, "WheatSeeds");
    assert_eq!(seeds.len(), 2);
    let seed = world.get::<Seed>(seeds[0]).unwrap().clone();
    let genes = super::items::plant_component::<Plant>(&world, seed.plant_data, None).unwrap();
    assert_eq!(genes.potency, 40.0);
    // Новая грядка: посаженное растение получает гены пакета.
    let second = spawn_at(&mut world, "Tray", grid, 5, 5);
    assert!(after_interact(&mut world, user, seeds[0], second));
    let planted = tray::get_plant(&world, second).unwrap();
    assert_eq!(world.get::<Plant>(planted).unwrap().potency, 40.0);
}

#[test]
fn soil_reagents_act_on_the_tray_and_wear_off() {
    let (mut world, _, _, tray_entity) = setup();
    world.get_mut::<PlantTray>(tray_entity).unwrap().water_level = 50.0;
    let soln = containers::try_get_solution(&mut world, tray_entity, "soil").unwrap();
    containers::try_add_reagent(
        &mut world,
        soln,
        ReagentId::new("Water"),
        FixedPoint2::new(10),
        None,
    );
    tray::update_reagents(&mut world, tray_entity);
    assert_eq!(
        world.get::<PlantTray>(tray_entity).unwrap().water_level,
        51.0
    );
    let (_, solution) = containers::solution_named(&mut world, tray_entity, "soil").unwrap();
    assert_eq!(solution.prototype_quantity("Water"), FixedPoint2::new(9));
    // Нет воды — горит лампочка.
    tray::adjust_water(&mut world, tray_entity, -100.0);
    assert_eq!(
        world.appearance(tray_entity, tray::WATER_LIGHT),
        Some(&astrocore_net::AppearanceValue::Bool(true))
    );
}

#[test]
fn thirsty_plant_sickens_and_dies_and_mutations_fire_on_the_cycle() {
    let (mut world, grid, user, tray_entity) = setup();
    let plant_entity = plant_seed(&mut world, grid, user, tray_entity);
    plant::adjust_mutation_level(&mut world, plant_entity, "Potent", 1.0);
    plant::update_plant(&mut world, plant_entity, true);
    assert_eq!(world.get::<Plant>(plant_entity).unwrap().potency, 15.0);
    {
        let mut soil = world.get_mut::<PlantTray>(tray_entity).unwrap();
        soil.water_level = 0.0;
        soil.nutrition_level = 0.0;
    }
    for _ in 0..200 {
        plant::update_plant(&mut world, plant_entity, true);
        if plant::is_dead(&world, plant_entity) {
            break;
        }
    }
    assert!(plant::is_dead(&world, plant_entity));
    // Мёртвое убирают рукой.
    let mut hand = InteractHand {
        user,
        target: plant_entity,
        handled: false,
    };
    world.raise(plant_entity, &mut hand);
    world.flush_deletions();
    assert!(world.get_entity(plant_entity).is_err());
}

fn apply(world: &mut World, target: Entity, yaml: &str) {
    let node = astrocore_data::parse_yaml(yaml).unwrap();
    let effect = crate::entity_effects::parse_effect(world, &node).expect("эффект известен");
    crate::entity_effects::try_apply_effect(world, target, &effect, 1.0, None);
}

#[test]
fn plant_effects_change_stats_and_young_plants_revert_to_seeds() {
    let (mut world, grid, user, tray_entity) = setup();
    let plant_entity = plant_seed(&mut world, grid, user, tray_entity);
    // Сила 5 → 8; выше 30 станет бесплодным.
    apply(&mut world, plant_entity, "!type:RobustHarvest {}");
    assert_eq!(world.get::<Plant>(plant_entity).unwrap().potency, 8.0);
    world.get_mut::<Plant>(plant_entity).unwrap().potency = 29.0;
    apply(&mut world, plant_entity, "!type:RobustHarvest {}");
    assert!(
        world
            .get::<super::traits::PlantTraitSeedless>(plant_entity)
            .is_some()
    );
    // Потребление воды 0,5 ниже диапазона — только вверх.
    apply(
        &mut world,
        plant_entity,
        r#"!type:PlantChangeStat
targetComponent: PlantGrowth
targetDataField: WaterConsumption
applyRange: { min: 0.9, max: 1.5 }
up: !type:PlantAdjustWaterConsumption
  amount: 0.1
down: !type:PlantAdjustWaterConsumption
  amount: -0.1
"#,
    );
    let growth = world
        .get::<super::plant::PlantGrowth>(plant_entity)
        .unwrap();
    assert!((growth.water_consumption - 0.6).abs() < 1e-5);
    // Совсем молодое растение криоксадон возвращает в пакет семян.
    world.get_mut::<PlantHolder>(plant_entity).unwrap().age = 0;
    apply(&mut world, plant_entity, "!type:PlantCryoxadone {}");
    world.flush_deletions();
    assert!(world.get_entity(plant_entity).is_err());
    let seeds = of_prototype(&mut world, "WheatSeeds");
    assert_eq!(seeds.len(), 1);
    let seed = world.get::<Seed>(seeds[0]).unwrap().clone();
    let genes = super::items::plant_component::<Plant>(&world, seed.plant_data, None).unwrap();
    assert_eq!(genes.potency, 32.0);
}

const SWAB: &str = r#"
- type: entity
  id: Swab
  components:
  - type: Item
  - type: BotanySwab
    swabDelay: 0.5
- type: entity
  id: Clippers
  components:
  - type: Item
  - type: BotanySampleTaker
    sampleProbability: 1
- type: entity
  parent: WheatPlants
  id: OatPlants
  components:
  - type: Plant
    lifespan: 25
    maturation: 6
    production: 3
    yield: 9
    potency: 5
"#;

fn run(world: &mut World, seconds: f32) {
    let rate = f32::from(world.resource::<astrocore_ecs::GameTime>().tick_rate);
    for _ in 0..(seconds * rate).ceil() as u32 {
        astrocore_ecs::GameWorldExt::run_tick(world);
    }
}

#[test]
fn swab_carries_pollen_and_cross_pollinates_the_next_plant() {
    let mut world = world_with(&format!("{PROTOTYPES}{SWAB}"));
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "Human", grid, 2, 2);
    let oats = spawn_at(&mut world, "OatPlants", grid, 3, 2);
    let wheat = spawn_at(&mut world, "WheatPlants", grid, 2, 3);
    let swab = spawn_at(&mut world, "Swab", grid, 2, 2);
    assert!(world.try_pickup_any_hand(user, swab, false));
    after_interact(&mut world, user, swab, oats);
    run(&mut world, 0.6);
    let first = world
        .get::<super::pollination::BotanySwab>(swab)
        .unwrap()
        .clone();
    assert_eq!(first.plant_proto_id.as_deref(), Some("OatPlants"));
    let pollen = first.plant_data.expect("пыльца");
    after_interact(&mut world, user, swab, wheat);
    run(&mut world, 0.6);
    let second = world
        .get::<super::pollination::BotanySwab>(swab)
        .unwrap()
        .clone();
    assert_eq!(second.plant_proto_id.as_deref(), Some("WheatPlants"));
    assert!(world.get_entity(pollen).is_err(), "старая пыльца удалена");
    // Урожайность — своя (3) или пыльцы (9).
    let yield_ = world.get::<Plant>(wheat).unwrap().yield_;
    assert!(yield_ == 3 || yield_ == 9, "{yield_}");
}

#[test]
fn sample_taker_cuts_a_seed_packet_and_marks_the_plant() {
    let mut world = world_with(&format!("{PROTOTYPES}{SWAB}"));
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "Human", grid, 2, 2);
    let tray_entity = spawn_at(&mut world, "Tray", grid, 3, 2);
    let plant_entity = plant_seed(&mut world, grid, user, tray_entity);
    let clippers = spawn_at(&mut world, "Clippers", grid, 2, 2);
    // Рано.
    after_interact(&mut world, user, clippers, plant_entity);
    assert!(of_prototype(&mut world, "WheatSeeds").is_empty());
    world.get_mut::<PlantHolder>(plant_entity).unwrap().age = 6;
    world.get_mut::<Plant>(plant_entity).unwrap().potency = 33.0;
    after_interact(&mut world, user, clippers, plant_entity);
    let seeds = of_prototype(&mut world, "WheatSeeds");
    assert_eq!(seeds.len(), 1);
    let seed = world.get::<Seed>(seeds[0]).unwrap().clone();
    let genes = super::items::plant_component::<Plant>(&world, seed.plant_data, None).unwrap();
    assert_eq!(genes.potency, 33.0);
    assert!(seed.health_override.is_some_and(|h| h <= 70.0));
    assert!(
        world
            .get::<super::traits::PlantTraitSampled>(plant_entity)
            .is_some()
    );
    // Второй раз не даётся.
    after_interact(&mut world, user, clippers, plant_entity);
    assert_eq!(of_prototype(&mut world, "WheatSeeds").len(), 1);
}

const ANALYZER: &str = r#"
- type: entity
  id: Analyzer
  components:
  - type: Item
  - type: ItemToggle
  - type: PlantAnalyzer
"#;

#[test]
fn analyzer_reads_the_plant_through_its_tray_and_seeds_by_genes() {
    let mut world = world_with(&format!("{PROTOTYPES}{ANALYZER}"));
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "Human", grid, 2, 2);
    let tray_entity = spawn_at(&mut world, "Tray", grid, 3, 2);
    let plant_entity = plant_seed(&mut world, grid, user, tray_entity);
    world.get_mut::<Plant>(plant_entity).unwrap().potency = 25.0;
    let analyzer = spawn_at(&mut world, "Analyzer", grid, 2, 2);
    assert!(world.try_pickup_any_hand(user, analyzer, false));
    // Щелчок по лотку изучает растение в нём.
    assert!(after_interact(&mut world, user, analyzer, tray_entity));
    run(&mut world, 0.6);
    let component = world
        .get::<super::analyzer::PlantAnalyzer>(analyzer)
        .unwrap()
        .clone();
    assert_eq!(component.target, Some(plant_entity));
    assert_eq!(component.plant_proto_id.as_deref(), Some("WheatPlants"));
    let state = super::analyzer::analyzer_state(
        &world,
        plant_entity,
        component.plant,
        component.plant_proto_id.as_deref(),
    )
    .unwrap();
    assert_eq!(state.potency, 25.0);
    assert_eq!(state.deltas.unwrap()[5], 20.0, "сила выше вида на 20");
    assert_eq!(state.water, Some(1.0), "0,5 × множитель лотка 2");
    assert_eq!(state.chemicals.len(), 1);
    assert!((state.chemicals[0].1 - 2.25).abs() < 1e-5);
    // Окно анализатора доступно, пока растение рядом (`OnUiRangeCheck`).
    let check = |world: &mut World| {
        let mut event = astrocore_ui::UiRangeCheck {
            target: analyzer,
            key: super::analyzer::ANALYZER_UI_KEY.into(),
            interaction_range: 2.0,
            actor: user,
            result: astrocore_ui::UiRangeResult::Default,
        };
        world.raise(analyzer, &mut event);
        event.result
    };
    assert_eq!(check(&mut world), astrocore_ui::UiRangeResult::Default);
    let far = astrocore_map::EntityCoordinates::new(grid, astrocore_math::Vec2::new(9.5, 2.5));
    astrocore_map::TransformWorldExt::set_coordinates(&mut world, tray_entity, far, None).unwrap();
    assert_eq!(check(&mut world), astrocore_ui::UiRangeResult::Fail);
    let near = astrocore_map::EntityCoordinates::new(grid, astrocore_math::Vec2::new(3.5, 2.5));
    astrocore_map::TransformWorldExt::set_coordinates(&mut world, tray_entity, near, None).unwrap();
    // Выпустил из рук — анализ кончился.
    world.raise(analyzer, &mut crate::hands::Dropped { user });
    assert!(
        world
            .get::<super::analyzer::PlantAnalyzer>(analyzer)
            .unwrap()
            .target
            .is_none()
    );
    // Пакет семян без снимка — свойства вида.
    let seed = spawn_at(&mut world, "WheatSeeds", grid, 2, 2);
    let state = super::analyzer::analyzer_state(&world, seed, None, Some("WheatPlants")).unwrap();
    assert_eq!(state.potency, 5.0);
    assert_eq!(state.growth_stage, 0);
    assert!(state.warnings.is_empty());
    // Окно лотка.
    let tray_state = super::analyzer::tray_state(&mut world, tray_entity).unwrap();
    // Растение уже раз попило (первый шаг сразу после посадки).
    assert_eq!(tray_state.water.1, 100.0);
    assert!(tray_state.water.0 >= 99.0);
    assert_eq!(tray_state.status, "botany-ui-tray-plant");
}
