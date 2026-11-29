//! Звуки шагов: у существ с меткой `FootstepSound`, которые идут по своей воле и не в
//! невесомости, — звук через каждые 1,5 м шагом и 2 м бегом; звук ног самого существа, иначе
//! обуви, иначе того, что лежит на клетке (лужа звучит основным реагентом), иначе тайла —
//! в обуви или босиком; на карте без грида — звук карты. Образец — `SharedMoverController`
//! (`TryGetSound`, `TryGetFootstepSound`), `FootstepModifierComponent`,
//! `MobMoverComponent` (расстояния шага), `GetFootstepSoundEvent`,
//! `SharedPuddleSystem.OnGetFootstepSound` SS14 @ 2f4a2aad.
//!
//! Как в SS14: громкость звука прибавляется к нему дважды (`AddVolume(Volume + модификатор)`).
//! Звук шагов играет сервер всем, кто рядом, вместе с самим идущим — предсказания нет.

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{EventWorldExt, GameWorldExt, PostUpdate, RegistryWorldExt};
use astrocore_map::{MapGrid, TileCoord, TileDefinitions, Transform, TransformWorldExt};
use astrocore_math::Vec2;
use astrocore_movement::{InputMover, MobMover, MoveButtons};
use astrocore_prototypes::Prototypes;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::inventory::InventoryWorldExt;
use crate::tag::TagWorldExt;

/// Метка существ со звуком шагов (`FootstepSoundTag`).
pub const FOOTSTEP_TAG: &str = "FootstepSound";
/// Прибавка громкости бегом и шагом (`InputMoverComponent.SprintingSoundModifier`,
/// `WalkingSoundModifier`).
const SPRINTING_SOUND_MODIFIER: f32 = 3.5;
const WALKING_SOUND_MODIFIER: f32 = 1.5;
/// Расстояния шага (`StepSoundMoveDistanceRunning`, `…Walking`).
const STEP_DISTANCE_RUNNING: f32 = 2.0;
const STEP_DISTANCE_WALKING: f32 = 1.5;

/// Свой звук шагов: у ног, обуви, предмета на клетке или карты (`FootstepModifierComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FootstepModifier {
    #[serde(default)]
    pub footstep_sound_collection: Option<SoundSpecifier>,
}

/// Пройденное с прошлого шага (`MobMoverComponent.LastPosition`, `StepSoundDistance`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq)]
pub struct FootstepTracker {
    pub last: Option<(Entity, Vec2)>,
    pub distance: f32,
}

/// Звук шага на клетке (`GetFootstepSoundEvent`). На лежащем на клетке.
#[derive(Debug, Clone)]
pub struct GetFootstepSound {
    pub walker: Entity,
    pub sound: Option<SoundSpecifier>,
}

fn sound_of(node: Option<&astrocore_data::DataNode>) -> Option<SoundSpecifier> {
    astrocore_data::from_node(node?).ok()
}

/// Звук тайла (`ContentTileDefinition.FootstepSounds`, `BarestepSounds`).
fn tile_sound(world: &World, type_id: u16, shoes: bool) -> Option<SoundSpecifier> {
    let id = world
        .get_resource::<TileDefinitions>()?
        .get(type_id)?
        .id
        .clone();
    let node = world
        .get_resource::<Prototypes>()?
        .resolved_node("tile", &id)?;
    let key = if shoes {
        "footstepSounds"
    } else {
        "barestepSounds"
    };
    sound_of(node.get(key))
}

fn modifier(world: &World, entity: Entity) -> Option<Option<SoundSpecifier>> {
    world
        .get::<FootstepModifier>(entity)
        .map(|m| m.footstep_sound_collection.clone())
}

/// Звук шага (`TryGetSound` без подсчёта расстояния, `TryGetFootstepSound`).
pub fn footstep_sound(world: &mut World, walker: Entity) -> Option<SoundSpecifier> {
    if let Some(sound) = modifier(world, walker) {
        return sound;
    }
    let shoes = world.slot_entity(walker, "shoes");
    if let Some(sound) = shoes.and_then(|s| modifier(world, s)) {
        return sound;
    }
    let transform = world.get::<Transform>(walker)?;
    let grid = transform
        .grid()
        .filter(|g| world.get::<MapGrid>(*g).is_some());
    let Some(grid) = grid else {
        // Без грида — звук карты.
        let map = transform.map()?;
        return modifier(world, map).flatten();
    };
    let coordinates = world.coordinates(walker)?;
    let local = if coordinates.parent == grid {
        coordinates.position
    } else {
        let map = world.to_map_coordinates(coordinates)?;
        world.world_transform(grid)?.to_local(map.position)
    };
    let cell = TileCoord::containing(local, coordinates.z);
    let anchored: Vec<Entity> = world
        .get::<MapGrid>(grid)
        .map(|g| g.anchored_at(cell).to_vec())
        .unwrap_or_default();
    for entity in anchored {
        let mut event = GetFootstepSound {
            walker,
            sound: None,
        };
        world.raise(entity, &mut event);
        if event.sound.is_some() {
            return event.sound;
        }
        if let Some(sound) = modifier(world, entity) {
            return sound;
        }
    }
    let type_id = world.get::<MapGrid>(grid)?.tile(cell).type_id;
    tile_sound(world, type_id, shoes.is_some())
}

/// Звук шага по луже — основным реагентом (`OnGetFootstepSound`).
fn on_puddle_footstep(world: &mut World, puddle: Entity, event: &mut GetFootstepSound) {
    let Some((_, solution)) = crate::puddle::puddle_solution_of(world, puddle) else {
        return;
    };
    let Some(reagent) = solution.primary_reagent().map(|r| r.prototype.clone()) else {
        return;
    };
    if reagent.trim().is_empty() {
        return;
    }
    let node = world
        .get_resource::<Prototypes>()
        .and_then(|p| p.resolved_node("reagent", &reagent));
    if let Some(node) = node {
        event.sound = sound_of(node.get("footstepSound"));
    }
}

/// Шаги за такт (`HandleMobMovement`, конец).
fn update(world: &mut World) {
    let walkers: Vec<(Entity, MoveButtons)> = world
        .query::<(Entity, &InputMover, &MobMover)>()
        .iter(world)
        .filter(|(_, input, _)| input.can_move && input.held.direction() != Vec2::ZERO)
        .map(|(e, input, _)| (e, input.held))
        .collect();
    for (walker, held) in walkers {
        if !world.has_tag(walker, FOOTSTEP_TAG) {
            continue;
        }
        let Some(coordinates) = world.coordinates(walker) else {
            continue;
        };
        let sprinting = !held.contains(MoveButtons::WALK);
        let needed = if sprinting {
            STEP_DISTANCE_RUNNING
        } else {
            STEP_DISTANCE_WALKING
        };
        let weightless = crate::gravity::is_weightless(world, walker);
        let mut tracker = world
            .get::<FootstepTracker>(walker)
            .copied()
            .unwrap_or_default();
        if weightless {
            // В космосе никто не услышит писка.
            tracker.last = Some((coordinates.parent, coordinates.position));
            world.entity_mut(walker).insert(tracker);
            continue;
        }
        // Переход между гридами (или первый шаг) — сразу звук.
        match tracker.last {
            Some((parent, position)) if parent == coordinates.parent => {
                let distance = (coordinates.position - position).length();
                if distance > needed {
                    tracker.distance = needed;
                } else {
                    tracker.distance += distance;
                }
            }
            _ => tracker.distance = needed,
        }
        tracker.last = Some((coordinates.parent, coordinates.position));
        let step = tracker.distance >= needed;
        if step {
            tracker.distance -= needed;
        }
        world.entity_mut(walker).insert(tracker);
        if !step {
            continue;
        }
        let Some(sound) = footstep_sound(world, walker) else {
            continue;
        };
        let modifier = if sprinting {
            SPRINTING_SOUND_MODIFIER
        } else {
            WALKING_SOUND_MODIFIER
        };
        let mut params = sound.params();
        // `AddVolume(Volume + модификатор)`: громкость звука удваивается — как в SS14.
        params.volume = 2.0 * params.volume + modifier;
        world.play_entity(&sound.with_params(params), walker, None);
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<FootstepModifier>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<crate::puddle::Puddle, GetFootstepSound>(on_puddle_footstep);
    world.add_game_systems(PostUpdate, update);
}

#[cfg(test)]
mod tests;
