//! Фоновый звук сущности: включить или выключить. Образец —
//! `SharedAmbientSoundSystem.SetAmbience` SS14 @ 2f4a2aad; сам звук — `AmbientSound`
//! движка.

use astrocore_audio::AmbientSound;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

/// Включить или выключить фоновый звук (`SetAmbience`); без изменения — без пометки.
pub fn set_ambience(world: &mut World, entity: Entity, enabled: bool) {
    if let Some(mut ambient) = world.get_mut::<AmbientSound>(entity)
        && ambient.enabled != enabled
    {
        ambient.enabled = enabled;
    }
}
