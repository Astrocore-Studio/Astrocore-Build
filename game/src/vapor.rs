//! Облачко распылителя («пар»): летит брошенным, на каждой новой клетке отдаёт реакциям на
//! тайле долю каждого реагента (не меньше минимума), касанием обрызгивает задетых и пропадает
//! о твёрдую преграду, пустое — исчезает. Образец — `VaporSystem`, `VaporComponent`,
//! `VaporVisuals` SS14 @ 2f4a2aad.

use astrocore_ecs::{EventWorldExt, GameWorldExt, LifecycleWorldExt, RegistryWorldExt, Update};
use astrocore_map::{MapCoordinates, MapWorldExt, TileCoord, TransformWorldExt};
use astrocore_math::Vec2;
use astrocore_net::AppearanceWorldExt;
use astrocore_physics::{Fixtures, Physics, StartCollide};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::content::groups;
use crate::fixed_point::FixedPoint2;
use crate::projectiles::TimedDespawn;
use crate::reactive::ReactionMethod;
use crate::solution_container::{self as containers, SolutionComponent};

/// Ключ цвета облачка (`VaporVisuals.Color`).
pub const VAPOR_COLOR: &str = "enum.VaporVisuals.Color";
/// Ключ «распылено» (`VaporVisuals.State`).
pub const VAPOR_STATE: &str = "enum.VaporVisuals.State";

fn min_transfer() -> f32 {
    0.05
}

/// Облачко (`VaporComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Vapor {
    /// Клетка, где реакции уже были: грид и клетка.
    #[serde(skip)]
    pub previous_tile: Option<(Entity, TileCoord)>,
    #[serde(default)]
    pub transfer_amount_percentage: f32,
    #[serde(default = "min_transfer")]
    pub minimum_transfer_amount: f32,
    #[serde(default)]
    pub active: bool,
}

/// Вид облачка (`VaporVisualsComponent`): данные клиентского вида.
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaporVisuals {
    #[serde(default)]
    pub animation_time: Option<f32>,
    #[serde(default)]
    pub animation_state: Option<String>,
}

/// Запустить облачко (`Start`): бросок со скоростью, время жизни — до цели.
pub fn start(
    world: &mut World,
    vapor: Entity,
    direction: Vec2,
    speed: f32,
    target: MapCoordinates,
    alive_time: f32,
    user: Option<Entity>,
) {
    let Some(mut component) = world.get_mut::<Vapor>(vapor) else {
        return;
    };
    component.active = true;
    world.entity_mut(vapor).insert(TimedDespawn {
        lifetime: alive_time,
    });
    if world.get::<Physics>(vapor).is_none() {
        return;
    }
    crate::throwing::try_throw(world, vapor, direction, speed, user, false);
    let Some(position) = world.map_coordinates(vapor).map(|c| c.position) else {
        return;
    };
    let distance = (target.position - position).length();
    let velocity = world
        .get::<Physics>(vapor)
        .map_or(0.0, |p| p.linear_velocity.length());
    let time = distance / velocity;
    if let Some(mut despawn) = world.get_mut::<TimedDespawn>(vapor) {
        despawn.lifetime = alive_time.min(time);
    }
}

/// Набрать в облачко из раствора (`TryAddSolution`); цвет — цвет набранного.
pub fn try_add_solution(
    world: &mut World,
    vapor: Entity,
    soln: Entity,
    split: FixedPoint2,
) -> bool {
    if containers::solution(world, soln).is_none_or(|s| s.volume <= FixedPoint2::ZERO)
        || split <= FixedPoint2::ZERO
        || world.get::<Vapor>(vapor).is_none()
    {
        return false;
    }
    let taken = containers::split_solution(world, soln, split);
    if world.get::<astrocore_net::Appearance>(vapor).is_some() {
        let catalog = crate::solution::reagents(world);
        let mut color = taken.color(&catalog);
        color.a = 1.0;
        world.set_appearance(vapor, VAPOR_COLOR, color.to_hex());
        world.set_appearance(vapor, VAPOR_STATE, true);
    }
    containers::try_add_solution(world, vapor, &taken)
}

fn on_collide(world: &mut World, vapor: Entity, event: &mut StartCollide) {
    let Some(solution) = containers::solution(world, vapor).cloned() else {
        return;
    };
    crate::reactive::do_entity_reaction(
        world,
        event.other_entity,
        &solution,
        ReactionMethod::Touch,
    );
    // О стену — конец.
    let blocks = world
        .get::<Fixtures>(event.other_entity)
        .and_then(|f| f.fixtures.get(&event.other_fixture))
        .is_some_and(|f| f.layer.0 & groups::IMPASSABLE != 0 && f.hard);
    if blocks {
        world.queue_delete(vapor);
    }
}

fn update(world: &mut World) {
    let vapors: Vec<(Entity, Vapor)> = world
        .query::<(Entity, &Vapor, &SolutionComponent)>()
        .iter(world)
        .filter(|(_, v, _)| v.active)
        .map(|(e, v, _)| (e, v.clone()))
        .collect();
    for (uid, vapor) in vapors {
        let Some(at) = world.map_coordinates(uid) else {
            continue;
        };
        let Some(tile) = world.tile_at(at) else {
            continue;
        };
        // Клетка, где уже реагировали, пропускается.
        if vapor.previous_tile == Some((tile.grid, tile.coord)) {
            continue;
        }
        let contents = containers::solution(world, uid)
            .map(|s| s.contents.clone())
            .unwrap_or_default();
        for (id, quantity) in contents {
            if quantity == FixedPoint2::ZERO {
                continue;
            }
            // Не меньше минимума: иначе доля стремилась бы к нулю вечно.
            let clamped = (quantity.float() * vapor.transfer_amount_percentage)
                .max(vapor.minimum_transfer_amount);
            let mut reaction = crate::tile_reactions::reaction_tile(
                world,
                tile,
                &id,
                FixedPoint2::from_f32(clamped),
            );
            if reaction > quantity {
                reaction = quantity;
            }
            containers::remove_reagent(world, uid, &id, reaction);
        }
        if containers::solution(world, uid).is_some_and(|s| s.volume == FixedPoint2::ZERO) {
            world.queue_delete(uid);
        }
        if let Some(mut stored) = world.get_mut::<Vapor>(uid) {
            stored.previous_tile = Some((tile.grid, tile.coord));
        }
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Vapor>();
    world.register_data_component::<VaporVisuals>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<Vapor, StartCollide>(on_collide);
    world.add_game_systems(Update, update);
}
