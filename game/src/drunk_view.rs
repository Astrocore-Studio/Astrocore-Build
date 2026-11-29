//! Опьянение на клиенте: пока на теле игрока висит эффект с `DrunkStatusEffect`, мир
//! покачивается — постобработка камеры мира шейдером `drunk` (ADR-0021). Сила плавно
//! тянется к оставшемуся времени эффекта (не больше 100 с) и видна с 50. С
//! `accessibility.disable_drunk_overlay` движения нет, смещение вчетверо сильнее. Образец —
//! `DrunkSystem` и `DrunkOverlay` клиента, шейдер `drunk.swsl` SS14 @ 2f4a2aad.

use astrocore_client::{Game, WorldCamera};
use astrocore_console::{CVarDef, CVarFlags, ConfigWorldExt};
use astrocore_ecs::GameTime;
use astrocore_map::TransformWorldExt;
use astrocore_net::ClientNet;
use bevy::asset::{AssetPath, embedded_asset, embedded_path};
use bevy::core_pipeline::fullscreen_material::{FullscreenMaterial, FullscreenMaterialPlugin};
use bevy::prelude::*;
use bevy::render::RenderApp;
use bevy::render::extract_component::ExtractComponent;
use bevy::render::render_resource::ShaderType;
use bevy::shader::ShaderRef;
use bevy_ecs::world::World as GameWorld;

use crate::drunk::DrunkStatusEffect;
use crate::status_effect::StatusEffectTimes;

/// Без движения в опьянении (`DisableDrunkOverlay`).
pub const DISABLE_DRUNK_OVERLAY: CVarDef<bool> = CVarDef::new(
    "accessibility.disable_drunk_overlay",
    false,
    CVarFlags::CLIENTONLY.union(CVarFlags::ARCHIVE),
    "Опьянение без покачивания экрана: неподвижное смещение.",
);

/// Сила опьянения больше этой не растёт (`MaxBoozePower`).
pub const MAX_BOOZE_POWER: f32 = 100.0;
const BOOZE_POWER_SCALE: f32 = 8.0;
const VISUAL_THRESHOLD: f32 = 10.0;
const POWER_DIVISOR: f32 = 250.0;

/// Параметры шейдера на камере мира.
#[derive(Component, ExtractComponent, Clone, Copy, ShaderType, Default, Debug, PartialEq)]
#[extract_app(RenderApp)]
pub struct DrunkEffect {
    pub booze_power: f32,
    pub time_scale: f32,
    pub phase: f32,
    pub distortion_scale: f32,
    pub time: f32,
}

impl FullscreenMaterial for DrunkEffect {
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Path(
            AssetPath::from_path_buf(embedded_path!("drunk.wesl")).with_source("embedded"),
        )
    }

    fn schedule() -> impl bevy::ecs::schedule::ScheduleLabel + Clone {
        bevy::core_pipeline::Core2d
    }

    fn schedule_configs(
        system: bevy::ecs::schedule::ScheduleConfigs<bevy::ecs::system::BoxedSystem>,
    ) -> bevy::ecs::schedule::ScheduleConfigs<bevy::ecs::system::BoxedSystem> {
        system
            .in_set(bevy::core_pipeline::Core2dSystems::PostProcess)
            .before(bevy::core_pipeline::tonemapping::tonemapping)
    }
}

/// Текущая сила и фаза (`CurrentBoozePower`, `Phase`).
#[derive(Resource, Debug, Default, Clone, Copy)]
struct DrunkState {
    current_booze_power: f32,
    phase: f32,
    shown: bool,
}

/// Сила к оставшемуся времени (`FrameUpdate`).
pub fn approach_booze_power(current: f32, power: f32, frame_time: f32) -> f32 {
    current + BOOZE_POWER_SCALE * (power - current) * frame_time / (power + 1.0)
}

/// Сила в долю шейдера (`BoozePowerToVisual`): ниже 50 — ничего.
pub fn booze_power_to_visual(power: f32) -> f32 {
    if power < 50.0 {
        return 0.0;
    }
    ((power - VISUAL_THRESHOLD) / POWER_DIVISOR).clamp(0.0, 1.0)
}

/// Наибольший остаток опьянения игрока, с: `None` — не пьян, бессрочное — `MAX_BOOZE_POWER`.
fn remaining_booze(world: &mut GameWorld) -> Option<f32> {
    let player = world.get_resource::<ClientNet>()?.attached?;
    let applied = world.resource::<ClientNet>().applied;
    let now = world.resource::<GameTime>().time_of(applied).as_secs_f64();
    let effects: Vec<(bevy_ecs::entity::Entity, StatusEffectTimes)> = world
        .query_filtered::<(bevy_ecs::entity::Entity, &StatusEffectTimes), bevy_ecs::query::With<DrunkStatusEffect>>()
        .iter(world)
        .map(|(e, t)| (e, *t))
        .collect();
    let mut best: Option<Option<f64>> = None;
    for (effect, times) in effects {
        if world.parent(effect) != Some(player) {
            continue;
        }
        best = Some(match (best, times.end_effect_time) {
            (Some(None), _) | (_, None) => None,
            (Some(Some(a)), Some(b)) => Some(a.max(b)),
            (None, Some(b)) => Some(b),
        });
    }
    let end = best?;
    Some(match end {
        None => MAX_BOOZE_POWER,
        Some(end) => ((end - now) as f32).min(MAX_BOOZE_POWER),
    })
}

fn update_drunk(
    mut game: ResMut<Game>,
    time: Res<Time<Real>>,
    mut state: ResMut<DrunkState>,
    camera: Query<Entity, With<WorldCamera>>,
    mut commands: Commands,
) {
    let world = &mut game.0;
    let Ok(camera) = camera.single() else {
        return;
    };
    let Some(power) = remaining_booze(world) else {
        if state.shown || state.current_booze_power != 0.0 {
            state.current_booze_power = 0.0;
            state.shown = false;
            commands.entity(camera).remove::<DrunkEffect>();
        }
        return;
    };
    if !state.shown && state.current_booze_power == 0.0 {
        // Случайная начальная фаза: без движения не всегда одинаково.
        state.phase = crate::random::random(world).next_f32() * std::f32::consts::TAU;
    }
    state.current_booze_power =
        approach_booze_power(state.current_booze_power, power, time.delta_secs());
    let visual = booze_power_to_visual(state.current_booze_power);
    if visual <= 0.0 {
        if state.shown {
            state.shown = false;
            commands.entity(camera).remove::<DrunkEffect>();
        }
        return;
    }
    let reduced = world.cvar(&DISABLE_DRUNK_OVERLAY);
    state.shown = true;
    commands.entity(camera).insert(DrunkEffect {
        booze_power: visual,
        time_scale: if reduced { 0.0 } else { 1.0 },
        phase: state.phase,
        distortion_scale: if reduced { 4.0 } else { 1.0 },
        time: time.elapsed_secs(),
    });
}

/// Настройка в мире клиента.
pub(crate) fn install(world: &mut GameWorld) {
    world.register_cvar(&DISABLE_DRUNK_OVERLAY);
}

/// Опьянение на экране.
pub struct DrunkViewPlugin;

impl Plugin for DrunkViewPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "drunk.wesl");
        app.add_plugins(FullscreenMaterialPlugin::<DrunkEffect>::default())
            .init_resource::<DrunkState>()
            .add_systems(Update, update_drunk);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_eases_towards_the_remaining_time_and_shows_from_fifty() {
        let mut current = 0.0;
        for _ in 0..600 {
            current = approach_booze_power(current, 100.0, 1.0 / 60.0);
        }
        assert!(current > 40.0 && current < 100.0, "{current}");
        assert_eq!(booze_power_to_visual(49.0), 0.0);
        assert!((booze_power_to_visual(60.0) - 0.2).abs() < 1e-6);
        assert_eq!(booze_power_to_visual(1000.0), 1.0);
    }
}
