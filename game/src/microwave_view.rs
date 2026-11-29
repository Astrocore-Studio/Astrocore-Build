//! Гул микроволновки на клиенте: пока печь в состоянии «готовит», рядом (до 5 м) звучит
//! зацикленный гул; смена состояния его глушит. Образец — `ClientMicrowaveSystem`
//! (`ActivateMicrowaveCycle`, `DeactivateMicrowaveCycle`) SS14 @ 2f4a2aad.

use astrocore_audio::{AudioParams, AudioWorldExt, SoundSource, SoundStream};
use astrocore_ecs::EventWorldExt;
use astrocore_net::{AppearanceChange, AppearanceValue, AppearanceWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use crate::microwave::{COOKING, Microwave, VISUAL_STATE};

/// Играющий гул (`PlayingStream`).
#[derive(Component, Debug, Clone, Copy)]
struct PlayingStream(SoundStream);

fn update(world: &mut World, microwave: Entity) {
    let cooking = matches!(
        world.appearance(microwave, VISUAL_STATE),
        Some(AppearanceValue::Text(state)) if state == COOKING
    );
    let playing = world.get::<PlayingStream>(microwave).copied();
    match (cooking, playing) {
        (true, None) => {
            let Some(sound) = world
                .get::<Microwave>(microwave)
                .map(|m| m.looping_sound.clone())
            else {
                return;
            };
            let params = sound.params();
            let sound = sound.with_params(AudioParams {
                looped: true,
                max_distance: 5.0,
                ..params
            });
            if let Some(stream) = world.play_local_stream(&sound, SoundSource::Entity(microwave)) {
                world.entity_mut(microwave).insert(PlayingStream(stream));
            }
        }
        (false, Some(PlayingStream(stream))) => {
            world.stop_stream(stream);
            world.entity_mut(microwave).remove::<PlayingStream>();
        }
        _ => {}
    }
}

pub(crate) fn install(world: &mut World) {
    world.subscribe::<Microwave, AppearanceChange>(|world, microwave, _| update(world, microwave));
}

#[cfg(test)]
mod tests {
    use astrocore_audio::SoundQueue;
    use astrocore_ecs::LifecycleWorldExt;

    use super::*;

    #[test]
    fn hum_starts_while_cooking_and_stops_after() {
        let mut world = crate::testing::world_with("");
        install(&mut world);
        let microwave = world.spawn_uninitialized();
        let component: Microwave =
            astrocore_data::from_node(&astrocore_data::parse_yaml("capacity: 10").unwrap())
                .unwrap();
        world
            .entity_mut(microwave)
            .insert((component, astrocore_net::Appearance::default()));
        world.set_appearance(microwave, VISUAL_STATE, COOKING);
        let stream = world.get::<PlayingStream>(microwave).expect("гул").0;
        assert!(
            world
                .resource::<SoundQueue>()
                .0
                .iter()
                .any(|s| s.stream == Some(stream) && s.params.looped)
        );
        world.set_appearance(microwave, VISUAL_STATE, crate::microwave::IDLE);
        assert!(world.get::<PlayingStream>(microwave).is_none());
        assert!(
            world
                .resource::<SoundQueue>()
                .0
                .iter()
                .all(|s| s.stream != Some(stream))
        );
    }
}
