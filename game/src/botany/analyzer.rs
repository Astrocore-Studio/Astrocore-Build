//! Анализатор растений и окно лотка. Анализатор за 0,5 с изучает растение (или растение в
//! лотке, или гены пакета семян и плода) и открывает окно: здоровье, рост, свойства с
//! отличием от вида, мутации, условия, газы, химия плодов, предупреждения; окно обновляется
//! вместе с растением и закрывается, если анализатор выпустили, убрали или выключили. Окно
//! лотка показывает воду, удобрения, сорняки, вредителей, яды, реагенты почвы и
//! предупреждения. Образец — `PlantAnalyzerSystem`, `PlantAnalyzerComponent`,
//! `BotanyAnalyzerState`, клиентские `PlantAnalyzerWindow` и `PlantTrayWindow` SS14 @
//! 2f4a2aad.
//!
//! Отличие от SS14: состояние окон собирает сервер (у SS14 окна читают сетевые компоненты
//! растения), строки предупреждений и мутаций приходят переведёнными. Окно анализатора
//! закрывается, когда растение вне досягаемости (`BoundUserInterfaceCheckRangeEvent`).

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{EventWorldExt, MetaData, RegistryWorldExt};
use astrocore_loc::EntityNameWorldExt;
use astrocore_map::EntGotInsertedIntoContainer;
use astrocore_net::NetEntity;
use astrocore_ui::{BoundUiClosed, UiWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use super::items::{Produce, Seed, plant_component};
use super::mutations::{PlantMutationsChanged, PlantSpeciesChanged};
use super::plant::{
    self, Plant, PlantAtmospheric, PlantChemicals, PlantConsumeExudeGas, PlantData, PlantGrowth,
    PlantHarvest, PlantHolder,
};
use super::tray::{self, PlantTray};
use crate::do_after::{DoAfterArgs, DoAfterDone, DoAfterStart, DoAfterWorldExt};
use crate::examine::loc;
use crate::fixed_point::FixedPoint2;
use crate::hands::Dropped;
use crate::interaction::AfterInteract;
use crate::item_toggle::ItemToggled;
use crate::solution::ReagentId;
use crate::solution_container as containers;

/// Ключи окон (`PlantAnalyzerUiKey.Key`, `PlantTrayUiKey.Key`).
pub const ANALYZER_UI_KEY: &str = "enum.PlantAnalyzerUiKey.Key";
pub const TRAY_UI_KEY: &str = "enum.PlantTrayUiKey.Key";

fn half() -> f32 {
    0.5
}

fn end_sound() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Items/Medical/healthscanner.ogg")
}

/// Анализатор (`PlantAnalyzerComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlantAnalyzer {
    /// С.
    #[serde(default = "half")]
    pub scan_delay: f32,
    #[serde(default = "end_sound")]
    pub scanning_end_sound: SoundSpecifier,
    #[serde(skip)]
    pub target: Option<Entity>,
    #[serde(skip)]
    pub plant: Option<Entity>,
    #[serde(skip)]
    pub plant_proto_id: Option<String>,
    #[serde(skip)]
    pub user: Option<Entity>,
}

/// Что изучать (`PlantAnalyzerAttemptEvent`). На цели.
#[derive(Debug, Clone)]
pub struct PlantAnalyzerAttempt {
    pub user: Entity,
    pub target: Option<Entity>,
    pub plant_data: Option<Entity>,
    pub plant_proto_id: Option<String>,
    pub handled: bool,
}

/// Задержка анализа (`PlantAnalyzerDoAfterEvent`).
#[derive(Debug, Clone, Copy)]
pub struct PlantAnalyzerDoAfter;

/// Отличие свойств от вида (`UpdateDelta`): выносливость, урожайность, срок жизни,
/// созревание, плодоношение, сила.
pub type TraitDeltas = [f32; 6];

/// Состояние окна анализатора (по `BotanyAnalyzerState` и `PlantAnalyzerWindow`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PlantAnalyzerUiState {
    /// Сканируемая сущность — для вида в окне (`PlantSprite`).
    pub target: Option<NetEntity>,
    pub name: String,
    pub health: f32,
    pub endurance: f32,
    pub ready_for_harvest: bool,
    pub age: i32,
    pub harvest_age: f32,
    pub yield_: i32,
    pub lifespan: f32,
    pub maturation: f32,
    pub production: f32,
    pub potency: f32,
    pub deltas: Option<TraitDeltas>,
    pub mutation_level: f32,
    pub max_mutation_level: f32,
    pub mutation_mod: f32,
    pub max_mutation_mod: f32,
    pub growth_stage: i32,
    pub growth_stages: i32,
    pub harvest_type: Option<String>,
    pub temperature: Option<(f32, f32)>,
    pub pressure: Option<(f32, f32)>,
    pub water: Option<f32>,
    pub nutrients: Option<f32>,
    pub consumed: Vec<(String, f32)>,
    pub exuded: Vec<(String, f32)>,
    pub chemicals: Vec<(ReagentId, f32)>,
    pub mutations: Vec<String>,
    pub warnings: Vec<String>,
}

/// Состояние окна лотка (по `PlantTrayWindow`): значение и предел.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PlantTrayUiState {
    pub name: String,
    pub status: String,
    pub water: (f32, f32),
    pub nutrients: (f32, f32),
    pub weeds: (f32, f32),
    pub pests: (f32, f32),
    pub toxins: (f32, f32),
    pub reagents: Vec<(ReagentId, FixedPoint2)>,
    pub warnings: Vec<String>,
}

fn lines(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split('\n')
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
}

/// Собрать состояние окна анализатора: по живому растению или по генам.
pub fn analyzer_state(
    world: &World,
    target: Entity,
    plant_entity: Option<Entity>,
    proto: Option<&str>,
) -> Option<PlantAnalyzerUiState> {
    let core = plant_component::<Plant>(world, plant_entity, proto)?;
    let holder = plant_component::<PlantHolder>(world, plant_entity, proto)?;
    let live = plant_entity
        .filter(|p| world.get::<Plant>(*p).is_some() && world.get::<PlantHolder>(*p).is_some());
    let harvest_age = match live {
        Some(p) => plant::next_harvest_age(world, p) as f32,
        None => core.maturation,
    };
    let deltas = plant_component::<Plant>(world, None, proto).map(|base| {
        [
            core.endurance - base.endurance,
            (core.yield_ - base.yield_) as f32,
            core.lifespan - base.lifespan,
            core.maturation - base.maturation,
            core.production - base.production,
            core.potency - base.potency,
        ]
    });
    let harvest_type = plant_component::<PlantHarvest>(world, plant_entity, proto).map(|h| {
        let kind = format!("{:?}", h.harvest_repeat);
        loc(
            world,
            "botany-ui-harvest-type-value",
            &[("type", kind.into())],
        )
    });
    let atmos = plant_component::<PlantAtmospheric>(world, plant_entity, proto);
    let growth = plant_component::<PlantGrowth>(world, plant_entity, proto);
    let multiplier = live
        .and_then(|p| plant::get_tray(world, p))
        .and_then(|t| world.get::<PlantTray>(t))
        .map_or(1.0, |t| t.tray_consumption_multiplier);
    let gases = plant_component::<PlantConsumeExudeGas>(world, plant_entity, proto);
    let positive = |map: &std::collections::BTreeMap<String, f32>| -> Vec<(String, f32)> {
        map.iter()
            .filter(|(_, amount)| **amount > 0.0)
            .map(|(gas, amount)| (gas.clone(), *amount))
            .collect()
    };
    let chemicals = plant_component::<PlantChemicals>(world, plant_entity, proto)
        .map(|chems| {
            chems
                .chemicals
                .iter()
                .filter_map(|(id, quantity)| {
                    let mut amount = quantity.min.float();
                    if quantity.potency_divisor > 0.0 && core.potency > 0.0 {
                        amount += core.potency / quantity.potency_divisor;
                    }
                    if quantity.max > FixedPoint2::ZERO {
                        amount = amount.min(quantity.max.float());
                    }
                    (amount > 0.0).then(|| (ReagentId::new(id.clone()), amount))
                })
                .collect()
        })
        .unwrap_or_default();
    let mutations = match plant_entity {
        Some(p) if world.get_entity(p).is_ok() => super::traits::trait_states(world, p)
            .iter()
            .map(|key| loc(world, key, &[]))
            .collect(),
        _ => Vec::new(),
    };
    let warnings = match live {
        Some(p) => lines(&plant::examine_markup(world, p))
            .chain(lines(&plant::warnings_markup(world, p)))
            .collect(),
        None => Vec::new(),
    };
    Some(PlantAnalyzerUiState {
        target: world.get::<NetEntity>(target).copied(),
        name: world.entity_name(target),
        health: holder.health,
        endurance: core.endurance,
        ready_for_harvest: holder.ready_for_harvest,
        age: holder.age,
        harvest_age,
        yield_: core.yield_,
        lifespan: core.lifespan,
        maturation: core.maturation,
        production: core.production,
        potency: core.potency,
        deltas,
        mutation_level: holder.mutation_levels.values().sum(),
        max_mutation_level: holder.max_mutation_level,
        mutation_mod: holder.mutation_mod,
        max_mutation_mod: holder.max_mutation_mod,
        growth_stage: live.map_or(0, |p| plant::growth_stage(world, p)),
        growth_stages: core.growth_stages,
        harvest_type,
        temperature: atmos
            .as_ref()
            .map(|a| (a.low_heat_tolerance, a.high_heat_tolerance)),
        pressure: atmos
            .as_ref()
            .map(|a| (a.low_pressure_tolerance, a.high_pressure_tolerance)),
        water: growth.as_ref().map(|g| g.water_consumption * multiplier),
        nutrients: growth.as_ref().map(|g| g.nutrient_consumption * multiplier),
        consumed: gases
            .as_ref()
            .map(|g| positive(&g.consume_gasses))
            .unwrap_or_default(),
        exuded: gases
            .as_ref()
            .map(|g| positive(&g.exude_gasses))
            .unwrap_or_default(),
        chemicals,
        mutations,
        warnings,
    })
}

/// Собрать состояние окна лотка.
pub fn tray_state(world: &mut World, tray_entity: Entity) -> Option<PlantTrayUiState> {
    let component = world.get::<PlantTray>(tray_entity)?.clone();
    let status = match tray::get_plant(world, tray_entity).and_then(|p| world.get::<PlantData>(p)) {
        Some(data) => {
            let name = loc(world, &data.name.clone(), &[]);
            loc(world, "botany-ui-tray-plant", &[("plant", name.into())])
        }
        None => loc(world, "botany-ui-tray-empty", &[]),
    };
    let reagents = containers::solution_named(world, tray_entity, &component.soil_solution_name)
        .map(|(_, s)| s.contents)
        .unwrap_or_default();
    Some(PlantTrayUiState {
        name: world.entity_name(tray_entity),
        status,
        water: (component.water_level, component.max_water_level),
        nutrients: (component.nutrition_level, component.max_nutrition_level),
        weeds: (component.weed_level, component.max_weed_level),
        pests: (component.pest_level, component.max_pest_level),
        toxins: (component.toxin_level, component.max_toxin_level),
        reagents,
        warnings: lines(&tray::warnings_markup(world, tray_entity)).collect(),
    })
}

/// Обновить окно лотка.
pub fn update_tray_ui(world: &mut World, tray_entity: Entity) {
    if world
        .get::<astrocore_ui::UserInterface>(tray_entity)
        .is_none()
    {
        return;
    }
    if let Some(state) = tray_state(world, tray_entity) {
        world.set_ui_state(tray_entity, TRAY_UI_KEY, &state);
    }
}

fn update_analyzer_ui(world: &mut World, analyzer: Entity) {
    let Some(component) = world.get::<PlantAnalyzer>(analyzer).cloned() else {
        return;
    };
    let Some(target) = component.target else {
        return;
    };
    if world.get_entity(target).is_err() {
        return;
    }
    if let Some(state) = analyzer_state(
        world,
        target,
        component.plant,
        component.plant_proto_id.as_deref(),
    ) {
        world.set_ui_state(analyzer, ANALYZER_UI_KEY, &state);
    }
}

/// Обновить окна анализаторов, изучающих растение (`UpdatePlantUi`).
pub fn update_plant_ui(world: &mut World, plant_entity: Entity) {
    let analyzers: Vec<Entity> = world
        .query::<(Entity, &PlantAnalyzer)>()
        .iter(world)
        .filter(|(_, a)| a.target == Some(plant_entity))
        .map(|(e, _)| e)
        .collect();
    for analyzer in analyzers {
        update_analyzer_ui(world, analyzer);
    }
}

/// Кончить анализ (`Stop`).
fn stop(world: &mut World, analyzer: Entity, deactivate: bool) {
    let user = {
        let Some(mut component) = world.get_mut::<PlantAnalyzer>(analyzer) else {
            return;
        };
        if component.target.is_none() && component.plant.is_none() && component.user.is_none() {
            return;
        }
        component.target = None;
        component.plant = None;
        component.plant_proto_id = None;
        component.user.take()
    };
    if deactivate {
        crate::item_toggle::try_deactivate(world, analyzer, None, false);
    }
    if let Some(user) = user {
        world.close_ui(analyzer, ANALYZER_UI_KEY, user);
    }
}

fn try_analyze(world: &mut World, target: Entity, user: Entity) -> Option<PlantAnalyzerAttempt> {
    let mut attempt = PlantAnalyzerAttempt {
        user,
        target: None,
        plant_data: None,
        plant_proto_id: None,
        handled: false,
    };
    world.raise(target, &mut attempt);
    attempt.handled.then_some(attempt)
}

fn on_after_interact(world: &mut World, analyzer: Entity, event: &mut AfterInteract) {
    let Some(target) = event.target else {
        return;
    };
    if event.handled || !event.can_reach {
        return;
    }
    let Some(attempt) = try_analyze(world, target, event.user) else {
        return;
    };
    let target = attempt.target.unwrap_or(target);
    let delay = world
        .get::<PlantAnalyzer>(analyzer)
        .map_or(0.5, |a| a.scan_delay);
    let mut args = DoAfterArgs::new(
        event.user,
        f64::from(delay),
        Some(target),
        Some(analyzer),
        Some(analyzer),
    );
    args.break_on_move = true;
    args.need_hand = true;
    event.handled = world.try_start_do_after(args, PlantAnalyzerDoAfter) != DoAfterStart::Refused;
}

fn on_do_after(world: &mut World, analyzer: Entity, event: &mut DoAfterDone<PlantAnalyzerDoAfter>) {
    if event.handled || event.cancelled {
        return;
    }
    let Some(target) = event.target else {
        return;
    };
    let user = event.user;
    let Some(attempt) = try_analyze(world, target, user) else {
        return;
    };
    let target = attempt.target.unwrap_or(target);
    if let Some(sound) = world
        .get::<PlantAnalyzer>(analyzer)
        .map(|a| a.scanning_end_sound.clone())
    {
        world.play_entity(&sound, analyzer, None);
    }
    if let Some(mut component) = world.get_mut::<PlantAnalyzer>(analyzer) {
        component.target = Some(target);
        component.plant = attempt.plant_data;
        component.plant_proto_id = attempt.plant_proto_id;
        component.user = Some(user);
    }
    crate::item_toggle::try_activate(world, analyzer, None, false);
    world.open_ui(analyzer, ANALYZER_UI_KEY, user);
    update_analyzer_ui(world, analyzer);
    event.handled = true;
}

fn proto_of(world: &World, entity: Entity) -> Option<String> {
    world
        .get::<MetaData>(entity)
        .and_then(|m| m.prototype.as_deref().map(str::to_owned))
}

pub(super) fn register(world: &mut World) {
    world.register_data_component::<PlantAnalyzer>();
}

pub(super) fn install(world: &mut World) {
    // Что изучать: само растение, растение лотка, гены пакета или плода.
    world.subscribe::<Plant, PlantAnalyzerAttempt>(|world, plant_entity, event| {
        if event.handled {
            return;
        }
        event.plant_data = Some(plant_entity);
        event.plant_proto_id = proto_of(world, plant_entity);
        event.handled = true;
    });
    world.subscribe::<PlantTray, PlantAnalyzerAttempt>(|world, tray_entity, event| {
        let Some(plant_entity) = tray::get_plant(world, tray_entity) else {
            return;
        };
        world.raise(plant_entity, event);
        event.target.get_or_insert(plant_entity);
    });
    world.subscribe::<Seed, PlantAnalyzerAttempt>(|world, seed, event| {
        if event.handled {
            return;
        }
        let Some(component) = world.get::<Seed>(seed) else {
            return;
        };
        event.plant_data = component.plant_data;
        event.plant_proto_id = Some(component.plant_proto_id.clone());
        event.handled = true;
    });
    world.subscribe::<Produce, PlantAnalyzerAttempt>(|world, produce, event| {
        if event.handled {
            return;
        }
        let Some(component) = world.get::<Produce>(produce) else {
            return;
        };
        event.plant_data = component.plant_data;
        event.plant_proto_id = component.plant_proto_id.clone();
        event.handled = true;
    });
    world.subscribe::<PlantAnalyzer, AfterInteract>(on_after_interact);
    world.subscribe::<PlantAnalyzer, DoAfterDone<PlantAnalyzerDoAfter>>(on_do_after);
    // Окно закрывается, если растение вне досягаемости (`OnUiRangeCheck`).
    world.subscribe::<PlantAnalyzer, astrocore_ui::UiRangeCheck>(|world, analyzer, event| {
        if event.result == astrocore_ui::UiRangeResult::Fail || event.key != ANALYZER_UI_KEY {
            return;
        }
        let Some(comp) = world.get::<PlantAnalyzer>(analyzer) else {
            return;
        };
        let (user, target) = (comp.user, comp.target);
        let fine = match (user, target) {
            (Some(user), Some(target)) => {
                event.actor == user
                    && world.get_entity(target).is_ok()
                    && crate::interaction::InteractionWorldExt::in_range_unobstructed(
                        world,
                        user,
                        target,
                        crate::interaction::INTERACTION_RANGE,
                    )
            }
            _ => false,
        };
        if !fine {
            event.result = astrocore_ui::UiRangeResult::Fail;
        }
    });
    world.subscribe::<PlantAnalyzer, BoundUiClosed>(|world, analyzer, event| {
        let user = world.get::<PlantAnalyzer>(analyzer).and_then(|a| a.user);
        if event.key == ANALYZER_UI_KEY && Some(event.actor) == user {
            stop(world, analyzer, true);
        }
    });
    world.subscribe::<PlantAnalyzer, ItemToggled>(|world, analyzer, event| {
        if !event.activated {
            stop(world, analyzer, false);
        }
    });
    world.subscribe::<PlantAnalyzer, Dropped>(|world, analyzer, _| stop(world, analyzer, true));
    world.subscribe::<PlantAnalyzer, EntGotInsertedIntoContainer>(|world, analyzer, _| {
        stop(world, analyzer, true);
    });
    world.subscribe_broadcast::<PlantMutationsChanged>(|world, event| {
        update_plant_ui(world, event.plant);
    });
    world.subscribe_broadcast::<PlantSpeciesChanged>(|world, event| {
        let analyzers: Vec<Entity> = world
            .query::<(Entity, &PlantAnalyzer)>()
            .iter(world)
            .filter(|(_, a)| a.target == Some(event.old_plant))
            .map(|(e, _)| e)
            .collect();
        for analyzer in analyzers {
            if let Some(mut component) = world.get_mut::<PlantAnalyzer>(analyzer) {
                component.target = Some(event.new_plant);
                component.plant = Some(event.new_plant);
                component.plant_proto_id = Some(event.new_prototype.clone());
            }
            update_analyzer_ui(world, analyzer);
        }
    });
    world.subscribe::<PlantTray, astrocore_ui::BoundUiOpened>(|world, tray_entity, _| {
        update_tray_ui(world, tray_entity);
    });
}
