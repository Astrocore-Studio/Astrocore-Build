//! Разрыв сущности (гиб): сущность разрушается (если никто не против), звучит звук разрыва,
//! подписчики отдают «ошмётки» — их выкидывает рядом с разлётом. Образец — `GibbingSystem`,
//! `BeingGibbedEvent`, `GibbedBeforeDeletionEvent` SS14 @ 2f4a2aad.
//!
//! Ошмётков тела (органов и частей) пока нет: их отдаст система тел, когда она появится.

use astrocore_audio::{AudioParams, AudioWorldExt, SoundSpecifier};
use astrocore_ecs::EventWorldExt;
use astrocore_map::{ContainerWorldExt, EntityCoordinates, TransformWorldExt};
use astrocore_math::Vec2;
use astrocore_physics::PhysicsWorldExt;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

/// Сила разлёта ошмётков (`GibletLaunchImpulse`) и её разброс.
const LAUNCH_IMPULSE: f32 = 8.0;
const LAUNCH_IMPULSE_VARIANCE: f32 = 3.0;

fn gib_sound() -> SoundSpecifier {
    SoundSpecifier::collection("gib").with_params(AudioParams {
        variation: Some(0.025),
        ..AudioParams::default()
    })
}

/// Сущность разрывают (`BeingGibbedEvent`): подписчики добавляют ошмётки.
#[derive(Debug, Clone, Default)]
pub struct BeingGibbed {
    pub giblets: Vec<Entity>,
}

/// Разорванная вот-вот исчезнет (`GibbedBeforeDeletionEvent`).
#[derive(Debug, Clone, Default)]
pub struct GibbedBeforeDeletion {
    pub giblets: Vec<Entity>,
}

/// Разорвать (`Gib`): ошмётки или пусто, если разрушение отменено.
pub fn gib(world: &mut World, entity: Entity, drop_giblets: bool) -> Vec<Entity> {
    if !crate::destructible::destroy_entity(world, entity) {
        return Vec::new();
    }
    world.play_entity(&gib_sound(), entity, None);
    let mut being = BeingGibbed::default();
    world.raise(entity, &mut being);
    if drop_giblets {
        for giblet in &being.giblets {
            drop_next_to(world, *giblet, entity);
            fling(world, *giblet);
        }
    }
    let mut before = GibbedBeforeDeletion {
        giblets: being.giblets.clone(),
    };
    world.raise(entity, &mut before);
    being.giblets
}

/// Положить рядом с сущностью (`DropNextTo`): там же, где она, или у её хозяина.
fn drop_next_to(world: &mut World, item: Entity, near: Entity) {
    let mut place = near;
    while let Some(holder) = world.containing_container(place) {
        place = holder.owner;
    }
    let Some(at) = world.coordinates(place) else {
        return;
    };
    if world.containing_container(item).is_some() {
        let _ = world.remove_from_container(item, Some(at));
    } else {
        let _ = world.set_coordinates(item, EntityCoordinates::new(at.parent, at.position), None);
    }
}

fn fling(world: &mut World, giblet: Entity) {
    let (impulse, angle) = {
        let mut rng = crate::random::random(world);
        (
            LAUNCH_IMPULSE + rng.next_f32() * LAUNCH_IMPULSE_VARIANCE,
            rng.next_f32() * std::f32::consts::TAU,
        )
    };
    world.apply_linear_impulse(giblet, Vec2::new(angle.cos(), angle.sin()) * impulse);
}

#[cfg(test)]
mod tests {
    use astrocore_ecs::LifecycleWorldExt;

    use super::*;
    use crate::testing::{spawn_at, station, world_with};

    #[test]
    fn gib_destroys_and_drops_giblets_next_to_the_body() {
        let mut world = world_with(
            "
- type: entity
  id: Thing
  components:
  - type: Item
",
        );
        let grid = station(&mut world);
        let body = spawn_at(&mut world, "Thing", grid, 3, 3);
        let giblet = spawn_at(&mut world, "Thing", grid, 8, 8);
        world.subscribe::<crate::item::Item, BeingGibbed>(move |_, entity, event| {
            if entity == body {
                event.giblets.push(giblet);
            }
        });
        assert_eq!(gib(&mut world, body, true), vec![giblet]);
        world.flush_deletions();
        assert!(world.get_entity(body).is_err());
        let at = world.coordinates(giblet).unwrap();
        assert_eq!(at.parent, grid);
        assert!((at.position - Vec2::new(3.5, 3.5)).length() < 0.01);
    }
}
